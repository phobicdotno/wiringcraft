//! Cable types: parts whose `Kind` property is `Cable`, with their cores, core cross-section and
//! outer diameter kept as part properties (#2035, the Library manager's Cable types tab).
//!
//! The property names are those the SolidWorks Electrical import writes (`wc-import`), so an
//! imported cable type opens in the tab as it is:
//!
//! - `Kind = Cable`
//! - `Cores = 3`: how many cores.
//! - `Core colours = 1 BN, 2 BU, 3 GNYE`: each core's name and, after a space, its colour. Left
//!   out when the cores are just numbered 1 to n without colours.
//! - `Core cross-section = 1.5 mm²`
//! - `Outer diameter = 8.4 mm`: what a duct's fill counts for the cable ([`crate::wire_length`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::part::Part;

/// Property that tells a cable type apart from other parts.
pub const PROP_KIND: &str = "Kind";
/// The value of [`PROP_KIND`] for a cable type.
pub const KIND_CABLE: &str = "Cable";
/// Property giving how many cores a cable type has.
pub const PROP_CORES: &str = "Cores";
/// Property listing a cable type's cores: `1 BN, 2 BU, 3 GNYE`.
pub const PROP_CORE_COLOURS: &str = "Core colours";
/// Property giving the cross-section of every core.
pub const PROP_SECTION: &str = "Core cross-section";
/// Property giving the cable's outer diameter.
pub const PROP_DIAMETER: &str = "Outer diameter";

/// Most cores a cable type may have: a larger count is more likely a typing slip.
pub const MAX_CORES: usize = 500;
/// Thickest cable taken (mm), as the duct fill takes it.
pub const MAX_DIAMETER: f64 = 200.0;

/// Whether `p` is a cable type: its `Kind` property (name in any letter case) is `Cable`.
pub fn is_cable(p: &Part) -> bool {
    property(p, PROP_KIND).is_some_and(|v| v.eq_ignore_ascii_case(KIND_CABLE))
}

/// The value of property `name` of `p`, trimmed, looked up in any letter case.
fn property<'a>(p: &'a Part, name: &str) -> Option<&'a str> {
    p.properties
        .iter()
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
}

/// One core of a cable type.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Core {
    /// Its name in the cable, as a wire's core names it: a number or a colour code.
    pub name: String,
    /// Its colour, e.g. `BN` or `GNYE`; empty when it has none.
    pub colour: String,
}

/// A cable type's own values, read from or written to its part's properties.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CableType {
    pub cores: Vec<Core>,
    /// Cross-section of the cores with its unit, e.g. `1.5 mm²`; empty when not known.
    pub section: String,
    /// Outer diameter, e.g. `8.4 mm`; empty when not known.
    pub diameter: String,
}

