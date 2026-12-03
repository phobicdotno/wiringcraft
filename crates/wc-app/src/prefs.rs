//! User preferences, stored as TOML in the user's config folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How commands are presented: classic menus with icon toolbars (default), or a ribbon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chrome {
    #[default]
    Classic,
    Ribbon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub chrome: Chrome,
    /// The ribbon tab that was open last, so the ribbon opens on it again.
    pub ribbon_tab: usize,
    /// Light or dark interface.
    pub theme: crate::theme::Mode,
    pub show_grid: bool,
    /// Draw wires between pins that line up when a symbol is placed or moved.
    pub auto_wire: bool,
    /// Snap step in mm.
    pub snap: f64,
    /// Clicks and drags snap to the snap step (View > Snap); off, they land where the pointer is.
    pub snap_on: bool,
    /// The grid's dot spacing in mm (View > Parameters).
    pub grid: f64,
    /// Lines and other graphics drawn on the canvas go horizontal or vertical (View > Orthomode).
    pub ortho: bool,
    /// A drawing tool's clicks catch pins and the kinds of graphic points below (View > Object
    /// snap).
    pub osnap: bool,
    /// Object snap catches graphic endpoints (View > Parameters).
    pub osnap_endpoints: bool,
    /// Object snap catches the midpoints of graphic sides (View > Parameters).
    pub osnap_midpoints: bool,
    /// Object snap catches circle and arc centres (View > Parameters).
    pub osnap_centres: bool,
    /// Lines are drawn at their weights on the canvas (View > Line weights); off, all thin.
    pub line_weights: bool,
    pub recent: Vec<PathBuf>,
    /// The folders the project manager's All tab lists the projects of (each folder that is a
    /// project, and each project right inside one). Empty: the default projects folder.
    pub project_folders: Vec<PathBuf>,
    /// The assistant panel is shown.
    pub show_assistant: bool,
    /// The Layers window (View > Layers) is open.
    pub show_layers: bool,
    /// The assistant's model, effort and (when not in the environment) API key.
    pub assistant: wc_agent::Settings,
    /// Editor layers this user hid or locked on the canvas.
    pub layers: crate::layers::Layers,
    /// Run the project check again after each edit and mark what it finds on the canvas.
    pub live_check: bool,
    /// The main window's size and whether it was maximized when the app was last closed.
    pub window: Window,
    /// Which side panels show, on which side and how wide (View > Dockable panels). A file
    /// without it opens with the built-in layout.
    pub dock: crate::dock::Dock,
    /// The panel layout kept with View > Save panel layout, for Restore panel layout.
    #[serde(deserialize_with = "crate::dock::saved_layout")]
    pub saved_layout: Option<crate::dock::PanelLayout>,
    /// File > Page setup: the sheet prints go on (#2075).
    pub page_setup: crate::print::PageSetup,
    /// File > Print setup: the printer prints go to (#2075).
    pub print_setup: crate::print::PrintSetup,
}

/// The main window as it was left, so the app opens again the way it was closed.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    /// Inner size in points of the window when it was not maximized; None until it is known.
    pub size: Option<[f32; 2]>,
    pub maximized: bool,
}

impl Window {
    /// The size the window opens at when none is kept, and the smallest it may be.
    pub const DEFAULT: [f32; 2] = [1400.0, 860.0];
    pub const MIN: [f32; 2] = [900.0, 560.0];

    /// Note the window as it is now. A maximized window keeps the size it had before, so
    /// leaving the maximized state after a restart goes back to that size.
    pub fn remember(&mut self, size: Option<[f32; 2]>, maximized: Option<bool>) {
        if let Some(m) = maximized {
            self.maximized = m;
        }
        if self.maximized {
            return;
        }
        if let Some([w, h]) = size
            && w.is_finite()
            && h.is_finite()
            && w > 0.0
            && h > 0.0
        {
            self.size = Some([w, h]);
        }
    }

    /// The size to open the window at: the kept one, made at least the smallest size and at
    /// most a size no screen has (a hand-edited or broken value), or the default.
    pub fn open_size(&self) -> [f32; 2] {
        match self.size {
            Some([w, h]) if w.is_finite() && h.is_finite() => {
                [w.clamp(Self::MIN[0], 16384.0), h.clamp(Self::MIN[1], 16384.0)]
            }
            _ => Self::DEFAULT,
        }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            chrome: Chrome::Classic,
            ribbon_tab: crate::actions::HOME_TAB,
            theme: crate::theme::Mode::Light,
            show_grid: true,
            auto_wire: true,
            snap: 2.5,
            snap_on: true,
            grid: 5.0,
            ortho: false,
            osnap: true,
            osnap_endpoints: true,
            osnap_midpoints: true,
            osnap_centres: true,
            line_weights: true,
            recent: Vec::new(),
            project_folders: Vec::new(),
            show_assistant: false,
            show_layers: false,
            assistant: wc_agent::Settings::default(),
            layers: crate::layers::Layers::default(),
            live_check: true,
            window: Window::default(),
            dock: crate::dock::Dock::default(),
            saved_layout: None,
            page_setup: crate::print::PageSetup::default(),
            print_setup: crate::print::PrintSetup::default(),
        }
    }
}

