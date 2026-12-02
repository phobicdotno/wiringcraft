//! The project manager (File > Project manager, and on the start screen): a table of projects
//! with their title, description, number, customer, when they were made and last changed and
//! by whom, and their page count. Two tabs: the recently opened projects, and every project
//! found in the projects folders named in the preferences. A filter box looks through every
//! column, a column heading sorts by it, and the selected project opens or, when its folder is
//! gone, comes off the recent list. The selected project can also be duplicated under a new
//! name or moved to the system's recycle bin.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, RichText};
use wc_core::project::ProjectMeta;
use wc_core::store::{PAGE_SUFFIX, PAGES_DIR, PROJECT_FILE};

use crate::actions::Action;
use crate::theme::Theme;

pub const WINDOW_TITLE: &str = "Project manager";

/// When a project was made or last changed, and by whom when its git history says.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// Empty when only the file's time is known.
    pub by: String,
}

impl Stamp {
    fn text(&self) -> String {
        if self.by.is_empty() {
            self.date.clone()
        } else {
            format!("{} {}", self.date, self.by)
        }
    }
}

/// One project as the table shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub dir: PathBuf,
    /// The project's name, or the folder's name when its project file cannot be read.
    pub title: String,
    pub description: String,
    pub number: String,
    pub customer: String,
    pub pages: usize,
    /// Why the pages could not all be counted (the page folder cannot be read): the count
    /// shows as unknown.
    pub pages_problem: Option<String>,
    pub created: Option<Stamp>,
    pub modified: Option<Stamp>,
    /// Why the project cannot be opened (its folder is gone, its project file is broken), or
    /// `None` when it can.
    pub problem: Option<String>,
    /// Why the dates come from the files although the project is in a repository (git
    /// failed), shown on hover.
    pub dates_problem: Option<String>,
    /// The dates were looked up (they come from git, so they are read off the window's thread).
    dated: bool,
}

/// A project's dates as [`dates_of`] finds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Dates {
    pub created: Option<Stamp>,
    pub modified: Option<Stamp>,
    pub problem: Option<String>,
}

/// When the project in `dir` was made and last changed: from its git history when it has one,
/// else from its files' times (without a name). Git that fails is said in `problem`, with the
/// files' times instead. Runs git, so it is called off the window's thread.
pub fn dates_of(dir: &Path) -> Dates {
    let problem = match wc_vcs::Git::new(dir).first_and_last_commit() {
        Ok(Some(((c_date, c_by), (m_date, m_by)))) => {
            return Dates {
                created: Some(Stamp { date: c_date, by: c_by }),
                modified: Some(Stamp { date: m_date, by: m_by }),
                problem: None,
            };
        }
        Ok(None) => None,
        Err(e) => Some(format!("dates from the files: the history cannot be read: {e}")),
    };
    let meta = std::fs::metadata(dir.join(PROJECT_FILE)).ok();
    Dates {
        created: meta.as_ref().and_then(|m| m.created().ok()).map(|t| Stamp {
            date: date_of(t),
            by: String::new(),
        }),
        modified: newest_change(dir).map(|t| Stamp {
            date: date_of(t),
            by: String::new(),
        }),
        problem,
    }
}