impl CableType {
    /// The cable type values of part `p`. Cores come from `Core colours`; without it, from the
    /// `Cores` count, numbered from 1 (a count that is not a number, or above [`MAX_CORES`],
    /// gives none).
    pub fn of(p: &Part) -> Self {
        let cores = match property(p, PROP_CORE_COLOURS).filter(|v| !v.is_empty()) {
            Some(list) => list
                .split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(|c| {
                    let (name, colour) = c.split_once(char::is_whitespace).unwrap_or((c, ""));
                    Core {
                        name: name.to_owned(),
                        colour: colour.trim().to_owned(),
                    }
                })
                .collect(),
            None => {
                let n = property(p, PROP_CORES)
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|n| *n <= MAX_CORES)
                    .unwrap_or(0);
                (1..=n)
                    .map(|k| Core {
                        name: k.to_string(),
                        colour: String::new(),
                    })
                    .collect()
            }
        };
        CableType {
            cores,
            section: property(p, PROP_SECTION).unwrap_or_default().to_owned(),
            diameter: property(p, PROP_DIAMETER).unwrap_or_default().to_owned(),
        }
    }

    /// What is wrong with the values, if anything: a core without a name, two cores with the
    /// same name (ignoring case), a name or colour with a comma or (a name) a space, too many
    /// cores, a cross-section that is clearly not one, or an outer diameter that is not a size
    /// above 0 and up to [`MAX_DIAMETER`] mm.
    pub fn check(&self) -> Result<(), String> {
        if self.cores.len() > MAX_CORES {
            return Err(format!(
                "A cable type has at most {MAX_CORES} cores, not {}.",
                self.cores.len()
            ));
        }
        let mut seen = BTreeSet::new();
        for (k, c) in self.cores.iter().enumerate() {
            let name = c.name.trim();
            if name.is_empty() {
                return Err(format!("Core {} has no name.", k + 1));
            }
            if name.contains(',') || name.contains(char::is_whitespace) {
                return Err(format!("Core name {name:?} has a comma or a space."));
            }
            if c.colour.contains(',') {
                return Err(format!("The colour of core {name} has a comma."));
            }
            if !seen.insert(name.to_lowercase()) {
                return Err(format!("Two cores are named {name}."));
            }
        }
        let spec = crate::WireSpec {
            section: crate::WireSpec::value(&self.section),
            ..crate::WireSpec::default()
        };
        if spec.section_is_bad() {
            return Err(format!(
                "The cross-section {:?} is not a size above 0.",
                self.section.trim()
            ));
        }
        let d = self.diameter.trim();
        if !d.is_empty()
            && !crate::panel::leading_number(d).is_some_and(|v| v.is_finite() && v > 0.0 && v <= MAX_DIAMETER)
        {
            return Err(format!(
                "The outer diameter {d:?} is not a size above 0 and up to {MAX_DIAMETER} mm."
            ));
        }
        Ok(())
    }

    /// `props` with these values written in (after [`CableType::check`]): `Kind = Cable`, the
    /// core count, the core list (left out when the cores are 1 to n without colours), the
    /// cross-section and the outer diameter (each left out when empty). Every other property
    /// is kept; one of these names in another letter case is replaced.
    pub fn write(&self, props: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
        self.check()?;
        let ours = [PROP_KIND, PROP_CORES, PROP_CORE_COLOURS, PROP_SECTION, PROP_DIAMETER];
        let mut out: BTreeMap<String, String> = props
            .iter()
            .filter(|(k, _)| !ours.iter().any(|o| k.trim().eq_ignore_ascii_case(o)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        out.insert(PROP_KIND.into(), KIND_CABLE.into());
        out.insert(PROP_CORES.into(), self.cores.len().to_string());
        let numbered = self
            .cores
            .iter()
            .enumerate()
            .all(|(k, c)| c.name.trim() == (k + 1).to_string() && c.colour.trim().is_empty());
        if !numbered {
            let list: Vec<String> = self
                .cores
                .iter()
                .map(|c| {
                    let (n, colour) = (c.name.trim(), c.colour.trim());
                    if colour.is_empty() {
                        n.to_owned()
                    } else {
                        format!("{n} {colour}")
                    }
                })
                .collect();
            out.insert(PROP_CORE_COLOURS.into(), list.join(", "));
        }
        for (name, v) in [(PROP_SECTION, &self.section), (PROP_DIAMETER, &self.diameter)] {
            if !v.trim().is_empty() {
                out.insert(name.into(), v.trim().to_owned());
            }
        }
        Ok(out)
    }

    /// The cores as the Library manager's form shows them: one `name colour` a line.
    pub fn cores_text(&self) -> String {
        self.cores
            .iter()
            .map(|c| {
                if c.colour.is_empty() {
                    format!("{}\n", c.name)
                } else {
                    format!("{} {}\n", c.name, c.colour)
                }
            })
            .collect()
    }

    /// The stored core data of part `p` when it gives no cores although it is not blank or
    /// `0`: a `Cores` count that is not a number, or above [`MAX_CORES`], with no
    /// `Core colours`. Saving such a part with no cores typed would lose it.
    pub fn unreadable_cores(p: &Part) -> Option<String> {
        if property(p, PROP_CORE_COLOURS).is_some_and(|v| !v.is_empty()) {
            return None;
        }
        let count = property(p, PROP_CORES).filter(|v| !v.is_empty() && *v != "0")?;
        Self::of(p).cores.is_empty().then(|| count.to_owned())
    }

    /// Cores typed one a line: the name, then optionally a space and the colour. Empty lines
    /// are skipped.
    pub fn parse_cores(text: &str) -> Vec<Core> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (name, colour) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
                Core {
                    name: name.to_owned(),
                    colour: colour.trim().to_owned(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(props: &[(&str, &str)]) -> Part {
        Part {
            id: "x".into(),
            properties: props.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            ..Part::default()
        }
    }

    #[test]
    fn a_core_count_that_gives_no_cores_is_unreadable() {
        assert_eq!(
            CableType::unreadable_cores(&part(&[("Cores", "501")])).as_deref(),
            Some("501")
        );
        assert_eq!(
            CableType::unreadable_cores(&part(&[("Cores", "many")])).as_deref(),
            Some("many")
        );
        assert_eq!(CableType::unreadable_cores(&part(&[("Cores", "3")])), None);
        assert_eq!(CableType::unreadable_cores(&part(&[("Cores", "0")])), None);
        assert_eq!(CableType::unreadable_cores(&part(&[])), None);
        assert_eq!(
            CableType::unreadable_cores(&part(&[("Cores", "501"), ("Core colours", "1 BN")])),
            None
        );
    }

    #[test]
    fn an_imported_cable_type_is_read_with_its_cores() {
        let p = part(&[
            ("Kind", "Cable"),
            ("Cores", "3"),
            ("Core colours", "1 BN, 2 BU, 3 GNYE"),
            ("Core cross-section", "1.5 mm²"),
        ]);
        assert!(is_cable(&p));
        let c = CableType::of(&p);
        assert_eq!(c.cores.len(), 3);
        assert_eq!(
            c.cores.last(),
            Some(&Core {
                name: "3".into(),
                colour: "GNYE".into()
            })
        );
        assert_eq!(c.section, "1.5 mm²");
        assert_eq!(c.diameter, "");
        assert_eq!(c.cores_text(), "1 BN\n2 BU\n3 GNYE\n");
    }

    #[test]
    fn a_count_alone_gives_numbered_cores_and_other_parts_are_not_cables() {
        let c = CableType::of(&part(&[("kind", "cable"), ("Cores", "4")]));
        let names: Vec<&str> = c.cores.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["1", "2", "3", "4"]);
        assert!(CableType::of(&part(&[("Cores", "many")])).cores.is_empty());
        assert!(CableType::of(&part(&[("Cores", "100000")])).cores.is_empty());
        assert!(!is_cable(&part(&[("Kind", "Relay")])));
        assert!(!is_cable(&part(&[])));
    }

    #[test]
    fn values_are_written_back_keeping_other_properties() -> Result<(), String> {
        let old = BTreeMap::from([
            ("Category".to_owned(), "Cables".to_owned()),
            ("cores".to_owned(), "9".to_owned()),
        ]);
        let c = CableType {
            cores: CableType::parse_cores("1 BK\n\n  2 BK \nPE GNYE\n"),
            section: " 0.75 mm² ".into(),
            diameter: "6.2 mm".into(),
        };
        let props = c.write(&old)?;
        assert_eq!(props.get("Category").map(String::as_str), Some("Cables"));
        assert!(!props.contains_key("cores"), "replaced in its own letter case");
        assert_eq!(props.get("Cores").map(String::as_str), Some("3"));
        assert_eq!(props.get("Kind").map(String::as_str), Some("Cable"));
        assert_eq!(
            props.get("Core colours").map(String::as_str),
            Some("1 BK, 2 BK, PE GNYE")
        );
        assert_eq!(props.get("Core cross-section").map(String::as_str), Some("0.75 mm²"));
        assert_eq!(props.get("Outer diameter").map(String::as_str), Some("6.2 mm"));
        // Read back as written.
        let back = CableType::of(&Part {
            properties: props,
            ..Part::default()
        });
        assert_eq!(back.cores, c.cores);

        // Plain numbered cores need no list; empty values are left out.
        let plain = CableType {
            cores: CableType::parse_cores("1\n2"),
            ..CableType::default()
        }
        .write(&BTreeMap::new())?;
        assert_eq!(plain.len(), 2, "{plain:?}");
        assert_eq!(plain.get("Cores").map(String::as_str), Some("2"));
        Ok(())
    }

    #[test]
    fn bad_values_are_refused() {
        let bad = |cores: &str, section: &str, diameter: &str| {
            CableType {
                cores: CableType::parse_cores(cores),
                section: section.into(),
                diameter: diameter.into(),
            }
            .check()
            .err()
            .unwrap_or_default()
        };
        assert!(bad("1 BN\n1 BU", "", "").contains("Two cores are named 1"));
        assert!(bad("A\na", "", "").contains("Two cores are named a"));
        assert!(bad("1,2 BN", "", "").contains("comma"));
        assert!(bad("1 BN,BU", "", "").contains("comma"));
        assert!(bad("1", "0 mm²", "").contains("cross-section"));
        assert!(bad("1", "-2", "").contains("cross-section"));
        assert!(bad("1", "", "0 mm").contains("outer diameter"));
        assert!(bad("1", "", "thick").contains("outer diameter"));
        assert!(bad("1", "", "250 mm").contains("outer diameter"));
        assert_eq!(bad("1 BN\n2 BU", "18 AWG", "8,4 mm"), "");
        assert_eq!(bad("", "", ""), "", "a cable type without cores yet is allowed");
        let many = (1..=MAX_CORES + 1).map(|k| format!("{k}\n")).collect::<String>();
        assert!(bad(&many, "", "").contains("at most"));
    }
}
