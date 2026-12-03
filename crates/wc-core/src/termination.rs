//! The project's wire termination types: a list of end treatments (`ferrule 1.5 mm² 8 mm`,
//! `ring lug M5`) to pick a wire end's treatment from instead of typing it each time
//! (`terminations` in `project.toml`, the Library manager's Wire terminations tab, #2035).
//!
//! A wire end keeps its treatment as text ([`crate::WireSpec`]), so a treatment the list does
//! not have still works; the tab shows it as used but not listed.

use crate::project::Project;

/// Whether `a` and `b` name the same termination type: spaces around them and letter case do
/// not count.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// A termination type as the Library manager lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// As listed, or as the first wire end that uses it writes it.
    pub name: String,
    /// Whether the project's list has it.
    pub listed: bool,
    /// How many wire ends use it.
    pub ends: usize,
    /// How many rows of the wire values by potential table use it.
    pub potentials: usize,
}

/// Every termination type of the project: the listed ones in their order, then those only wire
/// ends or the wire values by potential use, by name. Each with how often it is used.
pub fn rows(p: &Project) -> Vec<Row> {
    let mut rows: Vec<Row> = p
        .meta
        .terminations
        .iter()
        .map(|t| Row {
            name: t.trim().to_owned(),
            listed: true,
            ends: 0,
            potentials: 0,
        })
        .collect();
    let listed = rows.len();
    let count = |rows: &mut Vec<Row>, name: &str, potential: bool| {
        let k = match rows.iter().position(|r| same(&r.name, name)) {
            Some(k) => k,
            None => {
                rows.push(Row {
                    name: name.trim().to_owned(),
                    listed: false,
                    ends: 0,
                    potentials: 0,
                });
                rows.len() - 1
            }
        };
        if let Some(r) = rows.get_mut(k) {
            if potential {
                r.potentials += 1;
            } else {
                r.ends += 1;
            }
        }
    };
    for w in p.pages.iter().flat_map(|pg| &pg.wires) {
        for end in [&w.spec.from_end, &w.spec.to_end].into_iter().flatten() {
            count(&mut rows, end, false);
        }
    }
    for s in &p.meta.potential_specs {
        // A row counts once for a type, also when both its ends have it.
        let (from, to) = (s.spec.from_end.as_deref(), s.spec.to_end.as_deref());
        if let Some(f) = from {
            count(&mut rows, f, true);
        }
        if let Some(t) = to
            && !from.is_some_and(|f| same(f, t))
        {
            count(&mut rows, t, true);
        }
    }
    if let Some(unlisted) = rows.get_mut(listed..) {
        unlisted.sort_by_key(|r| r.name.to_lowercase());
    }
    rows
}

/// Add `name` at the end of the project's list. Refused when it is empty or listed already (in
/// any letter case).
pub fn add(p: &mut Project, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("give the termination type a name".into());
    }
    if p.meta.terminations.iter().any(|t| same(t, name)) {
        return Err(format!("{name} is listed already"));
    }
    p.meta.terminations.push(name.to_owned());
    Ok(())
}

/// Take `name` off the project's list. The wire ends that use it keep it as their text.
/// Returns whether it was listed.
pub fn remove(p: &mut Project, name: &str) -> bool {
    let before = p.meta.terminations.len();
    p.meta.terminations.retain(|t| !same(t, name));
    p.meta.terminations.len() != before
}

