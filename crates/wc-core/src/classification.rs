//! The project's classification: a tree of categories to file symbols and parts under
//! (`classification` in `project.toml`, the Library manager's Classification tab, #2035).
//!
//! A category is a path of names joined by `/` (`Motors/AC motors`): each `/` goes one level
//! down the tree. A symbol keeps its category as text (its `category`), and a part as its
//! `Category` property (else its symbol's), so a category the list does not have still works;
//! the tab shows it as used but not listed.

use std::collections::BTreeMap;

use crate::project::Project;

/// What joins the levels of a category path.
pub const SEPARATOR: char = '/';

/// `path` as the list keeps it: each level trimmed, empty levels dropped, joined by `/`
/// (` Motors / AC ` becomes `Motors/AC`).
pub fn normalize(path: &str) -> String {
    path.split(SEPARATOR)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn key(path: &str) -> String {
    normalize(path).to_lowercase()
}

/// Whether `a` and `b` name the same category: spaces around a level and letter case do not
/// count.
pub fn same(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

/// `category` with `old` (or the part of it that is `old`, for a category below it) changed to
/// `new`, or `None` when it is neither `old` nor below it. Letter case does not count.
pub fn renamed(category: &str, old: &str, new: &str) -> Option<String> {
    let cat = normalize(category);
    let old = normalize(old);
    if old.is_empty() || cat.is_empty() {
        return None;
    }
    let new = normalize(new);
    if cat.to_lowercase() == old.to_lowercase() {
        return Some(new);
    }
    let prefix = format!("{}{SEPARATOR}", old.to_lowercase());
    if cat.to_lowercase().starts_with(&prefix) {
        // Cut by levels, not bytes: lower case can change a non-ASCII name's length.
        let levels = old.split(SEPARATOR).count();
        let rest: Vec<&str> = cat.split(SEPARATOR).skip(levels).collect();
        return Some(format!("{new}{SEPARATOR}{}", rest.join("/")));
    }
    None
}

/// A category as the Library manager lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The whole path, as listed or as the first item that uses it writes it.
    pub path: String,
    /// How many levels down the tree it is (0 for a top category).
    pub depth: usize,
    /// Whether the project's list has it.
    pub listed: bool,
    /// How many symbols and parts are filed under it (not under a category below it).
    pub symbols: usize,
    pub parts: usize,
}

impl Row {
    /// Its own name: the last level of the path.
    pub fn name(&self) -> &str {
        self.path.rsplit(SEPARATOR).next().unwrap_or(&self.path)
    }
}

/// What a category is used by, for [`rows`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Symbol,
    Part,
}

/// The category tree: the project's listed categories, the ones `used` names (each with how
/// many symbols and parts use it) and every level above them, as a tree in name order (letter
/// case not counting), each parent before the categories below it.
pub fn rows<'a>(p: &Project, used: impl IntoIterator<Item = (&'a str, Use)>) -> Vec<Row> {
    let mut tree: BTreeMap<String, Row> = BTreeMap::new();
    fn entry<'r>(tree: &'r mut BTreeMap<String, Row>, path: &str) -> &'r mut Row {
        tree.entry(key(path)).or_insert_with(|| Row {
            path: path.to_owned(),
            depth: path.matches(SEPARATOR).count(),
            listed: false,
            symbols: 0,
            parts: 0,
        })
    }
    for c in &p.meta.classification {
        let c = normalize(c);
        if !c.is_empty() {
            entry(&mut tree, &c).listed = true;
        }
    }
    for (c, u) in used {
        let c = normalize(c);
        if c.is_empty() {
            continue;
        }
        let r = entry(&mut tree, &c);
        match u {
            Use::Symbol => r.symbols += 1,
            Use::Part => r.parts += 1,
        }
    }
    // Every level above a category is in the tree too.
    let paths: Vec<String> = tree.values().map(|r| r.path.clone()).collect();
    for path in paths {
        let levels: Vec<&str> = path.split(SEPARATOR).collect();
        for n in 1..levels.len() {
            let parent = levels.get(..n).map(|l| l.join("/")).unwrap_or_default();
            entry(&mut tree, &parent);
        }
    }
    let mut rows: Vec<Row> = tree.into_values().collect();
    rows.sort_by_key(|r| r.path.split(SEPARATOR).map(str::to_lowercase).collect::<Vec<_>>());
    rows
}

/// Add category `path` to the project's list. Refused when it is empty or listed already (in
/// any letter case).
pub fn add(p: &mut Project, path: &str) -> Result<(), String> {
    let path = normalize(path);
    if path.is_empty() {
        return Err("give the category a name".into());
    }
    if p.meta.classification.iter().any(|c| same(c, &path)) {
        return Err(format!("{path} is listed already"));
    }
    p.meta.classification.push(path);
    Ok(())
}

/// Take category `path` off the project's list. The categories below it, and the symbols and
/// parts filed under it, keep theirs. Returns whether it was listed.
pub fn remove(p: &mut Project, path: &str) -> bool {
    let before = p.meta.classification.len();
    p.meta.classification.retain(|c| !same(c, path));
    p.meta.classification.len() != before
}