impl Prefs {
    /// The panel layout as it is now.
    pub fn panel_layout(&self) -> crate::dock::PanelLayout {
        crate::dock::PanelLayout {
            dock: self.dock,
            layers: self.show_layers,
            assistant: self.show_assistant,
        }
    }
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    config_dir_from(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("APPDATA").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// The settings folder from the values of `XDG_CONFIG_HOME`, `APPDATA` and `HOME`, taken in that
/// order. An empty or relative value is skipped, as the XDG spec asks, so the settings never land
/// in whatever folder the app was started from.
fn config_dir_from(
    xdg: Option<&std::ffi::OsStr>,
    appdata: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let absolute = |v: Option<&std::ffi::OsStr>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg)
        .or_else(|| absolute(appdata))
        .or_else(|| absolute(home).map(|h| h.join(".config")))?;
    Some(base.join("wiringcraft"))
}

/// Where Save as template keeps the templates: `templates` in the settings folder. Tests use
/// the folder a test sets with `TEMPLATES_DIR`, and none when it sets none, so they never
/// read or write the templates of the person running them.
pub fn templates_dir() -> Option<PathBuf> {
    #[cfg(test)]
    return TEMPLATES_DIR.with(|d| d.borrow().clone());
    #[cfg(not(test))]
    config_dir().map(|d| d.join("templates"))
}

#[cfg(test)]
thread_local! {
    /// Tests: the templates folder.
    pub static TEMPLATES_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The saved templates by name (their folder's name), with their folders, in name order: the
/// folders in [`templates_dir`] that hold a project. No templates folder yet is no templates;
/// a folder that cannot be read says why.
pub fn templates() -> Result<Vec<(String, PathBuf)>, String> {
    let Some(dir) = templates_dir() else {
        return Ok(Vec::new());
    };
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("The templates in {} cannot be read: {e}", dir.display())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let e = entry.map_err(|e| format!("The templates in {} cannot be read: {e}", dir.display()))?;
        if !e.path().join(wc_core::store::PROJECT_FILE).is_file() {
            continue;
        }
        if let Ok(name) = e.file_name().into_string() {
            found.push((name, e.path()));
        }
    }
    found.sort_by(|a: &(String, PathBuf), b| a.0.to_lowercase().cmp(&b.0.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
    Ok(found)
}

/// The folder a template named `name` goes in, in `templates`: the name must be usable as a
/// folder name on any system, and no template may have it yet (in any letter case).
pub fn template_dir_for(templates: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Type a name for the template.".into());
    }
    if name
        .chars()
        .any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
        || name.ends_with('.')
        || name.starts_with('.')
    {
        return Err(format!(
            "\"{name}\" cannot be a folder name: leave out / \\ : * ? \" < > | and a dot at the start or end."
        ));
    }
    let cannot_read = |e: std::io::Error| format!("The templates in {} cannot be read: {e}", templates.display());
    let mut taken = false;
    match std::fs::read_dir(templates) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(cannot_read(e)),
        Ok(entries) => {
            for entry in entries {
                let e = entry.map_err(cannot_read)?;
                taken |= e.file_name().to_string_lossy().to_lowercase() == name.to_lowercase();
            }
        }
    }
    if taken {
        return Err(format!(
            "A template named \"{name}\" is there already; pick another name."
        ));
    }
    Ok(templates.join(name))
}

/// The user's home folder, as the system knows it.
pub(crate) fn home_dir() -> Option<PathBuf> {
    dirs::home_dir().filter(|h| h.is_absolute())
}

/// Where new projects go by default: `WiringCraft` in the user's real Documents folder (where
/// OneDrive moved it, or its localized name on Linux), else in `Documents` or the home folder,
/// or the current folder when there is no home.
pub fn projects_dir() -> PathBuf {
    let documents = dirs::document_dir().filter(|d| d.is_absolute() && d.is_dir());
    projects_dir_in(documents.as_deref(), home_dir().as_deref())
}

fn projects_dir_in(documents: Option<&Path>, home: Option<&Path>) -> PathBuf {
    match (documents, home) {
        (Some(d), _) => d.join("WiringCraft"),
        (None, Some(h)) if h.join("Documents").is_dir() => h.join("Documents").join("WiringCraft"),
        (None, Some(h)) => h.join("WiringCraft"),
        (None, None) => absolute(Path::new("WiringCraft")).unwrap_or_else(|e| {
            eprintln!("wiringcraft-app: no home folder, and {e}; new projects go in ./WiringCraft");
            PathBuf::from("WiringCraft")
        }),
    }
}

/// `p` as an absolute path (against the current folder), without touching the disk. Fails for
/// an empty path or when the current folder cannot be read.
pub fn absolute(p: &Path) -> Result<PathBuf, String> {
    std::path::absolute(p).map_err(|e| format!("{} cannot be made a full path: {e}", p.display()))
}

/// A project name as one folder name: separators and characters Windows does not allow become
/// `-`, and leading or trailing dots and spaces go. `None` when nothing usable is left (empty,
/// `.` or `..`), so a name can never point outside the chosen location.
pub fn folder_name(name: &str) -> Option<String> {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

/// The folder a new project goes in: `location` (resolved like any typed folder) with the
/// project name as the last folder, or `new-project` when there is no name yet.
pub fn new_project_dir(location: &Path, name: &str) -> Result<PathBuf, String> {
    let leaf = if name.trim().is_empty() {
        "new-project".to_owned()
    } else {
        folder_name(name).ok_or_else(|| format!("\"{}\" cannot be a folder name.", name.trim()))?
    };
    Ok(location.join(leaf))
}

/// A folder field in a dialog: what is typed, and the folder last picked with Browse (or from
/// the recent list). A picked folder is used exactly as picked, spaces and all; typed text
/// follows [`project_path`]. Editing the text after picking makes it typed again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderField {
    pub text: String,
    picked: Option<PathBuf>,
}

impl FolderField {
    pub fn typed(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            picked: None,
        }
    }

    /// Take a folder from the picker. A name that is not valid text (possible on Linux) cannot
    /// be shown in the field without changing it, so it is refused with the reason.
    pub fn pick(&mut self, dir: PathBuf) -> Result<(), String> {
        let text = dir
            .to_str()
            .ok_or_else(|| {
                format!(
                    "The folder name {} is not valid text; rename it or type another.",
                    dir.display()
                )
            })?
            .to_owned();
        self.text = text;
        self.picked = Some(dir);
        Ok(())
    }

    /// The folder this field means now, or why typed text cannot be used.
    pub fn path(&self) -> Result<PathBuf, String> {
        match &self.picked {
            Some(p) if p.to_str() == Some(self.text.as_str()) => Ok(p.clone()),
            _ => project_path(&self.text),
        }
    }

    /// Nothing is in the field. A folder picked earlier does not count once its text is gone.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// A folder typed into a dialog: a relative one (just `test`) is taken inside
/// [`projects_dir`], never the folder the app happened to start in (on Windows that can be
/// `C:\Windows\System32` or the install folder). `~` at the start is the home folder. On
/// Windows a path that still depends on the current folder (`C:foo`, `\foo`) is refused with
/// the reason, since the dialogs cannot know which folder that would be.
pub fn project_path(typed: &str) -> Result<PathBuf, String> {
    resolve_typed(typed, home_dir().as_deref(), cfg!(windows), &projects_dir())
}

fn resolve_typed(typed: &str, home: Option<&Path>, windows: bool, projects: &Path) -> Result<PathBuf, String> {
    let t = typed.trim();
    let sep = |c: char| c == '/' || (windows && c == '\\');
    if let Some(rest) = t.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with(sep))
    {
        let home = home.ok_or("~ means the home folder, and this system has none; type a full path.")?;
        let rest = rest.trim_start_matches(sep);
        // `~\C:foo` would join as `C:foo` and leave the home folder behind.
        let b = rest.as_bytes();
        if windows && b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return Err(format!(
                "{t} names a drive after ~; type either ~\\folder or a full path."
            ));
        }
        return Ok(if rest.is_empty() {
            home.to_path_buf()
        } else {
            home.join(rest)
        });
    }
    if windows {
        let b = t.as_bytes();
        if b.len() >= 2
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && !b.get(2).is_some_and(|&c| c == b'\\' || c == b'/')
        {
            let drive = char::from(b[0]).to_ascii_uppercase();
            return Err(format!(
                "{t} is relative to the current folder on drive {drive}:, which can be anything. Type a full path, such as {drive}:\\{}.",
                &t[2..]
            ));
        }
        let unc = t.starts_with("\\\\") || t.starts_with("//");
        if t.starts_with(['\\', '/']) && !unc {
            return Err(format!(
                "{t} has no drive, so it means the current drive, which can be anything. Type the drive too, such as C:{t}."
            ));
        }
    }
    let p = PathBuf::from(t);
    Ok(if p.is_absolute() { p } else { projects.join(p) })
}