impl Row {
    /// The project in `dir` as far as it can be read without its pages: the project file and
    /// a count of the page files. The dates follow with [`dates_of`], looked up off the UI thread.
    pub fn read(dir: &Path) -> Self {
        let folder_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.display().to_string());
        let mut row = Row {
            dir: dir.to_path_buf(),
            title: folder_name,
            description: String::new(),
            number: String::new(),
            customer: String::new(),
            pages: 0,
            pages_problem: None,
            created: None,
            modified: None,
            problem: crate::recent_problem(dir),
            dates_problem: None,
            dated: false,
        };
        if row.problem.is_some() {
            row.dated = true;
            return row;
        }
        let file = dir.join(PROJECT_FILE);
        let meta = std::fs::read_to_string(&file)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => format!("no {PROJECT_FILE}"),
                _ => format!("{PROJECT_FILE} cannot be read: {e}"),
            })
            .and_then(|text| {
                toml::from_str::<ProjectMeta>(&text).map_err(|e| format!("{PROJECT_FILE} is broken: {}", e.message()))
            });
        match meta {
            Ok(meta) => {
                let field = |k: &str| meta.title_block.get(k).map(|v| v.trim().to_owned()).unwrap_or_default();
                if !meta.name.trim().is_empty() {
                    row.title = meta.name.trim().to_owned();
                }
                row.description = field("description");
                row.number = field("project_number");
                row.customer = field("customer");
            }
            Err(why) => row.problem = Some(why),
        }
        // A project without a page folder has no pages; one that cannot be read leaves the
        // count unknown, with the reason.
        let pages = dir.join(PAGES_DIR);
        match std::fs::read_dir(&pages) {
            Ok(entries) => {
                for e in entries {
                    match e {
                        Ok(e) if e.file_name().to_str().is_some_and(|n| n.ends_with(PAGE_SUFFIX)) => row.pages += 1,
                        Ok(_) => {}
                        Err(e) => {
                            row.pages_problem = Some(format!("{} cannot be read: {e}", pages.display()));
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => row.pages_problem = Some(format!("{} cannot be read: {e}", pages.display())),
        }
        row
    }

    /// Look up when the project was made and last changed, here and now (see [`dates_of`]).
    #[cfg(test)]
    pub fn date(&mut self) {
        if !self.dated {
            self.set_dates(dates_of(&self.dir));
        }
    }

    fn set_dates(&mut self, d: Dates) {
        self.created = d.created;
        self.modified = d.modified;
        self.dates_problem = d.problem;
        self.dated = true;
    }

    /// The row's hover text: its folder, and what could not be read.
    fn hover(&self) -> String {
        let mut text = self.dir.display().to_string();
        for p in [&self.pages_problem, &self.dates_problem].into_iter().flatten() {
            text.push('\n');
            text.push_str(p);
        }
        text
    }

    /// The row's text in `column`, as the table shows it.
    pub fn cell(&self, column: Column) -> String {
        match column {
            Column::Title => self.title.clone(),
            // A project that cannot be opened says why in its place.
            Column::Description => self.problem.clone().unwrap_or_else(|| self.description.clone()),
            Column::Number => self.number.clone(),
            Column::Customer => self.customer.clone(),
            Column::Created => self.created.as_ref().map(Stamp::text).unwrap_or_default(),
            Column::Modified => self.modified.as_ref().map(Stamp::text).unwrap_or_default(),
            Column::Pages => match (&self.problem, &self.pages_problem) {
                (Some(_), _) => String::new(),
                (None, Some(_)) => "?".to_owned(),
                (None, None) => self.pages.to_string(),
            },
        }
    }

    /// Whether every word of `filter` is in one of the columns (or in the folder's path), any
    /// case. An empty filter keeps every row.
    pub fn matches(&self, filter: &str) -> bool {
        let mut text: String = Column::ALL.iter().map(|c| self.cell(*c) + "\n").collect();
        text.push_str(&self.dir.display().to_string());
        let text = text.to_lowercase();
        filter.to_lowercase().split_whitespace().all(|w| text.contains(w))
    }
}

/// The date (UTC) of a file time.
fn date_of(t: std::time::SystemTime) -> String {
    let secs = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, m, d) = wc_core::base::civil_date((secs / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The newest change time of the project file, the devices and the pages.
fn newest_change(dir: &Path) -> Option<std::time::SystemTime> {
    let mut times: Vec<std::time::SystemTime> = [PROJECT_FILE, wc_core::store::DEVICES_FILE]
        .iter()
        .filter_map(|f| std::fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok())
        .collect();
    if let Ok(entries) = std::fs::read_dir(dir.join(PAGES_DIR)) {
        times.extend(entries.filter_map(|e| e.ok()?.metadata().ok()?.modified().ok()));
    }
    times.into_iter().max()
}

/// The project folders in `folders`: each folder that is a project itself, and each project
/// folder right inside one. Sorted and without repeats. Also, for each folder (or entry in
/// one) that cannot be read, which one and why.
pub fn find_projects(folders: &[PathBuf]) -> (Vec<PathBuf>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for f in folders {
        if f.join(PROJECT_FILE).is_file() {
            found.push(f.clone());
        }
        let entries = match std::fs::read_dir(f) {
            Ok(entries) => entries,
            Err(e) => {
                problems.push(format!("{} cannot be read: {e}", f.display()));
                continue;
            }
        };
        for e in entries {
            match e {
                Ok(e) => {
                    let p = e.path();
                    if p.is_dir() && p.join(PROJECT_FILE).is_file() {
                        found.push(p);
                    }
                }
                Err(e) => problems.push(format!("an entry of {} cannot be read: {e}", f.display())),
            }
        }
    }
    found.sort();
    found.dedup();
    (found, problems)
}

/// The table's columns, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Title,
    Description,
    Number,
    Customer,
    Created,
    Modified,
    Pages,
}

impl Column {
    pub const ALL: [Column; 7] = [
        Column::Title,
        Column::Description,
        Column::Number,
        Column::Customer,
        Column::Created,
        Column::Modified,
        Column::Pages,
    ];

    pub fn heading(self) -> &'static str {
        match self {
            Column::Title => "Title",
            Column::Description => "Description",
            Column::Number => "Project number",
            Column::Customer => "Customer",
            Column::Created => "Created",
            Column::Modified => "Modified",
            Column::Pages => "Pages",
        }
    }

    fn width(self) -> f32 {
        match self {
            Column::Title => 170.0,
            Column::Description => 200.0,
            Column::Number | Column::Customer => 110.0,
            Column::Created | Column::Modified => 150.0,
            Column::Pages => 50.0,
        }
    }
}

/// The two lists the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Recent,
    All,
}

/// What the window asks the app to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    None,
    Open(PathBuf),
    /// Take this folder off the recent projects.
    Forget(PathBuf),
    /// Show the folder picker and add the folder picked to the projects folders.
    PickFolder,
    /// Add this typed folder to the projects folders.
    AddFolder(PathBuf),
    /// Take this folder off the projects folders.
    RemoveFolder(PathBuf),
    /// A command of the app's (New project, Open archive).
    Run(Action),
    /// Copy the project in the first folder to a new folder next to it, named (folder and
    /// project name) after the second (see [`duplicate`]).
    Duplicate(PathBuf, String),
    /// Move this project folder to the recycle bin; the name has been confirmed (see [`delete`]).
    Delete(PathBuf),
    /// Show the Project properties form for the project in this folder, without opening it.
    Properties(PathBuf),
    /// Show the pages of the project in this folder read-only, without opening it.
    Preview(PathBuf),
    Close,
}

/// The project manager's Duplicate: copy the project in `dir`, its git history included, into a
/// new folder `name` next to it and give the copy that project name. The copy is made as Save as
/// makes one (links left out, libraries outside the project pointed at from the new place).
/// The copy is of the project as last saved. The new name is saved with the copy in one step,
/// so a copy that fails is taken away again and never left with the old name. Returns the
/// copy's folder and the links in the project folder that were left out.
pub fn duplicate(dir: &Path, name: &str) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name for the copy.".into());
    }
    if name == "." || name == ".." || name.contains(['/', '\\']) || Path::new(name).components().count() != 1 {
        return Err(format!("{name} cannot be a folder name; leave out / and \\."));
    }
    let Some(parent) = dir.parent() else {
        return Err(format!("{} has no folder around it to put the copy in.", dir.display()));
    };
    let target = parent.join(name);
    if target.exists() {
        return Err(format!("{} already exists; pick another name.", target.display()));
    }
    let mut open = crate::state::Open::load(dir).map_err(|e| format!("{} cannot be read: {e}", dir.display()))?;
    open.project.meta.name = name.to_owned();
    open.save_as(&target)
}