/// Rename category `old` to `new` in the project's list: it and every listed category below it
/// (`Motors/AC` follows `Motors` renamed to `Drives` as `Drives/AC`). Refused when `new` is
/// empty, or another listed category, not one being renamed, has it.
pub fn rename(p: &mut Project, old: &str, new: &str) -> Result<(), String> {
    let new = normalize(new);
    if new.is_empty() {
        return Err("give the category a name".into());
    }
    // The new path itself, also when `old` is only used, not listed, and every listed one
    // that moves with it.
    let moved: Vec<String> = p
        .meta
        .classification
        .iter()
        .filter_map(|c| renamed(c, old, &new))
        .chain(std::iter::once(new.clone()))
        .collect();
    let taken = p
        .meta
        .classification
        .iter()
        .filter(|c| renamed(c, old, &new).is_none())
        .find(|c| moved.iter().any(|m| same(m, c)));
    if let Some(c) = taken {
        return Err(format!("{} is listed already", normalize(c)));
    }
    for c in &mut p.meta.classification {
        if let Some(n) = renamed(c, old, &new) {
            *c = n;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectMeta;

    fn project() -> Project {
        let mut p = Project::new("t");
        p.meta.classification = vec!["Motors/AC motors".into(), "Relays".into()];
        p
    }

    fn tree(rows: &[Row]) -> Vec<(String, usize, bool, usize, usize)> {
        rows.iter()
            .map(|r| (r.path.clone(), r.depth, r.listed, r.symbols, r.parts))
            .collect()
    }

    #[test]
    fn a_path_is_normalized_and_compared_without_case() {
        assert_eq!(normalize(" Motors / AC motors /"), "Motors/AC motors");
        assert_eq!(normalize(" / "), "");
        assert!(same("motors/ac MOTORS", "Motors / AC motors"));
        assert!(!same("Motors", "Motors/AC motors"));
    }

    #[test]
    fn the_tree_has_listed_and_used_categories_and_every_level_above_them() {
        let used = [
            ("relays", Use::Symbol),
            ("Relays", Use::Part),
            ("Motors / AC motors", Use::Symbol),
            ("Sensors/Inductive", Use::Part),
            ("  ", Use::Symbol),
        ];
        let r = rows(&project(), used);
        assert_eq!(
            tree(&r),
            [
                ("Motors".to_owned(), 0, false, 0, 0),
                ("Motors/AC motors".to_owned(), 1, true, 1, 0),
                ("Relays".to_owned(), 0, true, 1, 1),
                ("Sensors".to_owned(), 0, false, 0, 0),
                ("Sensors/Inductive".to_owned(), 1, false, 0, 1),
            ]
        );
        assert_eq!(r.get(1).map(Row::name), Some("AC motors"));
    }

    #[test]
    fn a_category_is_added_once_and_removed_while_the_ones_below_stay() -> Result<(), String> {
        let mut p = project();
        add(&mut p, " Motors ")?;
        assert_eq!(p.meta.classification.last().map(String::as_str), Some("Motors"));
        assert!(add(&mut p, "MOTORS").is_err(), "listed already, in any case");
        assert!(add(&mut p, " / ").is_err());
        assert!(remove(&mut p, "motors"));
        assert!(!remove(&mut p, "Motors"));
        assert_eq!(p.meta.classification, ["Motors/AC motors", "Relays"]);
        Ok(())
    }

    #[test]
    fn a_rename_moves_the_categories_below_it_too() -> Result<(), String> {
        let mut p = project();
        p.meta.classification.push("Motors".into());
        rename(&mut p, "motors", "Drives")?;
        assert_eq!(p.meta.classification, ["Drives/AC motors", "Relays", "Drives"]);
        assert!(rename(&mut p, "Drives", "relays").is_err(), "taken");
        assert!(rename(&mut p, "Drives", " ").is_err());
        // A category only items use is not renamed into a listed one either.
        assert!(rename(&mut p, "Sensors", "relays").is_err(), "taken");
        rename(&mut p, "Sensors", "Relays/Sensors")?;
        // Only the letter case changes: allowed.
        rename(&mut p, "Drives", "DRIVES")?;
        assert_eq!(p.meta.classification, ["DRIVES/AC motors", "Relays", "DRIVES"]);
        // Moved below another category.
        rename(&mut p, "DRIVES/AC motors", "Relays/Motor relays")?;
        assert_eq!(p.meta.classification, ["Relays/Motor relays", "Relays", "DRIVES"]);
        Ok(())
    }

    #[test]
    fn an_item_category_follows_a_rename_of_it_or_a_level_above_it() {
        assert_eq!(renamed("Motors", "motors", "Drives").as_deref(), Some("Drives"));
        assert_eq!(
            renamed("Motors / AC motors", "MOTORS", "Drives/Electric").as_deref(),
            Some("Drives/Electric/AC motors")
        );
        assert_eq!(renamed("Motorsport", "Motors", "Drives"), None);
        assert_eq!(renamed("", "Motors", "Drives"), None);
        assert_eq!(
            renamed("Ölpumpen/Groß", "ÖLPUMPEN", "Pumpen").as_deref(),
            Some("Pumpen/Groß")
        );
    }

    #[test]
    fn the_list_is_kept_in_project_toml() -> Result<(), String> {
        let p = project();
        let text = toml::to_string(&p.meta).map_err(|e| e.to_string())?;
        assert!(text.contains("classification"), "{text}");
        let back: ProjectMeta = toml::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back.classification, p.meta.classification);
        let empty = toml::to_string(&ProjectMeta::new("t")).map_err(|e| e.to_string())?;
        assert!(!empty.contains("classification"), "left out while empty: {empty}");
        Ok(())
    }
}