#[cfg(not(test))]
fn path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("prefs.toml"))
}

/// Tests never read or write the settings of the person running them: opening a project
/// remembers it and saves the preferences.
#[cfg(test)]
fn path() -> Option<PathBuf> {
    None
}

/// WiringCraft's own folder for Claude Code to start in. Never the project folder: a project
/// from someone else could carry settings (`.npmrc`, `.claude/`) that run code when the
/// connector or Claude Code starts there. The assistant reaches the project only through
/// WiringCraft's tools, so it needs no folder of its own.
pub fn assistant_dir() -> Result<PathBuf, String> {
    let dir = config_dir()
        .map(|d| d.join("assistant"))
        .ok_or_else(|| "No folder for WiringCraft's settings (HOME is not set).".to_owned())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    let dir = dir.canonicalize().or_else(|_| std::path::absolute(&dir)).unwrap_or(dir);
    Ok(dir)
}

/// The largest snap step (mm) taken from prefs.toml or the Parameters dialog.
pub const MAX_SNAP: f64 = 100.0;

/// The smallest snap step (mm) the Parameters dialog's field drags or types down to. A smaller
/// step above 0 from prefs.toml is still valid ([`valid_snap`]) and is shown as it is.
pub const MIN_TYPED_SNAP: f64 = 0.001;