/// What a copy left out, for the message after it: " N link(s) in the project folder were
/// not copied: a, b." naming up to five, so a file the project reaches through a link can be
/// put in the copy by hand. Empty when nothing was left out.
pub fn links_left_out(links: &[PathBuf]) -> String {
    if links.is_empty() {
        return String::new();
    }
    let shown: Vec<String> = links.iter().take(5).map(|l| l.display().to_string()).collect();
    let more = links.len().saturating_sub(shown.len());
    format!(
        " {} link(s) in the project folder were not copied: {}{}.",
        links.len(),
        shown.join(", "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        }
    )
}

/// The project manager's Delete: move the project folder `dir` to the recycle bin with `bin`
/// (the system's in the app, a stand-in in tests); never removed for good. Refused for the
/// project that is open (`open`), for a folder that holds it (a project with projects inside
/// it), and for a folder that is not a project.
pub fn delete(dir: &Path, open: Option<&Path>, bin: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    // Both walked as the file system walks them, so another letter case, a link or `..`
    // cannot hide the open project.
    let inside = |o: &Path| match (o.canonicalize(), dir.canonicalize()) {
        (Ok(o), Ok(d)) => o.starts_with(d),
        _ => o.starts_with(dir),
    };
    if let Some(o) = open.filter(|o| inside(o)) {
        let same = match (o.canonicalize(), dir.canonicalize()) {
            (Ok(o), Ok(d)) => o == d,
            _ => o == dir,
        };
        return Err(if same {
            format!("{} is the project that is open; close it first.", dir.display())
        } else {
            format!(
                "{} holds the project that is open ({}); close it first.",
                dir.display(),
                o.display()
            )
        });
    }
    if !dir.join(PROJECT_FILE).is_file() {
        return Err(format!(
            "{} holds no {PROJECT_FILE}; only a project folder is deleted here.",
            dir.display()
        ));
    }
    bin(dir).map_err(|e| format!("{} could not be moved to the recycle bin: {e}", dir.display()))
}

/// What the window is asking about the selected project before acting.
#[derive(Debug, Clone, PartialEq)]
enum Asking {
    /// The name for a copy of this project, as typed so far.
    Duplicate(PathBuf, String),
    /// Whether to move this project folder to the recycle bin.
    Delete(PathBuf),
}

/// The window's tab, filter, sort and rows.
#[derive(Debug, Default)]
pub struct ProjectManager {
    pub tab: Tab,
    pub filter: String,
    /// The column sorted by and whether descending; `None` keeps the list's own order (the
    /// recent list newest first, the found projects by path).
    pub sort: Option<(Column, bool)>,
    pub selected: Option<PathBuf>,
    /// A folder typed to add to the projects folders.
    pub typed_folder: String,
    /// Why the typed folder could not be added.
    typed_problem: Option<String>,
    /// A question about the selected project (the copy's name, or Delete's confirmation).
    asking: Option<Asking>,
    /// What came of the last Duplicate or Delete, shown under the buttons.
    pub note: Option<String>,
    rows: Vec<Row>,
    /// The projects folders (or entries in them) that could not be read, for the All tab.
    folder_problems: Vec<String>,
    /// The folders `rows` were read for: read again when the list or the tab changes.
    read_for: Option<(Tab, Vec<PathBuf>)>,
    /// The dates of the rows, from the thread that looks them up; replaced when the rows are
    /// read again, so dates for rows read before never land on the new ones.
    dating: Option<mpsc::Receiver<(usize, Dates)>>,
}

impl ProjectManager {
    /// Read the rows again when the tab or its folders changed (or [`ProjectManager::reload`]
    /// asked for it). `recent` is the recent list; `folders` the projects folders.
    pub fn refresh(&mut self, recent: &[PathBuf], folders: &[PathBuf]) {
        let list = match self.tab {
            Tab::Recent => recent.to_vec(),
            Tab::All => folders.to_vec(),
        };
        let key = (self.tab, list);
        if self.read_for.as_ref() == Some(&key) {
            return;
        }
        let dirs = match self.tab {
            Tab::Recent => {
                self.folder_problems.clear();
                key.1.clone()
            }
            Tab::All => {
                let (dirs, problems) = find_projects(&key.1);
                self.folder_problems = problems;
                dirs
            }
        };
        self.rows = dirs.iter().map(|d| Row::read(d)).collect();
        self.read_for = Some(key);
        // The thread dating the rows before stops when it next finds no one listening.
        self.dating = None;
    }

