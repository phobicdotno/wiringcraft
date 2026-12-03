//! The project's terminal types: a list of kinds of terminal block (`feed-through 2.5 mm²`,
//! `PE`, `fuse`, `disconnect`) to pick a terminal's type from instead of typing it each time
//! (`terminal_types` in `project.toml`, the Library manager's Terminal types tab, #2035).
//!
//! A terminal keeps its type as text, in the [`PROPERTY`] property of its device (as `Level`
//! for a multi-level terminal), so a type the list does not have still works; the tab shows it
//! as used but not listed.

use crate::project::Project;

/// The device property that holds a terminal's type.
pub const PROPERTY: &str = "Terminal type";

/// Whether `a` and `b` name the same terminal type: spaces around them and letter case do not
/// count.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// A terminal type as the Library manager lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// As listed, or as the first device (by tag) that uses it writes it.
    pub name: String,
    /// Whether the project's list has it.
    pub listed: bool,
    /// How many devices (terminals) have it.
    pub terminals: usize,
}

/// Every terminal type of the project: the listed ones in their order, then those only devices
/// use, by name. Each with how many devices have it.
pub fn rows(p: &Project) -> Vec<Row> {
    let mut rows: Vec<Row> = p
        .meta
        .terminal_types
        .iter()
        .map(|t| Row {
            name: t.trim().to_owned(),
            listed: true,
            terminals: 0,
        })
        .collect();
    let listed = rows.len();
    for value in p.devices.values().filter_map(|d| d.properties.get(PROPERTY)) {
        if value.trim().is_empty() {
            continue;
        }
        match rows.iter_mut().find(|r| same(&r.name, value)) {
            Some(r) => r.terminals += 1,
            None => rows.push(Row {
                name: value.trim().to_owned(),
                listed: false,
                terminals: 1,
            }),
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
        return Err("give the terminal type a name".into());
    }
    if p.meta.terminal_types.iter().any(|t| same(t, name)) {
        return Err(format!("{name} is listed already"));
    }
    p.meta.terminal_types.push(name.to_owned());
    Ok(())
}

/// Take `name` off the project's list. The terminals that have it keep it as their text.
/// Returns whether it was listed.
pub fn remove(p: &mut Project, name: &str) -> bool {
    let before = p.meta.terminal_types.len();
    p.meta.terminal_types.retain(|t| !same(t, name));
    p.meta.terminal_types.len() != before
}

/// Rename terminal type `old` to `new`: in the project's list (where it is listed) and on every
/// device that has it. Refused when `new` is empty or another listed type has it. Returns how
/// many devices changed.
pub fn rename(p: &mut Project, old: &str, new: &str) -> Result<usize, String> {
    let new = new.trim();
    if new.is_empty() {
        return Err("give the terminal type a name".into());
    }
    if !same(old, new) && p.meta.terminal_types.iter().any(|t| same(t, new)) {
        return Err(format!("{new} is listed already"));
    }
    for t in &mut p.meta.terminal_types {
        if same(t, old) {
            *t = new.to_owned();
        }
    }
    let mut changed = 0;
    for d in p.devices.values_mut() {
        if let Some(v) = d.properties.get_mut(PROPERTY)
            && same(v, old)
        {
            *v = new.to_owned();
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Device, ProjectMeta};
    use crate::tag::DeviceTag;

    fn tag(s: &str) -> DeviceTag {
        match DeviceTag::parse(s) {
            Ok(t) => t,
            Err(e) => unreachable!("{s}: {e}"),
        }
    }

    fn typed(p: &mut Project, t: &str, ty: &str) {
        let mut d = Device::default();
        d.properties.insert(PROPERTY.into(), ty.into());
        p.devices.insert(tag(t), d);
    }

    fn project() -> Project {
        let mut p = Project::new("t");
        typed(&mut p, "-X1.1", "feed-through");
        typed(&mut p, "-X1.2", " Feed-through ");
        typed(&mut p, "-X1.3", "pe");
        p.meta.terminal_types = vec!["PE".into(), "fuse".into()];
        p
    }

    #[test]
    fn listed_types_come_first_then_the_ones_only_terminals_have() {
        let r = rows(&project());
        let names: Vec<_> = r.iter().map(|r| (r.name.as_str(), r.listed, r.terminals)).collect();
        assert_eq!(names, [("PE", true, 1), ("fuse", true, 0), ("feed-through", false, 2)]);
    }

    #[test]
    fn a_type_is_added_once_and_removed_while_terminals_keep_it() -> Result<(), String> {
        let mut p = project();
        add(&mut p, " feed-through ")?;
        assert_eq!(p.meta.terminal_types.last().map(String::as_str), Some("feed-through"));
        assert!(add(&mut p, "FEED-THROUGH").is_err(), "listed already, in any case");
        assert!(add(&mut p, "  ").is_err());
        assert!(remove(&mut p, "Feed-Through"));
        assert!(!remove(&mut p, "feed-through"));
        let kept = p.devices.get(&tag("-X1.1")).and_then(|d| d.properties.get(PROPERTY));
        assert_eq!(kept.map(String::as_str), Some("feed-through"));
        Ok(())
    }

    #[test]
    fn a_rename_follows_on_every_terminal() -> Result<(), String> {
        let mut p = project();
        assert_eq!(rename(&mut p, "PE", "PE 4 mm²")?, 1);
        assert_eq!(p.meta.terminal_types[0], "PE 4 mm²");
        let ty = |p: &Project, t: &str| p.devices.get(&tag(t)).and_then(|d| d.properties.get(PROPERTY)).cloned();
        assert_eq!(ty(&p, "-X1.3").as_deref(), Some("PE 4 mm²"));
        // An unlisted type is renamed on its terminals only.
        assert_eq!(rename(&mut p, "feed-through", "feed-through 2.5 mm²")?, 2);
        assert_eq!(p.meta.terminal_types.len(), 2);
        assert_eq!(ty(&p, "-X1.2").as_deref(), Some("feed-through 2.5 mm²"));
        assert!(rename(&mut p, "PE 4 mm²", "Fuse").is_err(), "taken");
        assert!(rename(&mut p, "PE 4 mm²", "").is_err());
        // Only the letter case changes: allowed.
        assert_eq!(rename(&mut p, "PE 4 mm²", "pe 4 mm²")?, 1);
        Ok(())
    }

    #[test]
    fn the_list_is_kept_in_project_toml() -> Result<(), String> {
        let p = project();
        let text = toml::to_string(&p.meta).map_err(|e| e.to_string())?;
        assert!(text.contains("terminal_types"), "{text}");
        let back: ProjectMeta = toml::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back.terminal_types, p.meta.terminal_types);
        let empty = toml::to_string(&ProjectMeta::new("t")).map_err(|e| e.to_string())?;
        assert!(!empty.contains("terminal_types"), "left out while empty: {empty}");
        Ok(())
    }
}
