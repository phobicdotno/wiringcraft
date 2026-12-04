//! The project's saved title blocks: named page templates ([`PageTemplate`]) kept beside the
//! one in use, to switch the project's frame and title block between them (`saved_title_block`
//! in `project.toml`, the Library manager's Title blocks tab, #2035).
//!
//! The project draws every page with [`crate::project::ProjectMeta::template`]; using a saved
//! title block copies it there, and saving copies that one into the list under a name.

use serde::{Deserialize, Serialize};

use crate::project::Project;
use crate::template::PageTemplate;

/// A page template saved under a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTitleBlock {
    pub name: String,
    pub template: PageTemplate,
}

/// Whether `a` and `b` name the same saved title block: spaces around them and letter case do
/// not count.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// A saved title block as the Library manager lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// Whether the project's pages are drawn with it now (its template is the one in use).
    pub in_use: bool,
    /// Its reference columns and boxes, for the list.
    pub columns: usize,
    pub boxes: usize,
    /// The numbers of the pages drawn with it as their own (Page properties, #2166), in page
    /// order.
    pub pages: Vec<String>,
}

/// The saved title blocks in their order.
pub fn rows(p: &Project) -> Vec<Row> {
    p.meta
        .saved_title_blocks
        .iter()
        .map(|s| Row {
            name: s.name.trim().to_owned(),
            in_use: s.template == p.meta.template,
            columns: s.template.columns,
            boxes: s.template.boxes.len(),
            pages: pages_using(p, &s.name),
        })
        .collect()
}

/// The numbers of the pages drawn with saved title block `name` as their own, in page order:
/// those that name it, except report pages (always on the project's template), and none while
/// it is not saved or cannot be used ([`Project::template_for`] falls back then). Deleting it
/// sends them back to the project's template.
pub fn pages_using(p: &Project, name: &str) -> Vec<String> {
    // The first one under the name, as `template_for` picks (a hand edit can save two).
    let usable = p
        .meta
        .saved_title_blocks
        .iter()
        .find(|s| same(&s.name, name))
        .is_some_and(|s| s.template.problem().is_none());
    if !usable {
        return Vec::new();
    }
    p.pages
        .iter()
        .filter(|page| page.report.is_none())
        .filter(|page| page.template.as_deref().is_some_and(|t| same(t, name)))
        .map(|page| page.number.clone())
        .collect()
}

fn checked_name<'a>(p: &Project, name: &'a str, except: Option<&str>) -> Result<&'a str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("give the title block a name".into());
    }
    let taken = p
        .meta
        .saved_title_blocks
        .iter()
        .any(|s| same(&s.name, name) && !except.is_some_and(|e| same(e, name)));
    if taken {
        return Err(format!("{name} is saved already"));
    }
    Ok(name)
}

/// Save the project's page template in use at the end of the list as `name`. Refused when the
/// name is empty or saved already (in any letter case).
pub fn save_current(p: &mut Project, name: &str) -> Result<(), String> {
    let name = checked_name(p, name, None)?.to_owned();
    let template = p.meta.template.clone();
    p.meta.saved_title_blocks.push(SavedTitleBlock { name, template });
    Ok(())
}

/// Replace saved title block `name` with the project's page template in use. Returns whether
/// it was saved.
pub fn update(p: &mut Project, name: &str) -> bool {
    let template = p.meta.template.clone();
    match p.meta.saved_title_blocks.iter_mut().find(|s| same(&s.name, name)) {
        Some(s) => {
            s.template = template;
            true
        }
        None => false,
    }
}

/// Draw the project's pages with saved title block `name`: it becomes the page template in use.
/// Refused when it is not saved, or cannot be used ([`PageTemplate::problem`], say after a hand
/// edit of `project.toml`).
pub fn apply(p: &mut Project, name: &str) -> Result<(), String> {
    let Some(s) = p.meta.saved_title_blocks.iter().find(|s| same(&s.name, name)) else {
        return Err(format!("{} is not saved", name.trim()));
    };
    if let Some(problem) = s.template.problem() {
        return Err(format!("{} cannot be used: {problem}", s.name.trim()));
    }
    p.meta.template = s.template.clone();
    Ok(())
}

