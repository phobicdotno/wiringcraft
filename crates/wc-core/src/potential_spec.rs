//! Wire values by potential: a project table (`[[potential_spec]]` in `project.toml`) that
//! gives the wires of a potential their cross-section, colour, type and end treatments, as
//! EPLAN's potential definitions do (24V blue, PE green-yellow). [`apply`] fills the wires
//! from it.

use serde::{Deserialize, Serialize};

use crate::connectivity;
use crate::project::{Project, WireSpec};
use crate::symbol::Symbol;

/// The wire values for one potential.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PotentialSpec {
    /// The potential's name, such as `24V` or `PE` (spaces around it and case do not count).
    pub potential: String,
    /// The values its wires get; a value left out is left as each wire has it.
    #[serde(default, flatten)]
    pub spec: WireSpec,
}

/// Whether `a` and `b` name the same potential: spaces around them and case do not count.
pub fn same_potential(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// What is wrong with a table, if anything: a potential without a name, or one listed twice.
pub fn problem(specs: &[PotentialSpec]) -> Option<String> {
    for (k, s) in specs.iter().enumerate() {
        if s.potential.trim().is_empty() {
            return Some("A potential in the table has no name.".into());
        }
        if specs.iter().take(k).any(|o| same_potential(&o.potential, &s.potential)) {
            return Some(format!("{} is listed twice.", s.potential.trim()));
        }
    }
    None
}

/// The wire values for potential `name` in `specs`, if it has any.
pub fn spec_for<'a>(specs: &'a [PotentialSpec], name: &str) -> Option<&'a WireSpec> {
    specs
        .iter()
        .find(|s| same_potential(&s.potential, name))
        .map(|s| &s.spec)
}

/// The potential of each wire the table can speak for, by place (page index, wire index): its
/// own name, else the one name of its net. Wires on overview pages, and on a net with more than
/// one name (a short), have none.
pub fn wire_potentials<'s>(
    project: &Project,
    symbol: impl Fn(&str) -> Option<&'s Symbol>,
) -> std::collections::BTreeMap<(usize, usize), String> {
    let (nets, net_of) = connectivity::wire_nets_by_place(project, symbol);
    let mut out = std::collections::BTreeMap::new();
    for (pi, page) in project.pages.iter().enumerate().filter(|(_, p)| !p.overview) {
        for (wi, w) in page.wires.iter().enumerate() {
            let own = w.potential.as_deref().map(str::trim).filter(|n| !n.is_empty());
            let name = own.or_else(|| {
                match net_of
                    .get(&(pi, wi))
                    .and_then(|n| nets.get(*n))
                    .map(|net| &net.names[..])
                {
                    Some([one]) => Some(one.trim()),
                    _ => None,
                }
            });
            if let Some(name) = name {
                out.insert((pi, wi), name.to_owned());
            }
        }
    }
    out
}

/// A wire value that differs from what the potential table gives its potential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// The wire by place: page index, wire index.
    pub page: usize,
    pub wire: usize,
    pub potential: String,
    /// Which value, as [`WireSpec::parts`] orders them: 0 cross-section, 1 colour, 2 type,
    /// 3 from end, 4 to end.
    pub part: usize,
    /// The wire's value, or `None` when it has none.
    pub has: Option<String>,
    /// The table's value.
    pub wants: String,
}

/// The wire values that differ from the potential table (case and spaces around them do not
/// count), and the ones the table gives that a wire lacks. The same wires as [`apply`] fills.
pub fn mismatches<'s>(project: &Project, symbol: impl Fn(&str) -> Option<&'s Symbol>) -> Vec<Mismatch> {
    let specs = &project.meta.potential_specs;
    if specs.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for ((pi, wi), name) in wire_potentials(project, symbol) {
        let (Some(spec), Some(w)) = (
            spec_for(specs, &name),
            project.pages.get(pi).and_then(|p| p.wires.get(wi)),
        ) else {
            continue;
        };
        for (part, (has, wants)) in w.spec.parts().into_iter().zip(spec.parts()).enumerate() {
            let Some(wants) = wants.as_deref().and_then(WireSpec::value) else {
                continue;
            };
            let has = has.as_deref().and_then(WireSpec::value);
            if !has.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(&wants)) {
                out.push(Mismatch {
                    page: pi,
                    wire: wi,
                    potential: name.clone(),
                    part,
                    has,
                    wants,
                });
            }
        }
    }
    out
}