/// The smallest and largest grid spacing (mm) taken from prefs.toml or the Parameters dialog.
pub const GRID_LIMITS: (f64, f64) = (0.5, 100.0);

/// Whether a snap step (mm) can be used: above 0 and at most [`MAX_SNAP`].
pub fn valid_snap(step: f64) -> bool {
    step.is_finite() && step > 0.0 && step <= MAX_SNAP
}

/// Whether a grid spacing (mm) can be used: within [`GRID_LIMITS`].
pub fn valid_grid(step: f64) -> bool {
    step.is_finite() && step >= GRID_LIMITS.0 && step <= GRID_LIMITS.1
}

/// The preferences saved as `on_disk` with only the window replaced.
fn with_window(on_disk: Option<&str>, window: Window) -> Prefs {
    let mut p: Prefs = on_disk.and_then(|t| toml::from_str(t).ok()).unwrap_or_default();
    p.window = window;
    p
}

/// The preferences in `on_disk` with the floating window place and size of each panel in
/// `moved` taken from `dock`, and nothing else changed (#2135).
fn with_float_windows(
    on_disk: Option<&str>,
    dock: &crate::dock::Dock,
    moved: &std::collections::BTreeSet<crate::dock::Pane>,
) -> Prefs {
    let mut p: Prefs = on_disk.and_then(|t| toml::from_str(t).ok()).unwrap_or_default();
    for &pane in moved {
        let (from, to) = (dock.pane(pane), p.dock.pane_mut(pane));
        to.float_at = from.float_at;
        to.float_size = from.float_size;
    }
    p
}

impl Prefs {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// Preferences from the text of prefs.toml, with values the app cannot use put back to
    /// their defaults. Text that is not valid gives the defaults.
    pub(crate) fn parse(text: &str) -> Self {
        let mut p: Self = toml::from_str(text).unwrap_or_default();
        // A snap step of 0, below 0, NaN or huge would stop the arrow keys, turn them around,
        // place things at NaN or pull everything to the page origin.
        if !(p.snap.is_finite() && p.snap > 0.0 && p.snap <= MAX_SNAP) {
            p.snap = Self::default().snap;
        }
        if !valid_grid(p.grid) {
            p.grid = Self::default().grid;
        }
        p
    }

    /// What object snap catches on the canvas.
    pub fn object_snap(&self) -> crate::canvas::ObjectSnap {
        crate::canvas::ObjectSnap {
            on: self.osnap,
            endpoints: self.osnap_endpoints,
            midpoints: self.osnap_midpoints,
            centres: self.osnap_centres,
        }
    }

    /// Keep the object snap kinds of `os` (not whether it is on).
    pub fn set_object_snap_kinds(&mut self, os: crate::canvas::ObjectSnap) {
        self.osnap_endpoints = os.endpoints;
        self.osnap_midpoints = os.midpoints;
        self.osnap_centres = os.centres;
    }

    /// The snap step the canvas uses: the step, or 0 (no snapping) while snap is off.
    pub fn snap_step(&self) -> f64 {
        if self.snap_on { self.snap } else { 0.0 }
    }