/// Rename termination type `old` to `new`: in the project's list (where it is listed), on every
/// wire end and in every row of the wire values by potential that uses it. Refused when `new`
/// is empty or another listed type has it. Returns how many wire ends changed.
pub fn rename(p: &mut Project, old: &str, new: &str) -> Result<usize, String> {
    let new = new.trim();
    if new.is_empty() {
        return Err("give the termination type a name".into());
    }
    if !same(old, new) && p.meta.terminations.iter().any(|t| same(t, new)) {
        return Err(format!("{new} is listed already"));
    }
    for t in &mut p.meta.terminations {
        if same(t, old) {
            *t = new.to_owned();
        }
    }
    let mut ends = 0;
    let mut rename_end = |end: &mut Option<String>| {
        if let Some(e) = end
            && same(e, old)
        {
            *e = new.to_owned();
            ends += 1;
        }
    };
    for w in p.pages.iter_mut().flat_map(|pg| &mut pg.wires) {
        rename_end(&mut w.spec.from_end);
        rename_end(&mut w.spec.to_end);
    }
    let changed = ends;
    for s in &mut p.meta.potential_specs {
        for end in [&mut s.spec.from_end, &mut s.spec.to_end] {
            if let Some(e) = end
                && same(e, old)
            {
                *e = new.to_owned();
            }
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Endpoint, Page, ProjectMeta, Wire};
    use crate::{Point, WireSpec};

    fn wire(id: &str, from_end: Option<&str>, to_end: Option<&str>) -> Wire {
        Wire {
            id: id.into(),
            from: Endpoint::Point {
                at: Point::new(0.0, 0.0),
            },
            to: Endpoint::Point {
                at: Point::new(10.0, 0.0),
            },
            via: Vec::new(),
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: WireSpec {
                from_end: from_end.map(str::to_owned),
                to_end: to_end.map(str::to_owned),
                ..WireSpec::default()
            },
        }
    }

    fn project() -> Project {
        let mut p = Project::new("t");
        let mut page = Page::new("p1", "1", "One");
        page.wires = vec![
            wire("w1", Some("ferrule 1.5 mm²"), Some("Ring lug M5")),
            wire("w2", Some(" Ferrule 1.5 mm² "), None),
        ];
        p.pages.push(page);
        p.meta.terminations = vec!["ring lug M5".into(), "ferrule 2.5 mm²".into()];
        p
    }

    #[test]
    fn listed_types_come_first_then_the_ones_only_wires_use() {
        let p = project();
        let r = rows(&p);
        let names: Vec<_> = r.iter().map(|r| (r.name.as_str(), r.listed, r.ends)).collect();
        assert_eq!(
            names,
            [
                ("ring lug M5", true, 1),
                ("ferrule 2.5 mm²", true, 0),
                ("ferrule 1.5 mm²", false, 2)
            ]
        );
    }

    #[test]
    fn a_type_is_added_once_and_removed_while_wires_keep_it() -> Result<(), String> {
        let mut p = project();
        add(&mut p, " ferrule 1.5 mm² ")?;
        assert_eq!(p.meta.terminations.last().map(String::as_str), Some("ferrule 1.5 mm²"));
        assert!(add(&mut p, "FERRULE 1.5 MM²").is_err(), "listed already, in any case");
        assert!(add(&mut p, "  ").is_err());
        assert!(remove(&mut p, "Ferrule 1.5 mm²"));
        assert!(!remove(&mut p, "ferrule 1.5 mm²"));
        assert_eq!(p.pages[0].wires[0].spec.from_end.as_deref(), Some("ferrule 1.5 mm²"));
        Ok(())
    }

    #[test]
    fn a_rename_follows_on_every_wire_end_and_potential_row() -> Result<(), String> {
        let mut p = project();
        p.meta.potential_specs.push(crate::potential_spec::PotentialSpec {
            potential: "24V".into(),
            spec: WireSpec {
                to_end: Some("ring lug m5".into()),
                ..WireSpec::default()
            },
        });
        p.meta.potential_specs.push(crate::potential_spec::PotentialSpec {
            potential: "0V".into(),
            spec: WireSpec {
                from_end: Some("Ring lug M5".into()),
                to_end: Some("ring lug M5".into()),
                ..WireSpec::default()
            },
        });
        let lug = rows(&p).into_iter().find(|r| r.name == "ring lug M5");
        assert_eq!(lug.map(|r| (r.ends, r.potentials)), Some((1, 2)), "each row once");
        assert_eq!(rename(&mut p, "ring lug M5", "ring lug M6")?, 1);
        assert_eq!(p.meta.terminations[0], "ring lug M6");
        assert_eq!(p.pages[0].wires[0].spec.to_end.as_deref(), Some("ring lug M6"));
        assert_eq!(p.meta.potential_specs[0].spec.to_end.as_deref(), Some("ring lug M6"));
        // An unlisted type is renamed on its wires only.
        assert_eq!(rename(&mut p, "ferrule 1.5 mm²", "ferrule 1.5 mm² 8 mm")?, 2);
        assert_eq!(p.meta.terminations.len(), 2);
        assert!(rename(&mut p, "ring lug M6", "Ferrule 2.5 mm²").is_err(), "taken");
        assert!(rename(&mut p, "ring lug M6", "").is_err());
        // Only the letter case changes: allowed.
        assert_eq!(rename(&mut p, "ring lug M6", "Ring lug M6")?, 1);
        Ok(())
    }

    #[test]
    fn the_list_is_kept_in_project_toml() -> Result<(), String> {
        let p = project();
        let text = toml::to_string(&p.meta).map_err(|e| e.to_string())?;
        assert!(text.contains("terminations"), "{text}");
        let back: ProjectMeta = toml::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back.terminations, p.meta.terminations);
        let empty = toml::to_string(&ProjectMeta::new("t")).map_err(|e| e.to_string())?;
        assert!(!empty.contains("terminations"), "left out while empty: {empty}");
        Ok(())
    }
}