    /// Start looking up the dates of the rows that have none, on a thread of its own: git can
    /// take a while on a large history or slow storage, and the window must keep painting.
    /// `wake` (the window's context) is asked to paint again as each row's dates come in.
    pub fn start_dating(&mut self, wake: Option<egui::Context>) {
        if self.dating.is_some() {
            return;
        }
        let todo: Vec<(usize, PathBuf)> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.dated)
            .map(|(i, r)| (i, r.dir.clone()))
            .collect();
        if todo.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.dating = Some(rx);
        std::thread::spawn(move || {
            for (i, dir) in todo {
                if tx.send((i, dates_of(&dir))).is_err() {
                    return;
                }
                if let Some(ctx) = &wake {
                    ctx.request_repaint();
                }
            }
        });
    }

    /// Take in the dates the dating thread has found so far. Returns whether some rows are
    /// still waiting for theirs.
    pub fn take_dates(&mut self) -> bool {
        if let Some(rx) = &self.dating {
            while let Ok((i, d)) = rx.try_recv() {
                if let Some(r) = self.rows.get_mut(i) {
                    r.set_dates(d);
                }
            }
        }
        self.rows.iter().any(|r| !r.dated)
    }

    /// Read every row again on the next [`ProjectManager::refresh`].
    pub fn reload(&mut self) {
        self.read_for = None;
    }

    /// The rows the filter keeps, in the order chosen.
    pub fn shown(&self) -> Vec<&Row> {
        let mut rows: Vec<&Row> = self.rows.iter().filter(|r| r.matches(&self.filter)).collect();
        if let Some((column, descending)) = self.sort {
            rows.sort_by(|a, b| {
                let o = match column {
                    Column::Pages => a.pages.cmp(&b.pages),
                    Column::Created => a.created.cmp(&b.created),
                    Column::Modified => a.modified.cmp(&b.modified),
                    c => a.cell(c).to_lowercase().cmp(&b.cell(c).to_lowercase()),
                };
                if descending { o.reverse() } else { o }
            });
        }
        rows
    }

    /// The selected row, when the filter still shows it: a selected project the filter hides
    /// is not opened or forgotten by the buttons.
    pub fn chosen(&self) -> Option<Row> {
        let dir = self.selected.as_deref()?;
        self.shown().into_iter().find(|r| r.dir == dir).cloned()
    }

    /// A click on a column heading: sort by it, then the other way round, then not at all.
    pub fn sort_by(&mut self, column: Column) {
        self.sort = match self.sort {
            Some((c, false)) if c == column => Some((column, true)),
            Some((c, true)) if c == column => None,
            _ => Some((column, false)),
        };
    }

    /// Draw the window. `recent` and `folders` are the recent list and the projects folders.
    pub fn show(&mut self, ctx: &egui::Context, recent: &[PathBuf], folders: &[PathBuf]) -> Outcome {
        self.refresh(recent, folders);
        self.start_dating(Some(ctx.clone()));
        self.take_dates();
        let mut out = Outcome::None;
        let mut open = true;
        egui::Window::new(WINDOW_TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([900.0, 460.0])
            .show(ctx, |ui| self.contents(ui, folders, &mut out));
        if !open {
            out = Outcome::Close;
        }
        out
    }

    fn contents(&mut self, ui: &mut egui::Ui, folders: &[PathBuf], out: &mut Outcome) {
        let t = Theme::of(ui.ctx());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Recent, "Recent")
                .on_hover_text("The projects opened lately");
            ui.selectable_value(&mut self.tab, Tab::All, "All")
                .on_hover_text("Every project in the projects folders");
            ui.separator();
            ui.label("Filter:");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("words in any column")
                    .desired_width(220.0),
            );
            if ui.button("Refresh").on_hover_text("Read the projects again").clicked() {
                self.reload();
            }
        });
        if self.tab == Tab::All {
            self.folders(ui, folders, out);
        }
        ui.separator();
        let shown: Vec<Row> = self.shown().into_iter().cloned().collect();
        ui.horizontal(|ui| {
            for c in Column::ALL {
                let arrow = match self.sort {
                    Some((s, false)) if s == c => " ▲",
                    Some((s, true)) if s == c => " ▼",
                    _ => "",
                };
                let heading = egui::Button::new(RichText::new(format!("{}{arrow}", c.heading())).strong())
                    .frame(false)
                    .min_size(egui::vec2(c.width(), 0.0));
                if ui
                    .add_sized([c.width(), 18.0], heading)
                    .on_hover_text("Sort by this column")
                    .clicked()
                {
                    self.sort_by(c);
                }
            }
        });
        let row_height = 22.0;
        let footer = 40.0;
        egui::ScrollArea::both()
            .id_salt("project-manager-rows")
            .max_height((ui.available_height() - footer).max(row_height * 3.0))
            .auto_shrink([false, false])
            .show_rows(ui, row_height, shown.len(), |ui, range| {
                for r in shown.get(range).unwrap_or_default() {
                    let selected = self.selected.as_ref() == Some(&r.dir);
                    let response = ui
                        .horizontal(|ui| {
                            for c in Column::ALL {
                                let text = match (c, &r.problem) {
                                    (Column::Description, Some(_)) => RichText::new(r.cell(c)).color(t.muted).italics(),
                                    (_, Some(_)) => RichText::new(r.cell(c)).color(t.muted),
                                    _ => RichText::new(r.cell(c)),
                                };
                                let cell = egui::Button::new(text).frame(false).selected(selected).truncate();
                                let resp = ui.add_sized([c.width(), row_height - 4.0], cell);
                                if resp.clicked() {
                                    self.selected = Some(r.dir.clone());
                                }
                                if resp.double_clicked() && r.problem.is_none() {
                                    *out = Outcome::Open(r.dir.clone());
                                }
                            }
                        })
                        .response;
                    response.on_hover_text(r.hover());
                }
            });
        if shown.is_empty() {
            let empty = match (self.tab, self.filter.trim().is_empty()) {
                (_, false) => "No project matches the filter.",
                (Tab::Recent, true) => "No recent projects.",
                (Tab::All, true) => "No projects in the projects folders.",
            };
            ui.label(RichText::new(empty).color(t.muted));
        }
        ui.separator();
        let chosen = self.chosen();
        ui.horizontal(|ui| {
            let can_open = chosen.as_ref().is_some_and(|r| r.problem.is_none());
            if ui
                .add_enabled(can_open, egui::Button::new("Open"))
                .on_hover_text("Open the selected project")
                .clicked()
                && let Some(r) = &chosen
            {
                *out = Outcome::Open(r.dir.clone());
            }
            let in_recent = self.tab == Tab::Recent && chosen.is_some();
            if ui
                .add_enabled(in_recent, egui::Button::new("Remove from recent projects"))
                .on_hover_text("Take the selected project off the recent list; its folder stays as it is")
                .clicked()
                && let Some(r) = &chosen
            {
                *out = Outcome::Forget(r.dir.clone());
            }
            let can_act = chosen.as_ref().is_some_and(|r| r.problem.is_none());
            if ui
                .add_enabled(can_act, egui::Button::new("Properties…"))
                .on_hover_text(
                    "Edit the selected project's name, title-block fields, locations and revisions without opening it",
                )
                .clicked()
                && let Some(r) = &chosen
            {
                *out = Outcome::Properties(r.dir.clone());
            }
            if ui
                .add_enabled(can_act, egui::Button::new("Preview…"))
                .on_hover_text("Look through the selected project's pages read-only, without opening it")
                .clicked()
                && let Some(r) = &chosen
            {
                *out = Outcome::Preview(r.dir.clone());
            }
            if ui
                .add_enabled(can_act, egui::Button::new("Duplicate…"))
                .on_hover_text("Copy the selected project, its history included, under a new name next to it")
                .clicked()
                && let Some(r) = &chosen
            {
                self.ask_duplicate(r);
            }
            if ui
                .add_enabled(can_act, egui::Button::new("Delete…"))
                .on_hover_text("Move the selected project's folder to the recycle bin, after asking")
                .clicked()
                && let Some(r) = &chosen
            {
                self.asking = Some(Asking::Delete(r.dir.clone()));
            }
            ui.separator();
            for a in [Action::NewProject, Action::OpenArchive] {
                let info = a.info();
                if ui.button(info.label).on_hover_text(info.tip).clicked() {
                    *out = Outcome::Run(a);
                }
            }
        });
        self.question(ui, out);
        if let Some(note) = &self.note {
            ui.label(RichText::new(note).color(t.muted));
        }
    }

    /// Start asking for the name of a copy of `r`: its folder name with " copy" after it.
    fn ask_duplicate(&mut self, r: &Row) {
        let base = r
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.asking = Some(Asking::Duplicate(r.dir.clone(), format!("{base} copy")));
        self.note = None;
    }

    /// Duplicate's name field or Delete's confirmation, with their buttons.
    fn question(&mut self, ui: &mut egui::Ui, out: &mut Outcome) {
        let mut done = false;
        match &mut self.asking {
            None => {}
            Some(Asking::Duplicate(dir, name)) => {
                ui.horizontal(|ui| {
                    ui.label("Name of the copy:");
                    ui.add(egui::TextEdit::singleline(name).desired_width(240.0));
                    let ok = !name.trim().is_empty();
                    if ui
                        .add_enabled(ok, egui::Button::new("Duplicate"))
                        .on_hover_text("Make the copy in a folder of this name next to the project")
                        .clicked()
                    {
                        *out = Outcome::Duplicate(dir.clone(), name.trim().to_owned());
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            }
            Some(Asking::Delete(dir)) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Move {} to the recycle bin?", dir.display()));
                    if ui
                        .button("Delete")
                        .on_hover_text("Move the folder to the recycle bin; it can be put back from there")
                        .clicked()
                    {
                        *out = Outcome::Delete(dir.clone());
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            }
        }
        if done {
            self.asking = None;
        }
    }

    /// After a Duplicate: list the copy and select it, naming the links the copy left out.
    /// The copy is shown on the Recent tab (where the app remembered it; the All tab may not
    /// search the folder it was put in), with a filter it does not match cleared.
    pub fn duplicated(&mut self, copy: PathBuf, links: &[PathBuf]) {
        self.note = Some(format!("Copied to {}.{}", copy.display(), links_left_out(links)));
        self.tab = Tab::Recent;
        if !Row::read(&copy).matches(&self.filter) {
            self.filter.clear();
        }
        self.selected = Some(copy);
        self.reload();
    }

    /// After a Delete: the folder is gone, so read the rows again.
    pub fn deleted(&mut self, dir: &Path) {
        self.note = Some(format!("{} was moved to the recycle bin.", dir.display()));
        if self.selected.as_deref() == Some(dir) {
            self.selected = None;
        }
        self.reload();
    }

    /// The All tab's projects folders: each with a button to take it off, and a field and a
    /// picker to add one.
    fn folders(&mut self, ui: &mut egui::Ui, folders: &[PathBuf], out: &mut Outcome) {
        let t = Theme::of(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            ui.label("Projects folders:");
            // The last folder stays: without one the default projects folder would come back.
            let removable = folders.len() > 1;
            for f in folders {
                ui.label(RichText::new(f.display().to_string()).color(t.muted));
                if ui
                    .add_enabled(removable, egui::Button::new("✕").small())
                    .on_hover_text("Stop looking in this folder")
                    .on_disabled_hover_text("The only projects folder stays; add another one first")
                    .clicked()
                {
                    *out = Outcome::RemoveFolder(f.clone());
                }
            }
        });
        for p in &self.folder_problems {
            ui.label(RichText::new(p).color(t.muted).italics());
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.typed_folder)
                    .hint_text("a folder that holds projects")
                    .desired_width(300.0),
            );
            let typed = self.typed_folder.trim().to_owned();
            if ui.add_enabled(!typed.is_empty(), egui::Button::new("Add")).clicked() {
                self.add_typed(&typed, out);
            }
            if ui
                .button("Browse…")
                .on_hover_text("Pick a folder that holds projects")
                .clicked()
            {
                *out = Outcome::PickFolder;
            }
        });
        if let Some(why) = &self.typed_problem {
            ui.label(RichText::new(why).color(t.muted).italics());
        }
    }

    /// Add the typed folder, read as a typed project folder is (`~` is the home folder, a
    /// relative path is in the default projects folder). One that cannot be read that way
    /// stays in the field with the reason under it.
    fn add_typed(&mut self, typed: &str, out: &mut Outcome) {
        match crate::prefs::project_path(typed) {
            Ok(dir) => {
                *out = Outcome::AddFolder(dir);
                self.typed_folder.clear();
                self.typed_problem = None;
            }
            Err(why) => self.typed_problem = Some(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(dir: &Path, name: &str, fields: &[(&str, &str)], pages: usize) {
        let Ok(mut p) = wc_core::store::create(dir, name) else {
            unreachable!("a project can be made in a temporary folder")
        };
        for (k, v) in fields {
            p.meta.title_block.insert((*k).into(), (*v).into());
        }
        for i in 1..pages {
            p.pages.push(wc_core::Page::new(
                format!("p{:04}", i + 1),
                (i + 1).to_string(),
                "Page",
            ));
        }
        let Ok(_) = wc_core::store::save(dir, &p) else {
            unreachable!("the project saves")
        };
    }

    #[test]
    fn a_row_shows_the_project_file_and_the_page_count() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let dir = tmp.path().join("pumps");
        project(
            &dir,
            "Pump station",
            &[
                ("description", "Two pumps"),
                ("project_number", "P-17"),
                ("customer", "Acme"),
            ],
            3,
        );
        let mut row = Row::read(&dir);
        assert_eq!(row.title, "Pump station");
        assert_eq!(row.description, "Two pumps");
        assert_eq!(row.number, "P-17");
        assert_eq!(row.customer, "Acme");
        assert_eq!(row.pages, 3);
        assert_eq!(row.problem, None);
        assert_eq!(row.created, None, "dates are read later");
        row.date();
        let today = wc_core::base::today();
        let modified = row.modified.as_ref().map(|s| s.date.clone());
        assert_eq!(modified.as_deref(), Some(today.as_str()), "no git: the files' time");
        assert!(
            row.modified.as_ref().is_some_and(|s| s.by.is_empty()),
            "no git: no name"
        );

        let git = wc_vcs::Git::new(&dir);
        let Ok(()) = git.init() else {
            unreachable!("git is installed")
        };
        // A fixed author date in UTC: the date does not depend on the clock or time zone.
        let amended = std::process::Command::new("git")
            .args([
                // CI runners have no git identity: give one, as wc-vcs does.
                "-c",
                "user.name=WiringCraft",
                "-c",
                "user.email=wiringcraft@localhost",
                "commit",
                "--amend",
                "--no-edit",
                "-q",
                "--date=2020-05-04T12:00:00+00:00",
            ])
            .current_dir(&dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .status();
        assert!(amended.is_ok_and(|s| s.success()), "the first commit can be amended");
        let mut row = Row::read(&dir);
        row.date();
        assert!(
            row.created
                .as_ref()
                .is_some_and(|s| s.date == "2020-05-04" && !s.by.is_empty()),
            "from git: {:?}",
            row.created
        );
        assert_eq!(row.dates_problem, None);
    }

    #[test]
    fn a_missing_or_broken_project_says_why() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let gone = Row::read(&tmp.path().join("gone"));
        assert_eq!(gone.title, "gone");
        assert_eq!(gone.problem.as_deref(), Some("folder not found"));
        assert_eq!(gone.cell(Column::Pages), "");

        let broken = tmp.path().join("broken");
        let Ok(()) = std::fs::create_dir_all(&broken) else {
            unreachable!()
        };
        assert_eq!(Row::read(&broken).problem.as_deref(), Some("no project.toml"));
        let Ok(()) = std::fs::write(broken.join(PROJECT_FILE), "name = [") else {
            unreachable!()
        };
        let why = Row::read(&broken).problem.unwrap_or_default();
        assert!(why.starts_with("project.toml is broken"), "{why}");
    }

    #[test]
    fn projects_are_found_in_and_right_inside_the_folders() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let root = tmp.path();
        project(&root.join("a"), "A", &[], 1);
        project(&root.join("b"), "B", &[], 1);
        project(&root.join("deep/c"), "C", &[], 1);
        let Ok(()) = std::fs::create_dir_all(root.join("not-a-project")) else {
            unreachable!()
        };
        let (found, problems) = find_projects(&[root.to_path_buf(), root.join("a"), root.join("gone")]);
        assert_eq!(found, vec![root.join("a"), root.join("b")], "deep/c is two levels down");
        // The folder that is not there is said, with its path.
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("gone") && problems[0].contains("cannot be read"),
            "{problems:?}"
        );
    }

    /// A page folder that cannot be read leaves the page count unknown, with the reason on
    /// hover, rather than showing 0 pages.
    #[test]
    fn unreadable_pages_are_not_counted_as_none() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let dir = tmp.path().join("odd");
        project(&dir, "Odd", &[], 1);
        // The page folder replaced by a file: it cannot be listed.
        let pages = dir.join(PAGES_DIR);
        let Ok(()) = std::fs::remove_dir_all(&pages) else {
            unreachable!()
        };
        let Ok(()) = std::fs::write(&pages, "not a folder") else {
            unreachable!()
        };
        let row = Row::read(&dir);
        assert_eq!(row.problem, None, "the project itself opens");
        assert_eq!(row.cell(Column::Pages), "?");
        assert!(row.pages_problem.is_some());
        assert!(row.hover().contains("cannot be read"), "{}", row.hover());
        // No page folder at all is no pages.
        let Ok(()) = std::fs::remove_file(&pages) else {
            unreachable!()
        };
        let row = Row::read(&dir);
        assert_eq!(row.cell(Column::Pages), "0");
        assert_eq!(row.pages_problem, None);
    }

    /// A selected project the filter hides is not the one the buttons act on.
    #[test]
    fn a_selection_the_filter_hides_is_not_chosen() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, _) = manager(tmp.path());
        m.selected = Some(tmp.path().join("alpha"));
        assert!(m.chosen().is_some_and(|r| r.title == "Alpha line"));
        m.filter = "bolt".into();
        assert_eq!(m.chosen(), None, "Alpha is filtered out");
        m.sort_by(Column::Title);
        m.filter.clear();
        assert!(m.chosen().is_some_and(|r| r.title == "Alpha line"), "sorting keeps it");
    }

    /// A typed folder is read as a typed project folder: `~` is the home folder, a relative
    /// one is in the default projects folder.
    #[test]
    fn a_typed_folder_is_resolved_before_it_is_added() {
        let mut m = ProjectManager::default();
        let mut out = Outcome::None;
        m.typed_folder = "Plants".into();
        m.add_typed("Plants", &mut out);
        assert_eq!(out, Outcome::AddFolder(crate::prefs::projects_dir().join("Plants")));
        assert!(m.typed_folder.is_empty());
        if let Some(home) = crate::prefs::home_dir() {
            let mut out = Outcome::None;
            m.add_typed("~/Projects", &mut out);
            assert_eq!(out, Outcome::AddFolder(home.join("Projects")));
        }
    }

    fn manager(tmp: &Path) -> (ProjectManager, Vec<PathBuf>) {
        project(
            &tmp.join("alpha"),
            "Alpha line",
            &[("customer", "Acme"), ("project_number", "200")],
            2,
        );
        project(
            &tmp.join("beta"),
            "Beta press",
            &[("customer", "Bolt AS"), ("project_number", "100")],
            5,
        );
        let recent = vec![tmp.join("beta"), tmp.join("alpha"), tmp.join("gone")];
        let mut m = ProjectManager::default();
        m.refresh(&recent, &[]);
        (m, recent)
    }

    fn titles(m: &ProjectManager) -> Vec<String> {
        m.shown().iter().map(|r| r.title.clone()).collect()
    }

    #[test]
    fn the_filter_looks_through_every_column() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, _) = manager(tmp.path());
        assert_eq!(
            titles(&m),
            ["Beta press", "Alpha line", "gone"],
            "the recent list's order"
        );
        m.filter = "acme".into();
        assert_eq!(titles(&m), ["Alpha line"], "customer, any case");
        m.filter = "100 bolt".into();
        assert_eq!(titles(&m), ["Beta press"], "every word, in any column");
        m.filter = "not found".into();
        assert_eq!(titles(&m), ["gone"], "the reason a project cannot open");
        m.filter = "nothing like it".into();
        assert!(titles(&m).is_empty());
    }

    #[test]
    fn a_heading_sorts_up_then_down_then_not() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, _) = manager(tmp.path());
        m.sort_by(Column::Number);
        assert_eq!(
            titles(&m),
            ["gone", "Beta press", "Alpha line"],
            "empty first, then 100, 200"
        );
        m.sort_by(Column::Number);
        assert_eq!(titles(&m), ["Alpha line", "Beta press", "gone"]);
        m.sort_by(Column::Number);
        assert_eq!(m.sort, None);
        m.sort_by(Column::Pages);
        m.sort_by(Column::Pages);
        assert_eq!(titles(&m), ["Beta press", "Alpha line", "gone"], "5 pages, 2, none");
    }

    #[test]
    fn the_all_tab_lists_the_projects_folders_and_reads_again_when_they_change() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, recent) = manager(tmp.path());
        m.tab = Tab::All;
        m.refresh(&recent, &[]);
        assert!(titles(&m).is_empty(), "no projects folders");
        m.refresh(&recent, &[tmp.path().to_path_buf()]);
        assert_eq!(titles(&m), ["Alpha line", "Beta press"], "by path");
        project(&tmp.path().join("gamma"), "Gamma", &[], 1);
        m.refresh(&recent, &[tmp.path().to_path_buf()]);
        assert_eq!(titles(&m).len(), 2, "not read again on every frame");
        m.reload();
        m.refresh(&recent, &[tmp.path().to_path_buf()]);
        assert_eq!(titles(&m), ["Alpha line", "Beta press", "Gamma"], "Refresh reads again");
    }

    /// The dates are looked up on a thread of their own and taken in as they come.
    #[test]
    fn dates_are_read_off_the_window_thread() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, _) = manager(tmp.path());
        assert!(m.take_dates(), "two rows wait (the gone one is done already)");
        m.start_dating(None);
        let started = std::time::Instant::now();
        while m.take_dates() {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(30),
                "the dates come in"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            m.shown()
                .iter()
                .filter(|r| r.problem.is_none())
                .all(|r| r.modified.is_some())
        );
    }

    /// Rows read again do not take dates found for the rows before.
    #[test]
    fn dates_for_rows_read_before_are_dropped() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, recent) = manager(tmp.path());
        m.start_dating(None);
        m.reload();
        m.refresh(&recent, &[]);
        assert!(m.dating.is_none(), "the old thread's results are not listened to");
        assert!(m.rows.iter().filter(|r| r.problem.is_none()).all(|r| !r.dated));
    }

    #[test]
    fn duplicate_makes_a_listed_copy_with_the_new_name_and_keeps_the_original() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, mut recent) = manager(tmp.path());
        let alpha = tmp.path().join("alpha");
        let Some(row) = m.rows.iter().find(|r| r.dir == alpha).cloned() else {
            unreachable!("alpha is listed")
        };
        m.ask_duplicate(&row);
        assert_eq!(m.asking, Some(Asking::Duplicate(alpha.clone(), "alpha copy".into())));

        let copy = duplicate(&alpha, " Alpha two ");
        let Ok((copy, links)) = copy else {
            unreachable!("{copy:?}")
        };
        assert!(links.is_empty(), "{links:?}");
        assert_eq!(copy.file_name().and_then(|n| n.to_str()), Some("Alpha two"));
        // The app puts the copy on the recent list; the window reads the rows again.
        recent.insert(0, copy.clone());
        m.duplicated(copy.clone(), &links);
        assert_eq!(
            m.note.as_deref(),
            Some(format!("Copied to {}.", copy.display()).as_str())
        );
        m.refresh(&recent, &[]);
        assert_eq!(
            m.chosen().map(|r| r.title),
            Some("Alpha two".into()),
            "the copy is selected"
        );
        assert_eq!(titles(&m)[..3], ["Alpha two", "Beta press", "Alpha line"]);
        let Some(r) = m.chosen() else { unreachable!() };
        assert_eq!((r.pages, r.customer.as_str(), r.number.as_str()), (2, "Acme", "200"));
        // It opens with the new name, and the original keeps its own.
        let Ok(opened) = crate::state::Open::load(&copy) else {
            unreachable!("the copy opens")
        };
        assert_eq!(opened.project.meta.name, "Alpha two");
        assert_eq!(Row::read(&alpha).title, "Alpha line");
    }

    /// A copy made from the All tab, with a filter it does not match, is shown on the Recent
    /// tab (where the app remembered it) with the filter cleared, and stays selected (#2072
    /// review).
    #[test]
    fn a_copy_made_from_the_all_tab_is_shown_and_selected_on_recent() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, mut recent) = manager(tmp.path());
        let alpha = tmp.path().join("alpha");
        m.tab = Tab::All;
        m.filter = "alpha line".into();
        let Ok((copy, links)) = duplicate(&alpha, "Gamma") else {
            unreachable!("the copy is made")
        };
        recent.insert(0, copy.clone());
        m.duplicated(copy.clone(), &links);
        // The All tab searches only alpha itself, which does not hold its sibling copy.
        m.refresh(&recent, std::slice::from_ref(&alpha));
        assert_eq!(m.tab, Tab::Recent);
        assert!(m.filter.is_empty(), "{:?}", m.filter);
        assert_eq!(m.chosen().map(|r| r.dir), Some(copy));
    }

    /// The links a copy leaves out are named in the note after Duplicate (#2072 review).
    #[test]
    fn the_note_after_duplicate_names_the_links_left_out() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, _recent) = manager(tmp.path());
        let copy = tmp.path().join("copy");
        let links: Vec<PathBuf> = (0..7).map(|k| PathBuf::from(format!("pictures/p{k}.png"))).collect();
        m.duplicated(copy.clone(), &links);
        let Some(note) = m.note.clone() else { unreachable!() };
        assert!(note.starts_with(&format!("Copied to {}.", copy.display())), "{note}");
        assert!(
            note.contains("7 link(s) in the project folder were not copied"),
            "{note}"
        );
        assert!(
            note.contains("p0.png") && note.contains("p4.png") && !note.contains("p5.png"),
            "{note}"
        );
        assert!(note.ends_with(" and 2 more."), "{note}");
    }

    #[test]
    fn duplicate_refuses_a_taken_or_unusable_name_and_makes_nothing() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (_m, _recent) = manager(tmp.path());
        let alpha = tmp.path().join("alpha");
        for bad in ["", "  ", "beta", "a/b", "..", "."] {
            assert!(duplicate(&alpha, bad).is_err(), "{bad:?} is refused");
        }
        let Ok(entries) = std::fs::read_dir(tmp.path()) else {
            unreachable!()
        };
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["alpha", "beta"], "nothing new was made");
    }

    /// A save that fails partway never leaves a copy under the old name: either the copy is
    /// made with the new name, or nothing is left.
    #[test]
    fn a_failed_duplicate_leaves_no_copy_with_the_old_name() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (_m, _recent) = manager(tmp.path());
        let alpha = tmp.path().join("alpha");
        for (n, passes) in [0, 1, 2].into_iter().enumerate() {
            let name = format!("Alpha {n}");
            let target = tmp.path().join(&name);
            crate::state::SAVES_BEFORE_FAILURE.with(|c| c.set(Some(passes)));
            let made = duplicate(&alpha, &name);
            crate::state::SAVES_BEFORE_FAILURE.with(|c| c.set(None));
            match made {
                Ok((copy, _)) => assert_eq!(Row::read(&copy).title, name, "{passes} saves let through"),
                Err(e) => assert!(
                    !target.exists(),
                    "{passes} saves let through: {e}, yet {} is left with {:?}",
                    target.display(),
                    Row::read(&target).title
                ),
            }
        }
        assert_eq!(Row::read(&alpha).title, "Alpha line", "the original keeps its name");
    }

    #[test]
    fn delete_hands_the_folder_to_the_bin_and_the_list_drops_it() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (mut m, _recent) = manager(tmp.path());
        let beta = tmp.path().join("beta");
        let bin = tmp.path().join("bin");
        let Ok(()) = std::fs::create_dir(&bin) else {
            unreachable!()
        };
        m.selected = Some(beta.clone());
        // A stand-in for the system recycle bin: the folder is moved, not removed.
        let to_bin = |p: &Path| std::fs::rename(p, bin.join("beta")).map_err(|e| e.to_string());
        assert_eq!(delete(&beta, Some(&tmp.path().join("alpha")), to_bin), Ok(()));
        assert!(!beta.exists(), "gone from its place");
        assert!(bin.join("beta").join(PROJECT_FILE).is_file(), "kept in the bin");
        m.deleted(&beta);
        m.tab = Tab::All;
        m.refresh(&[], &[tmp.path().to_path_buf()]);
        assert_eq!(titles(&m), ["Alpha line"], "the list drops it");
        assert_eq!(m.selected, None);
    }

    #[test]
    fn delete_refuses_the_open_project_and_a_folder_that_is_no_project() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let (_m, _recent) = manager(tmp.path());
        let alpha = tmp.path().join("alpha");
        let never = |_: &Path| -> Result<(), String> { unreachable!("nothing goes to the bin") };
        let Err(why) = delete(&alpha, Some(&alpha), never) else {
            unreachable!()
        };
        assert!(why.contains("is the project that is open"), "{why}");
        let plain = tmp.path().join("plain");
        let Ok(()) = std::fs::create_dir(&plain) else {
            unreachable!()
        };
        let Err(why) = delete(&plain, None, never) else {
            unreachable!()
        };
        assert!(why.contains("holds no"), "{why}");
        // A bin that fails says so, and the folder stays.
        let Err(why) = delete(&alpha, None, |_| Err("no bin here".into())) else {
            unreachable!()
        };
        assert!(why.contains("no bin here"), "{why}");
        assert!(alpha.join(PROJECT_FILE).is_file());
    }

    /// A project folder that holds the open project (a projects folder that is a project
    /// itself, with projects inside it) is refused too: binning it would take the open one.
    #[test]
    fn delete_refuses_a_folder_that_holds_the_open_project() {
        let Ok(tmp) = tempfile::tempdir() else { unreachable!() };
        let work = tmp.path().join("work");
        project(&work, "Work", &[], 1);
        project(&work.join("plant-a"), "Plant A", &[], 1);
        let binned = std::cell::Cell::new(false);
        let bin = |_: &Path| -> Result<(), String> {
            binned.set(true);
            Ok(())
        };
        let open = work.join("plant-a");
        let Err(why) = delete(&work, Some(&open), bin) else {
            unreachable!("the open project's folder would go to the bin")
        };
        assert!(why.contains("holds the project that is open"), "{why}");
        assert!(!binned.get(), "nothing went to the bin");
        // Written another way round (`..`), it is the same folder.
        let roundabout = work.join("plant-a").join("..");
        assert!(delete(&roundabout, Some(&open), |_| Ok(())).is_err());
        // With another project open, the folder goes as before.
        let other = tmp.path().join("other");
        project(&other, "Other", &[], 1);
        assert_eq!(delete(&work, Some(&other), |_| Ok(())), Ok(()));
    }
}