/// Give saved title block `old` the name `new`, on the pages drawn with it too. Refused when `old` is not saved, or `new` is
/// empty or another saved title block has it.
pub fn rename(p: &mut Project, old: &str, new: &str) -> Result<(), String> {
    let new = checked_name(p, new, Some(old))?.to_owned();
    match p.meta.saved_title_blocks.iter_mut().find(|s| same(&s.name, old)) {
        Some(s) => {
            s.name.clone_from(&new);
        }
        None => return Err(format!("{} is not saved", old.trim())),
    }
    // Pages drawn with it follow the new name (#2166).
    for page in &mut p.pages {
        if page.template.as_deref().is_some_and(|t| same(t, old)) {
            page.template = Some(new.clone());
        }
    }
    Ok(())
}

/// Delete saved title block `name`; the template in use stays as it is, and pages that named it
/// ([`pages_using`]) are drawn with that again. Returns whether it was saved.
pub fn remove(p: &mut Project, name: &str) -> bool {
    let before = p.meta.saved_title_blocks.len();
    p.meta.saved_title_blocks.retain(|s| !same(&s.name, name));
    p.meta.saved_title_blocks.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide() -> PageTemplate {
        PageTemplate {
            columns: 8,
            ..PageTemplate::default()
        }
    }

    #[test]
    fn saved_title_blocks_are_saved_used_renamed_and_removed() {
        let mut p = Project::new("t");
        assert!(rows(&p).is_empty());
        assert_eq!(save_current(&mut p, " Standard "), Ok(()));
        assert_eq!(
            save_current(&mut p, "standard"),
            Err("standard is saved already".into())
        );
        assert_eq!(save_current(&mut p, "  "), Err("give the title block a name".into()));
        p.meta.template = wide();
        assert_eq!(save_current(&mut p, "Eight columns"), Ok(()));
        let r = rows(&p);
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].name.as_str(), r[0].in_use), ("Standard", false));
        assert_eq!(
            (r[1].name.as_str(), r[1].in_use, r[1].columns),
            ("Eight columns", true, 8)
        );

        assert_eq!(apply(&mut p, "STANDARD"), Ok(()));
        assert_eq!(p.meta.template, PageTemplate::default());
        assert!(rows(&p)[0].in_use);
        assert_eq!(apply(&mut p, "A3"), Err("A3 is not saved".into()));

        assert_eq!(
            rename(&mut p, "standard", "eight COLUMNS"),
            Err("eight COLUMNS is saved already".into())
        );
        assert_eq!(rename(&mut p, "standard", "STANDARD"), Ok(()), "a new letter case only");
        assert_eq!(rename(&mut p, "standard", "Plain"), Ok(()));
        assert_eq!(rename(&mut p, "A3", "A4"), Err("A3 is not saved".into()));
        assert_eq!(p.meta.saved_title_blocks[0].name, "Plain");

        p.meta.template = wide();
        assert!(update(&mut p, "plain"));
        assert_eq!(p.meta.saved_title_blocks[0].template, wide());
        assert!(!update(&mut p, "A3"));

        assert!(remove(&mut p, "PLAIN"));
        assert!(!remove(&mut p, "plain"));
        assert_eq!(p.meta.template, wide(), "removing keeps the template in use");
    }

    /// A saved title block that a hand edit broke is not put in use.
    #[test]
    fn a_broken_saved_title_block_is_not_used() {
        let mut p = Project::new("t");
        p.meta.saved_title_blocks.push(SavedTitleBlock {
            name: "Broken".into(),
            template: PageTemplate {
                columns: 0,
                ..PageTemplate::default()
            },
        });
        let Err(e) = apply(&mut p, "broken") else {
            unreachable!("a template without columns was used")
        };
        assert!(e.starts_with("Broken cannot be used: the column count"), "{e}");
        assert_eq!(p.meta.template, PageTemplate::default());
    }

    /// Saved title blocks are kept in project.toml and read back; none are written while the
    /// list is empty.
    #[test]
    fn saved_title_blocks_round_trip_through_project_toml() {
        let mut p = Project::new("t");
        let Ok(empty) = toml::to_string(&p.meta) else {
            unreachable!("project.toml did not serialize")
        };
        assert!(!empty.contains("saved_title_block"), "{empty}");
        p.meta.template = wide();
        assert_eq!(save_current(&mut p, "Eight columns"), Ok(()));
        let Ok(text) = toml::to_string(&p.meta) else {
            unreachable!("project.toml did not serialize")
        };
        assert!(text.contains("[[saved_title_block]]"), "{text}");
        let Ok(back) = toml::from_str::<crate::project::ProjectMeta>(&text) else {
            unreachable!("project.toml did not read back: {text}")
        };
        assert_eq!(back.saved_title_blocks, p.meta.saved_title_blocks);
    }

    /// A page names the saved title block it is drawn with: its columns count for the page's
    /// cross-references, an unknown or unusable one falls back to the project's template, a
    /// rename follows on the page, and the name is kept in the page file (#2166).
    #[test]
    fn a_page_is_drawn_with_the_saved_title_block_it_names() {
        use crate::project::Page;
        let mut p = Project::new("t");
        p.meta.template = wide();
        assert_eq!(save_current(&mut p, "Eight columns"), Ok(()));
        p.meta.template = PageTemplate::default();
        let mut page = Page::new("p1", "1", "");
        // At 3/4 of the page width (inside the frame margins): column 8 of 10, column 7 of 8.
        let (w, _) = page.size.mm();
        let x = w * 0.75;
        assert_eq!(p.template_for(&page), &p.meta.template);
        assert_eq!(p.column_of(&page, x), 8);
        page.template = Some("eight COLUMNS".into());
        assert_eq!(p.template_for(&page).columns, 8);
        assert_eq!(p.column_of(&page, x), 7);
        // Not saved (any more): the project's template.
        page.template = Some("A3".into());
        assert_eq!(p.template_for(&page), &p.meta.template);
        // Saved but unusable after a hand edit: the project's too.
        page.template = Some("Eight columns".into());
        p.meta.saved_title_blocks[0].template.columns = 0;
        assert_eq!(p.template_for(&page), &p.meta.template);
        p.meta.saved_title_blocks[0].template = wide();

        p.pages.push(page);
        p.pages.push(Page::new("p2", "2", ""));
        assert_eq!(rename(&mut p, "eight columns", "Wide"), Ok(()));
        assert_eq!(p.pages[0].template.as_deref(), Some("Wide"));
        assert_eq!(
            p.pages[1].template, None,
            "a page on the project's template stays on it"
        );
        assert_eq!(p.template_for(&p.pages[0]).columns, 8);
        assert_eq!(pages_using(&p, "WIDE"), ["1"]);
        assert_eq!(rows(&p)[0].pages, ["1"]);
        assert!(pages_using(&p, "Eight columns").is_empty());
        // A report page is framed with the project's template whatever it names (#2176 review).
        p.pages[1].template = Some("Wide".into());
        p.pages[1].report = Some("parts".into());
        assert_eq!(p.template_for(&p.pages[1]), &p.meta.template);
        assert_eq!(pages_using(&p, "wide"), ["1"]);
        // One that cannot be used draws no page, so it counts none (#2176 review).
        p.meta.saved_title_blocks[0].template.columns = 0;
        assert_eq!(p.template_for(&p.pages[0]), &p.meta.template);
        assert!(pages_using(&p, "wide").is_empty());
        assert!(rows(&p)[0].pages.is_empty());
        // A usable one saved under the same name after it (a hand edit) is not drawn either.
        p.meta.saved_title_blocks.push(SavedTitleBlock {
            name: "Wide".into(),
            template: wide(),
        });
        assert_eq!(p.template_for(&p.pages[0]), &p.meta.template);
        assert!(pages_using(&p, "wide").is_empty());
        p.meta.saved_title_blocks.pop();
        p.meta.saved_title_blocks[0].template = wide();
        p.pages[1].template = None;
        p.pages[1].report = None;

        let Ok(json) = serde_json::to_string(&p.pages[0]) else {
            unreachable!("the page did not serialize")
        };
        assert!(json.contains("\"template\":\"Wide\""), "{json}");
        let Ok(back) = serde_json::from_str::<Page>(&json) else {
            unreachable!("the page did not read back: {json}")
        };
        assert_eq!(back.template.as_deref(), Some("Wide"));
        let Ok(plain) = serde_json::to_string(&p.pages[1]) else {
            unreachable!("the page did not serialize")
        };
        assert!(!plain.contains("template"), "{plain}");
    }
}