/// Fill the wires from the project's potential table: each wire whose potential (its own name,
/// else the one name of its net) the table lists gets the table's values. A value the wire
/// already has is kept unless `overwrite`. A net that carries more than one name (a short) is
/// left alone, and so are overview pages, which draw the schematic's connections again.
/// Returns the wires changed, as (page id, wire id).
pub fn apply<'s>(
    project: &mut Project,
    symbol: impl Fn(&str) -> Option<&'s Symbol>,
    overwrite: bool,
) -> Vec<(String, String)> {
    let specs = project.meta.potential_specs.clone();
    if specs.is_empty() {
        return Vec::new();
    }
    let potentials = wire_potentials(project, symbol);
    let mut changed = Vec::new();
    for (pi, page) in project.pages.iter_mut().enumerate() {
        for (wi, w) in page.wires.iter_mut().enumerate() {
            let Some(spec) = potentials.get(&(pi, wi)).and_then(|n| spec_for(&specs, n)) else {
                continue;
            };
            let before = w.spec.clone();
            for (part, value) in w.spec.parts_mut().into_iter().zip(spec.parts()) {
                if let Some(v) = value.as_deref().and_then(WireSpec::value)
                    && (overwrite || part.is_none())
                {
                    *part = Some(v);
                }
            }
            if w.spec != before {
                changed.push((page.id.clone(), w.id.clone()));
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Endpoint, Page, Wire};

    fn wire(id: &str, from: (&str, &str), to: (&str, &str), potential: Option<&str>) -> Wire {
        let pin = |(item, pin): (&str, &str)| Endpoint::Pin {
            item: item.into(),
            pin: pin.into(),
        };
        Wire {
            id: id.into(),
            from: pin(from),
            to: pin(to),
            via: vec![],
            number: None,
            potential: potential.map(Into::into),
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        }
    }

    fn spec(potential: &str, section: Option<&str>, colour: &str) -> PotentialSpec {
        PotentialSpec {
            potential: potential.into(),
            spec: WireSpec {
                section: section.map(Into::into),
                colour: Some(colour.into()),
                ..Default::default()
            },
        }
    }

    #[test]
    fn wires_take_their_potential_s_values() {
        let mut page = Page::new("p1", "1", "");
        page.wires = vec![
            // w1 names 24V; w2 is on the same net through -K1:A1, so it is 24V too.
            wire("w1", ("s1", "1"), ("s2", "A1"), Some(" 24v ")),
            wire("w2", ("s2", "A1"), ("s3", "13"), None),
            wire("w3", ("s4", "1"), ("s5", "1"), Some("PE")),
            wire("w4", ("s6", "1"), ("s7", "1"), Some("L1")),
        ];
        page.wires[2].spec.colour = Some("BK".into());
        page.wires[2].spec.section = Some("2.5 mm²".into());
        let mut p = Project::new("t");
        p.pages = vec![page];
        p.meta.potential_specs = vec![spec("24V", Some("0.75 mm²"), "BU"), spec(" pe ", None, "GNYE")];
        let changed = apply(&mut p, |_| None, false);
        assert_eq!(changed, [("p1".into(), "w1".into()), ("p1".into(), "w2".into())]);
        let w = &p.pages[0].wires;
        for w in &w[..2] {
            assert_eq!(w.spec.section.as_deref(), Some("0.75 mm²"));
            assert_eq!(w.spec.colour.as_deref(), Some("BU"));
        }
        // Kept: w3's own colour, as it was not to be overwritten; L1 is not in the table.
        assert_eq!(w[2].spec.colour.as_deref(), Some("BK"));
        assert!(w[3].spec.is_empty());

        // Overwritten on request, with only the values the table gives.
        let changed = apply(&mut p, |_| None, true);
        assert_eq!(changed, [("p1".into(), "w3".into())]);
        assert_eq!(p.pages[0].wires[2].spec.colour.as_deref(), Some("GNYE"));
        assert_eq!(p.pages[0].wires[2].spec.section.as_deref(), Some("2.5 mm²"));
        // Applied again, nothing changes.
        assert!(apply(&mut p, |_| None, true).is_empty());
    }

    #[test]
    fn a_shorted_net_and_an_overview_page_are_left_alone() {
        let mut page = Page::new("p1", "1", "");
        page.wires = vec![
            wire("w1", ("s1", "1"), ("s2", "1"), Some("24V")),
            wire("w2", ("s2", "1"), ("s3", "1"), Some("0V")),
            wire("w3", ("s3", "1"), ("s4", "1"), None),
        ];
        let mut overview = Page::new("p2", "2", "");
        overview.overview = true;
        overview.wires = vec![wire("w1", ("o1", "1"), ("o2", "1"), Some("24V"))];
        let mut p = Project::new("t");
        p.pages = vec![page, overview];
        p.meta.potential_specs = vec![spec("24V", None, "BU"), spec("0V", None, "WH")];
        let changed = apply(&mut p, |_| None, false);
        // w1 and w2 name their own potentials; w3 is on a net with both names, so no colour.
        assert_eq!(changed, [("p1".into(), "w1".into()), ("p1".into(), "w2".into())]);
        assert!(p.pages[0].wires[2].spec.is_empty());
        assert!(p.pages[1].wires[0].spec.is_empty());
    }

    #[test]
    fn values_that_differ_from_the_table_are_found() {
        let mut page = Page::new("p1", "1", "");
        page.wires = vec![
            wire("w1", ("s1", "1"), ("s2", "1"), Some("24V")),
            wire("w2", ("s3", "1"), ("s4", "1"), Some("24V")),
            wire("w3", ("s5", "1"), ("s6", "1"), Some("L1")),
        ];
        page.wires[0].spec.colour = Some("RD".into());
        page.wires[0].spec.section = Some("0.75 MM²".into());
        page.wires[1].spec.colour = Some(" bu ".into());
        let mut p = Project::new("t");
        p.pages = vec![page];
        assert!(mismatches(&p, |_| None).is_empty(), "no table, nothing to say");
        p.meta.potential_specs = vec![spec("24V", Some("0.75 mm²"), "BU")];
        let found = mismatches(&p, |_| None);
        // w1: the wrong colour (its section differs in case only); w2: no section.
        assert_eq!(
            found,
            [
                Mismatch {
                    page: 0,
                    wire: 0,
                    potential: "24V".into(),
                    part: 1,
                    has: Some("RD".into()),
                    wants: "BU".into(),
                },
                Mismatch {
                    page: 0,
                    wire: 1,
                    potential: "24V".into(),
                    part: 0,
                    has: None,
                    wants: "0.75 mm²".into(),
                },
            ]
        );
        // Once applied with overwrite, nothing is left to find.
        apply(&mut p, |_| None, true);
        assert!(mismatches(&p, |_| None).is_empty());
    }

    #[test]
    fn the_table_is_kept_in_project_toml() -> Result<(), Box<dyn std::error::Error>> {
        let mut p = Project::new("t");
        p.meta.potential_specs = vec![spec("PE", Some("2.5 mm²"), "GNYE")];
        let text = toml::to_string(&p.meta)?;
        assert!(text.contains("[[potential_spec]]"), "{text}");
        assert!(text.contains("colour = \"GNYE\""), "{text}");
        let back: crate::project::ProjectMeta = toml::from_str(&text)?;
        assert_eq!(back.potential_specs, p.meta.potential_specs);
        Ok(())
    }
}