    pub fn save(&self) {
        // A test's preferences never replace the ones of whoever runs the tests.
        if cfg!(test) {
            return;
        }
        let Some(p) = path() else { return };
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = wc_core::store::write_if_changed(&p, &text);
        }
    }

    /// Save only the window's size and state over the preferences on disk, so closing one
    /// instance never undoes a setting another instance saved meanwhile.
    pub fn save_window(window: Window) {
        if cfg!(test) {
            return;
        }
        let Some(p) = path() else { return };
        let on_disk = std::fs::read_to_string(&p).ok();
        if let Ok(text) = toml::to_string_pretty(&with_window(on_disk.as_deref(), window)) {
            let _ = wc_core::store::write_if_changed(&p, &text);
        }
    }

    /// Save only the floating panel windows' places and sizes over the preferences on disk,
    /// as [`Prefs::save_window`] does for the main window.
    pub fn save_float_windows(dock: &crate::dock::Dock, moved: &std::collections::BTreeSet<crate::dock::Pane>) {
        if cfg!(test) {
            return;
        }
        let Some(p) = path() else { return };
        let on_disk = std::fs::read_to_string(&p).ok();
        if let Ok(text) = toml::to_string_pretty(&with_float_windows(on_disk.as_deref(), dock, moved)) {
            let _ = wc_core::store::write_if_changed(&p, &text);
        }
    }

    /// Put `dir` first in the recent projects. Kept absolute, so a recent entry means the same
    /// folder however the app was started; a folder that cannot be made absolute is not kept.
    pub fn remember(&mut self, dir: PathBuf) {
        let dir = match absolute(&dir) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("wiringcraft-app: not kept in the recent projects: {e}");
                return;
            }
        };
        self.recent.retain(|d| d != &dir);
        self.recent.insert(0, dir);
        self.recent.truncate(8);
    }

    /// Take `dir` out of the recent projects (the start screen's "Remove from recent projects").
    pub fn forget(&mut self, dir: &Path) {
        self.recent.retain(|d| d != dir);
    }

    /// Take `dir` and every recent project inside it out of the recent projects (the project
    /// manager's Delete, which bins the whole folder).
    pub fn forget_within(&mut self, dir: &Path) {
        self.recent.retain(|d| !d.starts_with(dir));
    }

    /// The folders the project manager's All tab looks in: the ones named, or the default
    /// projects folder while none is.
    pub fn projects_folders(&self) -> Vec<PathBuf> {
        if self.project_folders.is_empty() {
            vec![projects_dir()]
        } else {
            self.project_folders.clone()
        }
    }

    /// Add `dir` to the projects folders (made absolute; nothing when it is there already).
    /// The default folder shown while none was named is kept as one too. A folder that cannot
    /// be made absolute is refused with the reason, and nothing changes: kept relative, it
    /// would name another folder when the app starts somewhere else.
    pub fn add_projects_folder(&mut self, dir: &Path) -> Result<(), String> {
        let dir = absolute(dir).map_err(|e| format!("{} cannot be added as a projects folder: {e}", dir.display()))?;
        if self.project_folders.is_empty() {
            self.project_folders = self.projects_folders();
        }
        if !self.project_folders.contains(&dir) {
            self.project_folders.push(dir);
        }
        Ok(())
    }

    /// Take `dir` off the projects folders. The last one stays: with none named, the default
    /// projects folder would be looked in again, so taking it off would change nothing.
    pub fn remove_projects_folder(&mut self, dir: &Path) {
        let mut folders = self.projects_folders();
        folders.retain(|d| d != dir);
        if !folders.is_empty() {
            self.project_folders = folders;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_window_opens_at_the_size_it_was_closed_at() {
        let mut w = Window::default();
        assert_eq!(w.open_size(), Window::DEFAULT);
        w.remember(Some([1200.0, 700.0]), Some(false));
        assert_eq!(w.open_size(), [1200.0, 700.0]);
        // Maximized: the size before is kept for when the window is made smaller again.
        w.remember(Some([2560.0, 1400.0]), Some(true));
        assert!(w.maximized);
        assert_eq!(w.open_size(), [1200.0, 700.0]);
        w.remember(Some([1000.0, 600.0]), Some(false));
        assert!(!w.maximized);
        assert_eq!(w.open_size(), [1000.0, 600.0]);
        // A minimized window reports no usable size; the last one stays.
        w.remember(Some([0.0, 0.0]), None);
        assert_eq!(w.open_size(), [1000.0, 600.0]);
    }

    #[test]
    fn closing_saves_the_window_over_what_another_instance_saved() {
        let window = Window {
            size: Some([1000.0, 700.0]),
            maximized: false,
        };
        let on_disk = "live_check = false\n[window]\nsize = [1400.0, 860.0]\nmaximized = true\n";
        let p = with_window(Some(on_disk), window);
        assert!(!p.live_check, "a setting saved by another instance is kept");
        assert_eq!(p.window, window);
        assert_eq!(with_window(None, window).window, window);
    }

    /// Closing within a second of moving a floating panel's window saves its place and size,
    /// over what another instance saved, and nothing else (#2153 review).
    #[test]
    fn closing_saves_the_floating_windows_over_what_another_instance_saved() {
        use crate::dock::{Dock, Pane, Side};
        let mut dock = Dock::default();
        dock.float(Pane::Symbols);
        dock.symbols.keep_float_window(Some([40.0, 50.0]), Some([300.0, 400.0]));
        dock.float(Pane::Pages);
        // Another instance docked Symbols on the left, turned the live check off and moved its
        // own floating Pages window, which this instance did not move.
        let on_disk = "live_check = false\n[dock.symbols]\nside = \"left\"\n[dock.pages]\nfloat_at = [9, 9]\n";
        let p = with_float_windows(Some(on_disk), &dock, &[Pane::Symbols].into());
        assert_eq!(
            p.dock.pages.float_at,
            Some([9.0, 9.0]),
            "a window not moved here is kept"
        );
        assert!(!p.live_check);
        assert_eq!(p.dock.symbols.side, Side::Left);
        assert!(!p.dock.symbols.floating, "only the place and size are taken");
        assert_eq!(p.dock.symbols.float_at, Some([40.0, 50.0]));
        assert_eq!(p.dock.symbols.float_size, [300.0, 400.0]);
    }

    #[test]
    fn a_kept_window_size_the_app_cannot_use_is_corrected() {
        let small = Window {
            size: Some([10.0, 10.0]),
            maximized: false,
        };
        assert_eq!(small.open_size(), Window::MIN);
        let broken = Window {
            size: Some([f32::NAN, 700.0]),
            maximized: false,
        };
        assert_eq!(broken.open_size(), Window::DEFAULT);
        let p: Prefs = toml::from_str("[window]\nsize = [1111.0, 777.0]\nmaximized = true\n").unwrap();
        assert_eq!(
            p.window,
            Window {
                size: Some([1111.0, 777.0]),
                maximized: true
            }
        );
        assert_eq!(toml::from_str::<Prefs>("").unwrap().window, Window::default());
    }

    #[test]
    fn the_open_ribbon_tab_is_kept_and_older_files_open_on_home() {
        let p = Prefs {
            ribbon_tab: 2,
            ..Prefs::default()
        };
        let back: Prefs = toml::from_str(&toml::to_string_pretty(&p).unwrap()).unwrap();
        assert_eq!(back.ribbon_tab, 2);
        let old: Prefs = toml::from_str("chrome = \"ribbon\"\n").unwrap();
        // Home, the drawing tools, not the File tab before it (#2031).
        assert_eq!(old.ribbon_tab, crate::actions::HOME_TAB);
        assert_eq!(crate::actions::RIBBON[old.ribbon_tab].0, "Home");
    }

    #[test]
    fn an_empty_or_relative_config_variable_is_skipped() {
        use std::ffi::OsStr;
        let abs = std::env::temp_dir();
        let a = abs.join("xdg");
        let b = abs.join("appdata");
        let h = abs.join("home");
        // A good XDG_CONFIG_HOME wins.
        assert_eq!(
            config_dir_from(Some(a.as_os_str()), Some(b.as_os_str()), Some(h.as_os_str())),
            Some(a.join("wiringcraft"))
        );
        // Empty or relative XDG_CONFIG_HOME falls through to APPDATA, then to HOME/.config.
        for bad in ["", "rel", "./cfg"] {
            assert_eq!(
                config_dir_from(Some(OsStr::new(bad)), Some(b.as_os_str()), Some(h.as_os_str())),
                Some(b.join("wiringcraft")),
                "{bad:?}"
            );
            assert_eq!(
                config_dir_from(Some(OsStr::new(bad)), Some(OsStr::new(bad)), Some(h.as_os_str())),
                Some(h.join(".config").join("wiringcraft")),
                "{bad:?}"
            );
            assert_eq!(
                config_dir_from(Some(OsStr::new(bad)), None, Some(OsStr::new(bad))),
                None,
                "{bad:?}"
            );
        }
        assert_eq!(config_dir_from(None, None, None), None);
    }

    /// The last projects folder cannot be taken off: with none named the default one would be
    /// looked in again, so the ✕ would do nothing (#2060 review).
    #[test]
    fn the_last_projects_folder_stays() {
        let mut p = Prefs::default();
        let default = projects_dir();
        p.remove_projects_folder(&default);
        assert_eq!(p.projects_folders(), vec![default.clone()], "the default stays");
        let other = std::env::temp_dir().join("wc-more-projects");
        p.add_projects_folder(&other).unwrap();
        assert_eq!(p.projects_folders(), vec![default.clone(), other.clone()]);
        p.remove_projects_folder(&default);
        assert_eq!(p.projects_folders(), vec![other.clone()], "one of two goes");
        p.remove_projects_folder(&other);
        assert_eq!(p.projects_folders(), vec![other], "the last one stays");
    }

    #[test]
    fn the_default_projects_folder_is_absolute() {
        assert!(projects_dir().is_absolute());
        // Shown as the default location, then typed back: the same folder, not nested twice.
        let shown = projects_dir().display().to_string();
        assert_eq!(project_path(&shown), Ok(projects_dir()));
    }

    #[test]
    fn a_project_name_is_one_safe_folder_name() {
        assert_eq!(folder_name(" Motor control ").as_deref(), Some("Motor control"));
        assert_eq!(folder_name("../Motor").as_deref(), Some("-Motor"));
        assert_eq!(folder_name("/tmp/Motor").as_deref(), Some("-tmp-Motor"));
        assert_eq!(folder_name("a:b*c").as_deref(), Some("a-b-c"));
        assert_eq!(folder_name(".."), None);
        assert_eq!(folder_name("  "), None);
    }

    #[test]
    fn the_new_project_folder_follows_the_name_whenever_it_is_typed() {
        let loc = std::env::temp_dir().join("wc-loc");
        let l = loc.display().to_string();
        let l = FolderField::typed(l).path().unwrap();
        assert_eq!(new_project_dir(&l, "").unwrap(), loc.join("new-project"));
        assert_eq!(new_project_dir(&l, "Motor").unwrap(), loc.join("Motor"));
        assert_eq!(new_project_dir(&l, "../Motor").unwrap(), loc.join("-Motor"));
        assert!(new_project_dir(&l, "..").is_err());
    }

    #[test]
    fn a_picked_folder_is_used_exactly_and_typing_makes_it_typed_again() {
        let picked = std::env::temp_dir().join("Motor ");
        let mut f = FolderField::typed("");
        f.pick(picked.clone()).unwrap();
        assert_eq!(f.path(), Ok(picked.clone()), "the trailing space stays");
        f.text.push('x');
        assert_eq!(f.path(), project_path(&f.text), "edited text follows the typed rule");
        // Browse, then clear the field: it is empty again, so Create is off.
        f.pick(picked).unwrap();
        assert!(!f.is_empty());
        f.text.clear();
        assert!(f.is_empty(), "a cleared field is empty even after a pick");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_name_that_is_not_text_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let odd = std::env::temp_dir().join(std::ffi::OsStr::from_bytes(b"bad\xff"));
        let mut f = FolderField::typed("keep");
        assert!(f.pick(odd).is_err());
        assert_eq!(f.text, "keep", "the field is left as it was");
    }

    #[test]
    fn a_snap_step_the_app_cannot_use_goes_back_to_the_default() {
        assert_eq!(Prefs::parse("snap = 5.0").snap, 5.0);
        for bad in ["snap = 0.0", "snap = -2.5", "snap = nan", "snap = inf", "snap = 1e9"] {
            let p = Prefs::parse(&format!("show_grid = false\n{bad}"));
            assert_eq!(p.snap, 2.5, "{bad}");
            assert!(!p.show_grid, "the other settings are kept: {bad}");
        }
        assert_eq!(Prefs::parse("snap = \"x\""), Prefs::default());
    }

    /// Snap on or off and the grid spacing are kept; a grid spacing the canvas cannot draw
    /// goes back to the default, and snap off means no snapping (#2030).
    #[test]
    fn snap_on_off_and_the_grid_spacing_are_kept() {
        let d = Prefs::default();
        assert!(d.snap_on);
        assert_eq!(d.grid, 5.0);
        assert_eq!(d.snap_step(), 2.5);
        let p = Prefs::parse("snap_on = false\ngrid = 10.0\nsnap = 1.0");
        assert!(!p.snap_on);
        assert_eq!(p.grid, 10.0);
        assert_eq!(p.snap_step(), 0.0, "snap off: no step");
        let back = Prefs::parse(&toml::to_string_pretty(&p).unwrap());
        assert_eq!(back, p);
        for bad in ["grid = 0.0", "grid = -1.0", "grid = nan", "grid = 1e9"] {
            assert_eq!(Prefs::parse(bad).grid, 5.0, "{bad}");
        }
        assert!(valid_snap(0.5) && !valid_snap(0.0) && !valid_snap(f64::NAN));
    }

    #[test]
    fn recent_projects_are_kept_absolute() {
        let mut p = Prefs::default();
        p.remember(PathBuf::from("projects/demo"));
        assert!(p.recent[0].is_absolute());
        // An empty path cannot be made absolute: it is left out, with no relative entry kept.
        p.remember(PathBuf::new());
        assert_eq!(p.recent.len(), 1);
        assert!(absolute(Path::new("")).is_err());
    }

    #[test]
    fn a_recent_project_can_be_forgotten() {
        let mut p = Prefs::default();
        p.remember(PathBuf::from("projects/a"));
        p.remember(PathBuf::from("projects/b"));
        let a = p.recent[1].clone();
        p.forget(&a);
        assert_eq!(p.recent.len(), 1);
        assert!(!p.recent.contains(&a));
        // Forgetting a folder that is not in the list changes nothing.
        p.forget(Path::new("/not/in/the/list"));
        assert_eq!(p.recent.len(), 1);
    }

    /// A deleted folder takes the recent projects inside it along, and only those.
    #[test]
    fn a_deleted_folder_forgets_the_recent_projects_inside_it() {
        let mut p = Prefs::default();
        for d in ["work", "work/plant-a", "work-b", "other/plant-c"] {
            p.remember(PathBuf::from("projects").join(d));
        }
        let Ok(base) = absolute(Path::new("projects")) else {
            unreachable!("a relative path can be made absolute")
        };
        p.forget_within(&base.join("work"));
        let left: Vec<PathBuf> = p
            .recent
            .iter()
            .filter_map(|d| d.strip_prefix(&base).ok().map(Path::to_path_buf))
            .collect();
        assert_eq!(left, [PathBuf::from("other/plant-c"), PathBuf::from("work-b")]);
    }

    #[test]
    fn a_typed_name_goes_into_the_projects_folder_and_a_full_path_stays() {
        assert_eq!(project_path(" test "), Ok(projects_dir().join("test")));
        let full = std::env::temp_dir().join("wc-elsewhere");
        assert_eq!(project_path(&full.display().to_string()), Ok(full));
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = std::env::temp_dir().join("wc-home");
        let projects = std::env::temp_dir().join("wc-projects");
        let r = |t: &str, windows: bool| resolve_typed(t, Some(&home), windows, &projects);
        assert_eq!(r("~", false), Ok(home.clone()));
        assert_eq!(r(" ~/work/plant ", false), Ok(home.join("work/plant")));
        assert_eq!(r("~\\work", true), Ok(home.join("work")));
        assert!(r("~\\C:foo", true).is_err());
        assert!(r("~/d:\\x", true).is_err());
        // Only `~` alone or before a separator: `~work` is an ordinary name.
        assert_eq!(r("~work", false), Ok(projects.join("~work")));
        assert!(resolve_typed("~/x", None, false, &projects).is_err());
    }

    #[test]
    fn windows_paths_that_depend_on_the_current_folder_are_refused() {
        let projects = std::env::temp_dir().join("wc-projects");
        let r = |t: &str| resolve_typed(t, None, true, &projects);
        let e = r("C:foo").unwrap_err();
        assert!(e.contains("drive C:") && e.contains("C:\\foo"), "{e}");
        assert!(r("d:").unwrap_err().contains("drive D:"));
        let e = r("\\foo").unwrap_err();
        assert!(e.contains("C:\\foo"), "{e}");
        assert!(r("/foo").is_err());
        // A full path, a share and a plain name are fine.
        assert!(r("C:\\foo").is_ok());
        assert!(r("\\\\server\\share").is_ok());
        assert_eq!(r("plant"), Ok(projects.join("plant")));
        // Elsewhere `C:foo` is an ordinary name and `/foo` a full path.
        assert_eq!(
            resolve_typed("C:foo", None, false, &projects),
            Ok(projects.join("C:foo"))
        );
    }

    #[test]
    fn the_projects_folder_follows_the_real_documents_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let moved = tmp.path().join("OneDrive").join("Dokumenter");
        let home = tmp.path().join("home");
        assert_eq!(projects_dir_in(Some(&moved), Some(&home)), moved.join("WiringCraft"));
        // No Documents known: `Documents` in the home folder when it is there, else the home.
        assert_eq!(projects_dir_in(None, Some(&home)), home.join("WiringCraft"));
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        assert_eq!(
            projects_dir_in(None, Some(&home)),
            home.join("Documents").join("WiringCraft")
        );
        assert!(projects_dir_in(None, None).is_absolute());
    }

    #[test]
    fn the_layers_window_stays_open_across_a_restart_and_older_files_keep_it_closed() {
        let p = Prefs {
            show_layers: true,
            ..Prefs::default()
        };
        let back: Prefs = toml::from_str(&toml::to_string_pretty(&p).unwrap()).unwrap();
        assert!(back.show_layers);
        let old: Prefs = toml::from_str("show_grid = false\n").unwrap();
        assert!(!old.show_layers);
    }

    #[test]
    fn the_panel_layout_is_kept_and_older_files_open_with_the_built_in_one() -> Result<(), String> {
        use crate::dock::{Dock, Pane, Side};
        let mut p = Prefs::default();
        p.dock.move_to(Pane::Symbols, Side::Left);
        p.dock.devices.shown = false;
        p.dock.set_column_width(Side::Left, 310.0);
        p.dock.assistant_side = Side::Left;
        p.saved_layout = Some(p.panel_layout());
        let text = toml::to_string_pretty(&p).map_err(|e| e.to_string())?;
        let back: Prefs = toml::from_str(&text).map_err(|e| e.to_string())?;
        assert_eq!(back.dock, p.dock);
        assert_eq!(back.saved_layout, p.saved_layout);
        assert_eq!(back.dock.symbols.side, Side::Left);
        assert!(!back.dock.devices.shown);
        assert_eq!(back.dock.pages.width, 310.0);
        // A file from before the dockable panels: today's layout, nothing saved.
        let old: Prefs = toml::from_str("show_grid = false\nshow_assistant = true\n").map_err(|e| e.to_string())?;
        assert_eq!(old.dock, Dock::default());
        assert_eq!(old.saved_layout, None);
        // A file with only part of the layout fills the rest in from the built-in one.
        let part: Prefs = toml::from_str("[dock.symbols]\nside = \"left\"\n").map_err(|e| e.to_string())?;
        assert_eq!(part.dock.symbols.side, Side::Left);
        assert!(part.dock.symbols.shown);
        assert_eq!(part.dock.pages, Dock::default().pages);
        Ok(())
    }

    /// A damaged `[dock]` or `[saved_layout]` (a file edited by hand) falls back to the built-in
    /// layout only: the recent projects and the assistant settings stay (#2034).
    #[test]
    fn a_damaged_panel_layout_keeps_every_other_preference() {
        use crate::dock::{Dock, Side};
        let text = "recent = [\"/projects/a\", \"/projects/b\"]\nshow_grid = false\n\n\
                    [assistant]\nmodel = \"some-model\"\n\n\
                    [dock]\nassistant_width = \"wide\"\n\n\
                    [dock.symbols]\nside = \"top\"\nwidth = \"wide\"\n\n\
                    [dock.pages]\nshown = false\nwidth = 300\n\n\
                    [dock.comments]\nshown = false\n\n\
                    [saved_layout]\nlayers = \"yes\"\n\n\
                    [saved_layout.dock]\nassistant_side = \"up\"\n";
        let p = Prefs::parse(text);
        assert_eq!(p.recent, [PathBuf::from("/projects/a"), PathBuf::from("/projects/b")]);
        assert!(!p.show_grid);
        assert_eq!(p.assistant.model, "some-model");
        // The usable values are kept, each damaged one is the built-in one.
        let d = Dock::default();
        assert_eq!(p.dock.symbols, d.symbols);
        assert!(!p.dock.pages.shown);
        assert_eq!(p.dock.pages.width, 300.0);
        assert_eq!(p.dock.assistant_width, d.assistant_width);
        // A panel written without its side keeps its own side, not the left.
        assert!(!p.dock.comments.shown);
        assert_eq!(p.dock.comments.side, Side::Right);
        assert_eq!(p.saved_layout, Some(crate::dock::PanelLayout::default()));
        // A saved layout that is not a table at all counts as none saved.
        assert_eq!(Prefs::parse("saved_layout = 3\nshow_grid = false\n").saved_layout, None);
    }
}
