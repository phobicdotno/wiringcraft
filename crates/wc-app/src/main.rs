//! WiringCraft desktop application.
//!
//! Usage: `wiringcraft-app [project-folder]`. Without a folder the last project is reopened.

mod actions;
mod agent;
mod agent_panel;
mod applog;
mod black_box_tool;
mod canvas;
mod chrome;
mod dock;
mod edit;
mod feedback;
mod find_window;
mod icons;
mod import_symbols;
mod imports;
mod layers;
mod library_manager;
mod live_check;
mod macro_form;
mod panel_view;
mod panels;
mod prefs;
mod print;
mod project_manager;
mod project_zip;
mod racks_form;
mod report_layout_form;
mod rules_form;
mod screenshot;
mod share;
mod state;
mod strip_editor;
mod symbol_editor;
mod template_form;
mod theme;
mod translations_form;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, Pos2, RichText, Stroke, Vec2};

use actions::Action;
use canvas::Editor;
use prefs::{Chrome, Prefs};
use state::{Open, Selection, Tool};
use wc_core::project::PageSize;

/// Title-block fields offered in the project properties, in this order.
use wc_core::project::TITLE_FIELDS;

enum Dialog {
    /// Wire values by potential: one row per potential (name, then the values in
    /// [`wc_core::WireSpec::parts`] order), and whether Apply replaces values wires have.
    PotentialSpecs {
        rows: Vec<[String; 6]>,
        overwrite: bool,
        /// The table as the dialog opened with it: when the project's table has changed since
        /// (someone else in a shared session), OK and Apply leave it alone and say so.
        loaded: Vec<wc_core::potential_spec::PotentialSpec>,
    },
    /// The folder field, and why the last Browse could not be used.
    OpenPath(prefs::FolderField, Option<String>),
    /// Save as without a save dialog: the folder for the copy, and why the last try failed.
    SaveAsPath(prefs::FolderField, Option<String>),
    /// Save as template: the template's name, and why the last try failed.
    SaveTemplate {
        name: String,
        error: Option<String>,
    },
    NewProject {
        /// The folder the project folder goes in.
        location: prefs::FolderField,
        name: String,
        /// A base project to start from: a project folder or a git repository URL. Empty for
        /// a blank project.
        base: String,
        /// Why the last Browse could not be used.
        error: Option<String>,
    },
    ProjectProps {
        name: String,
        fields: Vec<(String, String)>,
        /// The project's locations as (path, description), edited in place.
        locations: Vec<(String, String)>,
        /// The locations as the dialog opened with them: when they are unchanged, OK leaves the
        /// project's own (an assistant command may have changed them meanwhile).
        loaded_locations: Vec<(String, String)>,
        /// The project's revisions, edited in place; left alone on OK while unchanged, as
        /// the locations are.
        revisions: Vec<state::RevisionRow>,
        loaded_revisions: Vec<state::RevisionRow>,
        /// The reports Export PDF prints (`None`: every report), and as loaded; left alone on
        /// OK while unchanged.
        pdf_reports: Option<Vec<wc_report::Kind>>,
        loaded_pdf_reports: Option<Vec<wc_report::Kind>>,
        /// Names in the stored choice that are no report (a hand-edited `project.toml`): the
        /// dialog says so, and OK saves the choice it shows in their place.
        pdf_reports_unknown: Vec<String>,
        /// The cut list's reserve per wire in mm, as typed (empty: none), and as loaded; left
        /// alone on OK while unchanged.
        reserve: String,
        loaded_reserve: String,
        /// The ducts' depth in mm, as typed (empty: 60 mm), and as loaded.
        depth: String,
        loaded_depth: String,
        /// The share of each rail Arrange devices keeps free, in percent, as typed (empty:
        /// none), and as loaded.
        rail_reserve: String,
        loaded_rail_reserve: String,
        /// The project the form edits when it is not the open one (the project manager's
        /// Properties): OK saves it there, and nothing else.
        other: Option<Box<state::Open>>,
    },
    /// The project manager's Preview: another project's pages, loaded from its folder and shown
    /// read-only, one at a time, without opening it. Nothing in it is saved, and its editor
    /// marks every page as held, so the canvas only selects, pans and zooms.
    ProjectPreview {
        other: Box<state::Open>,
        ed: Box<Editor>,
    },
    /// The cover page form: changes show on the page as they are typed; `since` is the undo
    /// mark from when it opened, so OK keeps them as one undo step and Cancel takes them back.
    Cover {
        name: String,
        fields: Vec<(String, String)>,
        since: usize,
        before: state::PropsSnapshot,
        /// The project's history count the buffer last matched; when it moves without the
        /// form (an undo, the assistant), the buffer is reloaded from the project.
        seen: u64,
    },
    /// The page template form: changes show on every page as they are made; `since` is the undo
    /// mark from when it opened, so OK keeps them as one undo step and Cancel takes them back.
    Template {
        draft: wc_core::template::PageTemplate,
        since: usize,
        before: wc_core::template::PageTemplate,
        /// The project's history count the draft last matched (see `Cover`).
        seen: u64,
    },
    /// The PLC racks and their cards, shown in the project as they are typed (see `Template`).
    Racks {
        draft: Vec<wc_core::plc_rack::PlcRack>,
        since: usize,
        before: Vec<wc_core::plc_rack::PlcRack>,
        seen: u64,
        /// The overview's warnings and the project revision they were made for, so they are
        /// worked out again only after a change.
        warnings: Option<(u64, Vec<String>)>,
    },
    /// New folder, Move to folder and Rename folder for the page with this id. `rename` is the
    /// folder being renamed; otherwise the page goes into folder `name`, out of every folder
    /// when it is blank and `new` is false.
    PageFolder {
        id: String,
        rename: Option<String>,
        new: bool,
        name: String,
        error: Option<String>,
    },
    /// Page > Renumber pages: from the page with this id on (every page when `None`).
    RenumberPages {
        from: Option<String>,
        /// The page shown when the dialog opened, which "from the page shown" picks.
        shown: Option<(String, String)>,
        prefix: String,
        start: u64,
        step: u64,
        error: Option<String>,
    },
    PageProps {
        /// The page the dialog edits, by id: in a shared session someone else can remove an
        /// earlier page while it is open, which moves every later page's index.
        id: String,
        number: String,
        title: String,
        size: PageSize,
        kind: state::PageKind,
        /// The page type as the dialog opened: an unchanged choice keeps the type the page has
        /// by then, so a graphic mark set meanwhile is not undone.
        kind_loaded: state::PageKind,
        /// The page's own title-block fields, key and value, as the form shows them; a blank
        /// value shows the project's as a hint and is not stored.
        fields: Vec<(String, String)>,
        /// The fields as the dialog opened: only the ones changed since are saved, so a value
        /// changed meanwhile (by the assistant, or someone in a shared session) is kept.
        loaded: Vec<(String, String)>,
        /// The saved title block the page is drawn with (`None`: the project's page template),
        /// and as the dialog opened: an unchanged choice keeps the page's (#2166).
        template: Option<String>,
        template_loaded: Option<String>,
        error: Option<String>,
    },
    DeletePage(usize),
    /// View > Go to page: the page number or title fragment typed, whether the field has had
    /// the focus, and why the last try found no page.
    GoToPage {
        text: String,
        focused: bool,
        error: Option<String>,
    },
    /// View > Parameters: the snap step and grid spacing being edited (mm).
    Parameters {
        snap: f64,
        grid: f64,
        /// The object snap kinds being edited.
        osnap: canvas::ObjectSnap,
    },
    /// The project's texts with their translations, saved to `translations.toml`.
    Translations(translations_form::Form),
    /// The language to export the PDF in: an index into `langs` (the dictionary's languages,
    /// the source first), and a second one shown with it (`second - 1`; 0 for none).
    PdfLanguage {
        langs: Vec<String>,
        first: usize,
        second: usize,
    },
    /// File > Print: all pages and the reports, or (`current`) only the page shown (#2075).
    Print {
        current: bool,
    },
    /// File > Page setup, being edited.
    PageSetup(print::PageSetup),
    /// File > Print setup: the printer name being edited (empty: the default printer) and the
    /// printers the system lists.
    PrintSetup {
        printer: String,
        found: Vec<String>,
        /// Why the system could not list its printers, when it could not.
        error: Option<String>,
        /// The printers are still being asked for ([`App::printer_lookup`]).
        looking: bool,
    },
    /// File > Print sent: the print command runs on a worker thread ([`App::printing`]); its
    /// result replaces this once it ends (#2128).
    Printing,
    /// Project check findings.
    Check(Vec<wc_report::Finding>),
    /// The project's check rules, edited as rows; `loaded` is how the project had them when
    /// the dialog opened.
    Rules {
        rows: Vec<rules_form::RuleRow>,
        loaded: Vec<wc_core::check_rule::CheckRule>,
        /// The folder of the project the rules are of: another project opened meanwhile
        /// does not get them.
        dir: PathBuf,
    },
    /// Reports (parts, devices, wires, nets, terminals, cables, PLC I/O, contents, locations) as tables.
    Reports(wc_report::Kind),
    /// One report's layout, edited next to a preview of the report in it.
    ReportLayout {
        form: Box<report_layout_form::Form>,
        /// The folder of the project the layout is of: another project opened meanwhile
        /// does not get it.
        dir: PathBuf,
    },
    /// Write a new text at this point on the current page.
    Text(wc_core::geom::Point, String, bool),
    /// Pin a review comment at this point on the current page.
    Comment(wc_core::geom::Point, String, bool),
    /// Name a connection point of the black box being drawn, at this edge and offset.
    BoxPin {
        side: wc_core::BoxSide,
        offset: f64,
        name: String,
        focused: bool,
        error: Option<String>,
    },
    /// Tag the black box being drawn and put it on the page.
    BoxTag {
        tag: String,
        focused: bool,
        error: Option<String>,
    },
    /// The recorded versions of one page, newest first.
    PageHistory(String, Vec<wc_vcs::PageVersion>),
    /// The version message, and whether its field has had the keyboard yet.
    Commit(String, bool),
    /// The branch name, and whether its field has had the keyboard yet.
    NewBranch(String, bool),
    History(Vec<wc_vcs::subway::Row>),
    Library(Vec<wc_library::ItemStatus>),
    Message(String),
    /// Save refused: this project file waits to be written again (after a failed Undo or Redo,
    /// #662, or a symbol file held back for the save, #2089), but was changed outside
    /// WiringCraft since. Asks which version to keep.
    ChangedOutside(PathBuf),
    /// Save changes to the open project before what was asked drops them? (#1019)
    Unsaved(Leave),
    /// A base project being fetched from this git URL for a new project ([`App::fetch`]).
    Fetching(String),
    /// Help, Report a problem: the masked log to look at before anything is sent.
    Report {
        log: String,
        include: bool,
    },
    /// Name and description for a macro made from the copied selection, or from the whole
    /// page with id `page` (Page > Save page as macro), kept by id so a page moved meanwhile
    /// is still the one saved.
    SaveMacro {
        clip: edit::Clipboard,
        page: Option<String>,
        name: String,
        description: String,
        error: Option<String>,
    },
    /// Macros to insert.
    Macros(Vec<state::MacroEntry>),
    /// File > Import without a file picker: the file (and, for parts with no folder chosen,
    /// the library folder) typed, and why the picker could not be used.
    ImportPath {
        kind: imports::Kind,
        target: Option<import_symbols::ImportTarget>,
        file: prefs::FolderField,
        lib: prefs::FolderField,
        error: Option<String>,
    },
    /// File > Import, after the file is picked: the options the command line has for the
    /// format, with its defaults filled in.
    ImportOptions {
        file: PathBuf,
        /// The library folder for parts, chosen before the file.
        lib: Option<PathBuf>,
        target: Option<import_symbols::ImportTarget>,
        form: Box<imports::Form>,
        error: Option<String>,
        /// File > Open archive: the file goes into a new project next to it, made only when
        /// Import is pressed ([`App::import_as_new`]).
        new_project: bool,
    },
    /// Attach footprint drawing / Attach 3D model without a file picker: the file typed, and
    /// why the picker could not be used or the typed path was refused.
    AttachPath {
        kind: panels::Attach,
        part: String,
        file: prefs::FolderField,
        error: Option<String>,
    },
    /// Parts import: the library folder to write into, then the file.
    ImportParts {
        kind: imports::Kind,
        targets: Vec<import_symbols::ImportTarget>,
        /// An index into `targets`; one past the end is another folder, picked after the file.
        chosen: usize,
    },
    /// A project macro's placeholders and value sets (Insert macro, Placeholders…).
    MacroEdit {
        form: Box<macro_form::Form>,
        error: Option<String>,
    },
    /// Library, Import symbols: the library folders to import into and the one chosen.
    ImportSymbols {
        targets: Vec<import_symbols::ImportTarget>,
        chosen: usize,
        /// Overwrite symbols already in the library folder (off: they are kept and listed).
        replace: bool,
    },
    /// WAGO smartScript marker export: which markers, the text lines of each, the language of
    /// the header row, and optionally one terminal strip.
    WagoMarking {
        /// Terminals, wires, devices, cables (the order of [`wc_report::MarkerKind::ALL`]).
        kinds: [bool; 4],
        /// The first line, and up to two more.
        lines: [Option<wc_report::LineField>; 3],
        language: wc_report::Language,
        strip: Option<String>,
        /// The project's terminal strips, for the strip menu.
        strips: Vec<String>,
        /// Between the numbers of a multi-level terminal's levels on its marker.
        level_separator: String,
    },
}

/// Whether a dialog belongs to the open project, so it is closed when another project is
/// opened. Only the dialogs that do not refer to it stay: opening or making a project, a
/// message, a fetch in progress and the problem report.
/// What the person asked for that replaces or closes the open project, waiting while the
/// [`Dialog::Unsaved`] question about its unsaved changes is answered (#1019).
#[derive(Debug, Clone, PartialEq)]
enum Leave {
    /// Open the project in this folder in its place.
    Open(PathBuf),
    /// Make a new project from a project file and open it in its place (File > Open archive).
    ImportAsNew(Box<ImportAsNew>),
    /// Close the window.
    Close,
    /// Close the project and show the start screen (File > Close project).
    CloseProject,
}

impl Leave {
    /// How a message starts when what was asked for did not go on.
    fn not_done(&self) -> &'static str {
        match self {
            Leave::Open(_) | Leave::ImportAsNew(_) => "The project was not opened",
            Leave::Close => "The window was not closed",
            Leave::CloseProject => "The project was not closed",
        }
    }
}

/// Why a window close was called off while a dialog holds work of its own (#1019).
const DIALOG_HOLDS_CLOSE: &str = "The window was not closed: finish or close the open dialog first.";

/// Where a window close the person asked for stands (#1019).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Closing {
    #[default]
    No,
    /// Asked while a field had the keyboard: it waits a frame for the field's value to be
    /// entered, then asks about unsaved changes or closes.
    WaitsForTyped,
    /// Nothing unsaved stops it: the window is closed at the end of this frame.
    Go,
    /// The window was told to close: the close request that makes is let through.
    Going,
}

fn bound_to_project(d: &Dialog) -> bool {
    !matches!(
        d,
        Dialog::OpenPath(..)
            | Dialog::NewProject { .. }
            | Dialog::Message(_)
            | Dialog::Fetching(_)
            | Dialog::Printing
            | Dialog::Report { .. }
            | Dialog::ProjectPreview { .. }
    )
}

/// Work a dialog asks for after it closes.
type Then = Box<dyn FnOnce(&mut App)>;

struct App {
    prefs: Prefs,
    open: Option<Open>,
    ed: Editor,
    chrome: chrome::ChromeState,
    panels: panels::PanelState,
    dialog: Option<Dialog>,
    clipboard: edit::Clipboard,
    /// Text for the system clipboard after a copy, so Ctrl+V reaches the app as a paste even
    /// when the system clipboard was empty.
    copied_text: Option<String>,
    /// The interface theme currently applied to the context.
    applied_theme: theme::Mode,
    /// The AI assistant's conversation and panel.
    assistant: agent::Assistant,
    /// Web pages to open in the browser on the next frame.
    open_url: Vec<String>,
    /// The last status message and message box written to the log, so each is logged once.
    logged: (String, String),
    /// A message box's text and what the log gets instead, for a message that quotes drawing
    /// text (drawings are never logged).
    log_instead: Option<(String, String)>,
    /// The shared work session, when one is running, and its windows.
    share: share::Share,
    /// The symbol editor window, while it is open.
    symbol_editor: Option<symbol_editor::SymbolEditor>,
    /// The find and replace window, while it is open.
    find: Option<find_window::FindState>,
    /// The project manager window, while it is open.
    project_manager: Option<project_manager::ProjectManager>,
    /// A picker an action asked for, shown once the frame's actions have run.
    pending: Option<Pending>,
    /// The project folder open when the waiting picker was asked for: it is for that project.
    pending_for: Option<PathBuf>,
    /// The terminal strip editor, while open.
    strip_editor: Option<strip_editor::StripEditor>,
    /// The Library manager window, while open.
    library_manager: Option<library_manager::LibraryManager>,
    /// The library syncs running, kept while the Library manager is closed (see
    /// [`library_manager::Syncs`]).
    library_syncs: library_manager::Syncs,
    /// The layer list window is open.
    show_layers: bool,
    /// Counts the panel layouts put in place by Restore, Reset or a move: a new count gives the
    /// side panels new ids, so they open at the widths kept in the preferences.
    dock_gen: u32,
    /// When a floating panel's window last moved or was resized without the preferences
    /// being saved since (#2135): saved once it has rested a second, not on every step of a drag.
    float_unsaved: Option<f64>,
    /// The panels whose floating window moved or was resized since the preferences were last
    /// saved: only theirs is written on exit.
    float_moved: std::collections::BTreeSet<dock::Pane>,
    /// Floating windows to move to their kept place and size once (a restored layout): the
    /// window system keeps the builder a window opened with, so a changed one is not enough.
    float_place: std::collections::BTreeSet<dock::Pane>,
    /// Each floating panel's window as it was opened: the same each frame, so the window is
    /// not sent back to a place or size it is being dragged away from.
    float_opened: std::collections::HashMap<dock::Pane, egui::ViewportBuilder>,
    /// A field in a floating panel's own window had the keyboard last frame: a save, close or
    /// exit waits for its value as for one in the main window (#2153 review).
    float_typing: bool,
    /// The app's shortcuts pressed in a floating panel's own window, run in the next frame
    /// (#2156).
    float_keys: Vec<Action>,
    /// The selection and the comment the Properties panel edits, as of the last frame: a new
    /// pick shows that panel again when it is hidden.
    editing: (Vec<Selection>, Option<String>),
    /// The project check that runs after each edit (Check while drawing).
    live: live_check::LiveCheck,
    /// The open Project check list was opened from the live-check count in the status bar:
    /// it shows the live check's latest findings, not those of when it was opened.
    check_follows_live: bool,
    /// A base project being fetched from a git URL for a new project, off the window thread.
    fetch: Option<BaseFetch>,
    /// File > Import running on a worker thread ([`App::poll_import`]).
    importing: Option<Importing>,
    /// File > Print's command running on a worker thread, giving the message to show
    /// ([`App::poll_print`], #2128).
    printing: Option<print::Pending<String>>,
    /// Print setup asking the system for its printers on a worker thread
    /// ([`App::poll_printer_lookup`], #2128).
    printer_lookup: Option<print::Pending<Result<Vec<String>, String>>>,
    /// File > Archive project or Unarchive running on a worker thread ([`App::poll_zip`]).
    zipping: Option<Zipping>,
    /// The folder Unarchive and open unpacked, opened once nothing holds the open project
    /// ([`App::poll_unarchived`]).
    unarchived: Option<PathBuf>,
    /// Actions that save the project, waiting one frame for the field that had the keyboard to
    /// enter what was typed in it ([`wait_for_typed_value`]).
    after_typed: Vec<Action>,
    /// A window close the person asked for, while it waits for a typed value or is let through.
    closing: Closing,
    /// The window title last sent: it is sent again only when it changes, as the window would
    /// otherwise be retitled on every frame.
    title: String,
    /// What to tell about a new project that waits for the open project's unsaved changes to be
    /// answered, and the folder it is for: shown once that folder is opened, dropped when the
    /// question is cancelled or something else opens (#1978).
    after_open: Option<(PathBuf, String)>,
    /// The project preview set aside while the save question about the open project is asked
    /// (the dialog slot holds one dialog): shown again once the slot is free.
    preview_behind: Option<Dialog>,
}

/// File > Import running on a worker thread, and what to do with the project when it ends.
struct Importing {
    job: imports::Job,
    kind: imports::Kind,
    file: PathBuf,
    /// The library folder parts go into.
    lib: Option<PathBuf>,
    /// The library folder chosen in the parts dialog, declared in the project when it is new.
    target: Option<import_symbols::ImportTarget>,
    /// File > Open archive: the project made for the import, removed again when it fails.
    made: Option<MadeForImport>,
}

/// A project folder File > Open archive made for its import (#1966), and the project that was
/// open before, opened again when the import fails and the folder is removed.
#[derive(Debug, Clone)]
struct MadeForImport {
    dir: PathBuf,
    before: Option<PathBuf>,
    /// Why the starter library could not be added to it, told when the import is done.
    starter: Option<String>,
}

/// File > Open archive waiting for the answer about the open project's unsaved changes.
#[derive(Debug, Clone, PartialEq)]
struct ImportAsNew {
    kind: imports::Kind,
    file: PathBuf,
    options: imports::Options,
}

/// Said when something waits for an import that is running.
const IMPORT_RUNNING: &str = "An import is running; wait until it is done.";

/// File > Archive project or Unarchive running on a worker thread (#2093): the window keeps
/// drawing while the zip is written or unpacked, and [`App::poll_zip`] takes the result in.
struct Zipping {
    work: ZipWork,
    done: std::sync::mpsc::Receiver<ZipDone>,
    /// Set by Cancel in the status bar (#2108): the worker stops at its next entry.
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// What a [`Zipping`] does, and what is done with its result.
#[derive(Debug, Clone, PartialEq)]
enum ZipWork {
    /// Archive project into `file`. `note` (from the save dialog) and whether the project had
    /// unsaved changes go into the message.
    Archive { file: PathBuf, note: String, unsaved: bool },
    /// Unarchive `file`, then open the project unpacked (`and_open`) or say where it went.
    Unarchive { file: PathBuf, and_open: bool },
}

impl ZipWork {
    /// Said in the status bar while it runs.
    fn running(&self) -> String {
        match self {
            ZipWork::Archive { file, .. } => format!("Archiving the project to {}…", file.display()),
            ZipWork::Unarchive { file, .. } => format!("Unarchiving {}…", file.display()),
        }
    }
}

/// What the worker of a [`Zipping`] sends back when it ends.
#[derive(Debug)]
enum ZipDone {
    Archived(Result<project_zip::Archived, String>),
    Unarchived(Result<PathBuf, String>),
}

impl Zipping {
    /// Run `work` on a worker thread.
    fn start(work: ZipWork, project: Option<PathBuf>) -> Zipping {
        Zipping::start_with(work, project, Default::default())
    }

    /// [`Zipping::start`] with the flag Cancel sets.
    fn start_with(
        work: ZipWork,
        project: Option<PathBuf>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Zipping {
        let (tx, done) = std::sync::mpsc::channel();
        let job = work.clone();
        let cancelled = cancel.clone();
        std::thread::spawn(move || {
            let stop = || cancelled.load(std::sync::atomic::Ordering::Relaxed);
            let r = match (&job, project) {
                (ZipWork::Archive { file, .. }, Some(dir)) => {
                    ZipDone::Archived(project_zip::archive(&dir, file, &stop))
                }
                (ZipWork::Archive { .. }, None) => ZipDone::Archived(Err("no project is open".into())),
                (ZipWork::Unarchive { file, .. }, _) => ZipDone::Unarchived(project_zip::unarchive(file, &stop)),
            };
            // The window may be gone: nobody is left to tell.
            let _ = tx.send(r);
        });
        Zipping { work, done, cancel }
    }

    /// Whether Cancel was pressed.
    fn cancelled(&self) -> bool {
        self.cancel.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Cancel pressed: the worker stops at its next entry and removes what it wrote.
    fn cancel(&self) {
        self.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// What the status bar says while it runs, and whether Cancel is still offered.
    fn status(&self) -> (String, bool) {
        if self.cancelled() {
            (format!("Cancelling: {}", self.work.running()), false)
        } else {
            (self.work.running(), true)
        }
    }
}

/// Said when something waits for Archive project or Unarchive.
const ZIP_RUNNING: &str = "A project archive is being written or unpacked; wait until it is done.";

/// The file actions that wait while Archive project or Unarchive runs (#2093): those that
/// write or replace the project folder, open or close a project, or make another archive.
/// The exports, which write their own files from the project in memory, and editing go on.
fn waits_for_zip(a: Action) -> bool {
    matches!(
        a,
        Action::NewProject
            | Action::Open
            | Action::OpenArchive
            | Action::OpenRecent
            | Action::ProjectManager
            | Action::Save
            | Action::SaveAs
            | Action::SaveAsTemplate
            | Action::Commit
            | Action::CloseProject
            | Action::ArchiveProject
            | Action::Unarchive
            | Action::UnarchiveOpen
            | Action::Exit
    ) || a.name().starts_with("Import")
}

/// The actions that would change or select on the schematic under the symbol editor: held back
/// while it is open, from the keys, the menu, the toolbar and the assistant alike.
fn held_by_symbol_editor(a: Action) -> bool {
    matches!(
        a,
        Action::Cut
            | Action::Copy
            | Action::Paste
            | Action::Duplicate
            | Action::Rotate
            | Action::Mirror
            | Action::SelectAll
    )
}

/// Undo, Redo or Delete done in the symbol editor `ed`; false when `a` is none of them.
fn symbol_editor_edit(ed: &mut symbol_editor::SymbolEditor, a: Action) -> bool {
    match a {
        Action::Undo => ed.undo(),
        Action::Redo => ed.redo(),
        Action::Delete => ed.delete_selected(),
        _ => return false,
    }
    true
}

/// Why `what` (an action's label, or what an assistant tool does) was refused while the symbol
/// editor is open.
fn symbol_editor_refusal(what: &str) -> String {
    format!("{what} was not done: close the symbol editor first.")
}

/// The actions that do not change the project, its folder or which project is open: the only
/// ones carried out while an import runs.
fn allowed_while_importing(a: Action) -> bool {
    matches!(
        a,
        Action::ZoomIn
            | Action::ZoomOut
            | Action::ZoomFit
            | Action::ZoomArea
            | Action::PanTool
            | Action::ToggleGrid
            | Action::ToggleSnap
            | Action::ToggleOrtho
            | Action::ToggleObjectSnap
            | Action::ToggleLineWeights
            | Action::ToggleTheme
            | Action::ToggleChrome
            | Action::Layers
            | Action::Assistant
            | Action::PanePages
            | Action::PanePanels
            | Action::PaneDevices
            | Action::PaneSymbols
            | Action::PaneProperties
            | Action::PaneComments
            | Action::SavePanelLayout
            | Action::RestorePanelLayout
            | Action::ResetPanelLayout
            | Action::RequestFunction
            | Action::ReportMissing
    )
}

/// The view controls shown in the import window: while it is up the window takes every click,
/// so the toolbar's own are out of reach. All are [`allowed_while_importing`].
const IMPORT_VIEW_CONTROLS: &[Action] = &[
    Action::ZoomIn,
    Action::ZoomOut,
    Action::ZoomFit,
    Action::ToggleGrid,
    Action::ToggleTheme,
    Action::Layers,
];

/// Whether an import window view control ([`IMPORT_VIEW_CONTROLS`]) shows as on: the same
/// state its toolbar button and menu item show, so the grid and dark theme read as on there too.
fn import_view_control_on(a: Action, prefs: &Prefs, show_layers: bool) -> bool {
    match a {
        Action::ToggleGrid => prefs.show_grid,
        Action::ToggleTheme => prefs.theme == theme::Mode::Dark,
        Action::Layers => show_layers,
        _ => false,
    }
}

/// One docked column: its panels top to bottom, a line between two.
fn dock_column(
    ui: &mut egui::Ui,
    column: &[dock::Pane],
    open: &mut Open,
    ed: &mut Editor,
    ps: &mut panels::PanelState,
    out: &mut Vec<Action>,
) {
    for (k, pane) in column.iter().enumerate() {
        if k > 0 {
            ui.add_space(6.0);
            ui.separator();
        }
        let last = k + 1 == column.len();
        match pane {
            dock::Pane::Pages => panels::pages(ui, open, ed, out),
            dock::Pane::Panels => panels::panel_list(ui, open, ed, out),
            dock::Pane::Devices => panels::devices(ui, open, ed, out, last),
            dock::Pane::Symbols => panels::library(ui, open, ed, ps),
            dock::Pane::Properties => {
                let height = if last {
                    f32::INFINITY
                } else {
                    ui.available_height() * 0.6
                };
                egui::ScrollArea::vertical()
                    .id_salt("properties")
                    .max_height(height)
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width());
                        panels::properties(ui, open, ed, ps);
                    });
            }
            dock::Pane::Comments => panels::page_comments(ui, open, ed),
        }
    }
}

/// What the assistant and the docked columns draw this frame (#2034).
struct DockPlan {
    /// The panels in the left and the right column.
    columns: [Vec<dock::Pane>; 2],
    /// The widths of the assistant, the left and the right column this frame; `None`: not drawn.
    widths: [Option<f32>; 3],
    /// Each was narrowed or left out this frame to leave the canvas room.
    squeezed: [bool; 3],
}

/// The id of a docked column or the assistant: a new layout (`generation`) opens it at its kept
/// width; one squeezed by a narrow window has an id of its own, so its narrow width is not
/// remembered for when the window is wide again.
fn dock_panel_id(what: &str, side: dock::Side, generation: u32, squeezed: bool) -> egui::Id {
    let id = egui::Id::new((what, side, generation));
    if squeezed { id.with("squeezed") } else { id }
}

/// Whether panel `p` has anything to show: Panels only once the project has a panel layout,
/// Comments only while the page shown has review comments. One without is left out of its
/// column, or opens no floating window.
fn pane_has_content(p: dock::Pane, open: &Open, ed: &Editor) -> bool {
    match p {
        dock::Pane::Panels => !open.project.panels.is_empty(),
        dock::Pane::Comments => panels::has_page_comments(open, ed),
        _ => true,
    }
}

/// The commands that move a floating panel's open window to the place and size `s` keeps,
/// which are in the units the window opens at (points times the app's `zoom`).
fn float_place_commands(s: &dock::PaneState, zoom: f32) -> Vec<egui::ViewportCommand> {
    let mut out = vec![egui::ViewportCommand::InnerSize(
        egui::vec2(s.float_size[0], s.float_size[1]) / zoom,
    )];
    if let Some([x, y]) = s.float_at {
        out.push(egui::ViewportCommand::OuterPosition(egui::pos2(x, y) / zoom));
    }
    out
}

/// The side panel a View > Dockable panels toggle shows or hides.
fn dock_pane(a: Action) -> Option<dock::Pane> {
    Some(match a {
        Action::PanePages => dock::Pane::Pages,
        Action::PanePanels => dock::Pane::Panels,
        Action::PaneDevices => dock::Pane::Devices,
        Action::PaneSymbols => dock::Pane::Symbols,
        Action::PaneProperties => dock::Pane::Properties,
        Action::PaneComments => dock::Pane::Comments,
        _ => return None,
    })
}

/// The page View > Go to page means by `typed`: the page with that number (ignoring case),
/// else the first page whose title holds it (ignoring case), else why there is none.
fn find_page(pages: &[wc_core::Page], typed: &str) -> Result<usize, String> {
    let t = typed.trim();
    if t.is_empty() {
        return Err("Type a page number or a part of a page title.".into());
    }
    let low = t.to_lowercase();
    pages
        .iter()
        .position(|p| p.number.trim().eq_ignore_ascii_case(t))
        .or_else(|| pages.iter().position(|p| p.title.to_lowercase().contains(&low)))
        .ok_or_else(|| format!("No page has the number or a title with \u{201c}{t}\u{201d}."))
}

impl App {
    /// View > Parameters' OK: keep the snap step and grid spacing that can be used; a value
    /// that cannot keeps the one before.
    fn set_parameters(&mut self, snap: f64, grid: f64) {
        if prefs::valid_snap(snap) {
            self.prefs.snap = snap;
        }
        if prefs::valid_grid(grid) {
            self.prefs.grid = grid;
        }
        self.prefs.save();
    }

    /// View > Go to page: show the page `typed` names ([`find_page`]), as a click in the page
    /// tree does, or say why not.
    fn go_to_page(&mut self, typed: &str) -> Result<(), String> {
        let open = self.open.as_ref().ok_or("No project is open.")?;
        let i = find_page(&open.project.pages, typed)?;
        // A wire started on this page cannot end on another one.
        if self.ed.show_page(i) {
            self.ed.wire = None;
        }
        Ok(())
    }
}

/// Make a new project's folder a repository with its first version.
fn record_new_project(dir: &std::path::Path) -> Result<(), wc_vcs::Error> {
    let git = wc_vcs::Git::new(dir);
    git.init()?;
    git.commit("New project").map(|_| ())
}

#[cfg(test)]
thread_local! {
    /// Tests: why adding the starter library to a new project fails, in place of adding it.
    pub(crate) static STARTER_REFUSED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// A blank new project in `dir` gets the starter library next to the app, when there is one,
/// so the symbol picker is not empty. When it could not be added: what the person is told, why
/// and how to add it by hand. The project is left as it was then. An app installed without the
/// starter library has none to add: that is no problem.
fn add_starter_library(dir: &Path) -> Result<(), String> {
    let Some(lib) = starter_library() else { return Ok(()) };
    let location = lib.display().to_string();
    #[cfg(test)]
    let refused = STARTER_REFUSED.with(std::cell::Cell::get);
    #[cfg(not(test))]
    let refused: Option<&str> = None;
    let loaded = match refused {
        Some(why) => Err(wc_core::Error::Invalid(why.to_owned())),
        None => wc_core::store::load(dir),
    };
    loaded
        .and_then(|mut p| {
            p.meta.libraries.push(wc_core::project::LibrarySource {
                name: "starter".into(),
                kind: "folder".into(),
                location: location.clone(),
                reference: None,
            });
            wc_core::store::save(dir, &p).map(|_| ())
        })
        .map_err(|e| {
            format!(
                "The starter symbol library could not be added to the new project, so it has no symbols to place yet:\n{e}\nTo add it by hand: wiringcraft-cli -C {} lib add starter folder {}",
                shell_quoted(&dir.display().to_string(), cfg!(windows)),
                shell_quoted(&location, cfg!(windows)),
            )
        })
}

/// `arg` quoted for pasting into the shell people use on this system, with nothing in it
/// expanded: single quotes (PowerShell on Windows, a POSIX shell elsewhere), with a single
/// quote inside written the way that shell reads it.
fn shell_quoted(arg: &str, windows: bool) -> String {
    if windows {
        format!("'{}'", arg.replace('\'', "''"))
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// A blank project made in `dir` as File > New makes one: the starter library, and recorded
/// as its first version. The project is made also when the starter library could not be added:
/// what to tell the person about that then.
fn make_blank_project(dir: &Path) -> Result<Option<String>, String> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Project".into());
    wc_core::store::create(dir, &name).map_err(|e| e.to_string())?;
    let starter = add_starter_library(dir).err();
    record_new_project(dir).map_err(|e| format!("its first version could not be recorded: {e}"))?;
    Ok(starter)
}

/// Remove the folder File > Open archive made for a new project ([`imports::make_project_dir`]
/// made it, so it is ours): why it could not be, if it could not. A folder already gone left
/// nothing behind.
fn remove_made_dir(dir: &Path) -> Option<String> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(format!(
            "The folder made for it, {}, could not be removed: {e}",
            dir.display()
        )),
    }
}

/// `msg` with what else went wrong after it, one per line.
fn with_problems(msg: String, problems: impl IntoIterator<Item = String>) -> String {
    problems.into_iter().fold(msg, |msg, p| format!("{msg}\n{p}"))
}

/// What File > Open archive's options dialog says about the project it makes for `file`.
fn new_project_note(file: &Path) -> String {
    match imports::new_project_dir(file) {
        Ok(dir) => format!(
            "Opened as a new project in {}, made when Import is pressed and removed again if the import fails.",
            dir.display()
        ),
        Err(e) => format!("No new project can be made for it: {e}."),
    }
}

/// A new project's base project being fetched from a git repository on a thread of its own
/// ([`App::start_new_project`]), so a slow server does not hold the window up.
struct BaseFetch {
    /// Where the new project goes.
    dir: PathBuf,
    /// The repository it comes from, shown while it is fetched.
    source: String,
    /// The project that was open when the fetch started: the new one replaces only that one.
    was_open: Option<PathBuf>,
    /// The project is made and waits to be opened: Cancel no longer applies.
    made: bool,
    /// Set to stop the fetch: nothing is made then.
    cancel: std::sync::Arc<AtomicBool>,
    /// The outcome: made, why not, or `None` when it was cancelled.
    done: std::sync::mpsc::Receiver<Result<(), Option<String>>>,
}

/// A file or folder picker an action needs before it can be carried out. It is shown after the
/// frame's actions have run, so an action the assistant runs returns at once and the picker
/// waits for the person instead.
enum Pending {
    Open,
    /// File > Open archive: the project file to open as a new project.
    OpenArchive,
    /// File > Archive project: the zip file to write the open project to (#2036).
    ArchiveProject,
    /// File > Unarchive (`false`) or Unarchive and open (`true`): the project zip to unpack.
    Unarchive(bool),
    SaveAs,
    Export(Export),
    Marking(wc_report::MarkingOptions),
    /// Reports > Save as CSV; `true` for Excel: `;`-separated with a UTF-8 byte order mark.
    ReportCsv(wc_report::Kind, bool),
    /// File > Import; for parts, the library folder picked in the dialog (none: ask with the
    /// folder picker).
    Import(imports::Kind, Option<import_symbols::ImportTarget>),
    /// The WAGO configurator's article list to read back.
    WagoList,
    /// The panel layout's footprint drawing or 3D model for this part.
    Attach(panels::Attach, String),
}

/// Queue the picker `p` for the project in `dir` unless another waits: false when one does.
fn queue_pending(
    pending: &mut Option<Pending>,
    pending_for: &mut Option<PathBuf>,
    p: Pending,
    dir: Option<PathBuf>,
) -> bool {
    if pending.is_some() {
        return false;
    }
    *pending = Some(p);
    *pending_for = dir;
    true
}

/// Whether a picker queued while `asked_for` was open may still be shown with `now` open:
/// Open project always, the others only for the same project.
fn pending_applies(p: &Pending, asked_for: Option<&Path>, now: Option<&Path>) -> bool {
    matches!(p, Pending::Open | Pending::OpenArchive | Pending::Unarchive(_)) || asked_for == now
}

/// The whole-project exports that ask where to go.
#[derive(Debug, Clone)]
enum Export {
    /// The PDF, with its texts in these languages (none: as drawn).
    Pdf(Vec<String>),
    Drawings,
    Aml,
    WagoConfigurator,
    CutList,
}

struct StatusView<'a> {
    open: Option<&'a Open>,
    ed: &'a Editor,
    prefs: &'a Prefs,
    clipboard: &'a edit::Clipboard,
    sharing: bool,
    /// Undo and Redo in a shared session: whether this person has something to take back.
    share_undo: bool,
    share_redo: bool,
    /// The layer list window is open.
    show_layers: bool,
    /// The symbol editor, while open: Undo, Redo and Delete work on it.
    symbol_editor: Option<&'a symbol_editor::SymbolEditor>,
}

impl chrome::Status for StatusView<'_> {
    fn active(&self, a: Action) -> bool {
        match a {
            Action::Select => self.ed.tool == Tool::Select,
            Action::PlaceSymbol => self.ed.tool == Tool::Place,
            Action::DrawWire => self.ed.tool == Tool::Wire,
            Action::TextTool => self.ed.tool == Tool::Text,
            Action::CommentTool => self.ed.tool == Tool::Comment,
            Action::LineTool => self.ed.tool == Tool::Line,
            Action::RectTool => self.ed.tool == Tool::Rect,
            Action::CircleTool => self.ed.tool == Tool::Circle,
            Action::ArcTool => self.ed.tool == Tool::Arc,
            Action::PolylineTool => self.ed.tool == Tool::Polyline,
            Action::DimensionTool => self.ed.tool == Tool::Dimension,
            Action::CloudTool => self.ed.tool == Tool::Cloud,
            Action::RevisionTableTool => self.ed.tool == Tool::RevisionTable,
            Action::BlackBoxTool => self.ed.tool == Tool::BlackBox,
            Action::ToggleGrid => self.prefs.show_grid,
            Action::ToggleSnap => self.prefs.snap_on,
            Action::ToggleOrtho => self.prefs.ortho,
            Action::ToggleObjectSnap => self.prefs.osnap,
            Action::ToggleLineWeights => self.prefs.line_weights,
            Action::ZoomArea => self.ed.view_tool == Some(canvas::ViewTool::ZoomArea),
            Action::PanTool => self.ed.view_tool == Some(canvas::ViewTool::Pan),
            Action::Layers => self.show_layers,
            Action::ToggleAutoWire => self.prefs.auto_wire,
            Action::LiveCheck => self.prefs.live_check,
            Action::ToggleChrome => self.prefs.chrome == Chrome::Ribbon,
            Action::ToggleTheme => self.prefs.theme == theme::Mode::Dark,
            Action::Assistant => self.prefs.show_assistant,
            a => dock_pane(a).is_some_and(|p| self.prefs.dock.pane(p).shown),
        }
    }

    fn recent(&self) -> &[PathBuf] {
        &self.prefs.recent
    }

    fn enabled(&self, a: Action) -> bool {
        let has = self.open.is_some();
        if let Some(se) = self.symbol_editor {
            match a {
                Action::Undo => return se.can_undo(),
                Action::Redo => return se.can_redo(),
                Action::Delete => return se.selected.is_some(),
                // Refused while the editor is open (`carry_out`): not offered either (#1345).
                a if held_by_symbol_editor(a) => return false,
                _ => {}
            }
        }
        if self.open.is_some_and(|o| held_for(a, self.ed, &o.project).is_some()) {
            return false;
        }
        match a {
            Action::NewProject
            | Action::Open
            | Action::OpenRecent
            | Action::ProjectManager
            | Action::Exit
            | Action::OpenArchive
            | Action::Unarchive
            | Action::UnarchiveOpen
            | Action::ToggleChrome
            | Action::ToggleTheme
            | Action::ToggleGrid
            | Action::ToggleSnap
            | Action::ToggleOrtho
            | Action::ToggleObjectSnap
            | Action::ToggleLineWeights
            | Action::Parameters
            | Action::PageSetup
            | Action::PrintSetup
            | Action::Layers
            | Action::ToggleAutoWire
            | Action::LiveCheck
            | Action::Assistant
            | Action::PanePages
            | Action::PanePanels
            | Action::PaneDevices
            | Action::PaneSymbols
            | Action::PaneProperties
            | Action::PaneComments
            | Action::SavePanelLayout
            | Action::ResetPanelLayout
            | Action::ReportProblem
            | Action::RequestFunction
            | Action::ReportMissing
            | Action::JoinSession => true,
            Action::RestorePanelLayout => self.prefs.saved_layout.is_some(),
            Action::ShareSession => has || self.sharing,
            // In a session, undo takes back this person's own changes through the host.
            Action::Undo if self.sharing => self.share_undo,
            Action::Redo if self.sharing => self.share_redo,
            Action::DeletePage => self.open.is_some_and(|o| o.project.pages.len() > 1),
            Action::ArrangePanel | Action::DeletePanel | Action::CopyPanel => has && self.ed.panel.is_some(),
            // The panel view shows no schematic page for these to work on (#824).
            Action::SelectAll | Action::Copy | Action::Cut | Action::Paste if self.ed.panel.is_some() => false,
            Action::PageUp => self.open.is_some_and(|o| o.page_step(self.ed.page, true).is_some()),
            Action::RenamePageFolder => self
                .open
                .as_ref()
                .and_then(|o| o.project.pages.get(self.ed.page))
                .is_some_and(|p| p.folder.is_some()),
            Action::PageDown => self.open.is_some_and(|o| o.page_step(self.ed.page, false).is_some()),
            Action::PrevPage => has && self.ed.page > 0,
            Action::NextPage => self.open.is_some_and(|o| self.ed.page + 1 < o.project.pages.len()),
            Action::Save => self.open.is_some_and(|o| o.dirty),
            Action::Undo => self.open.is_some_and(Open::can_undo),
            Action::Redo => self.open.is_some_and(Open::can_redo),
            Action::Delete if self.ed.panel.is_some() => has && self.ed.panel_pick.is_some(),
            Action::Delete | Action::Copy | Action::Cut | Action::Duplicate | Action::SaveMacro => {
                has && !self.ed.selection.is_empty()
            }
            // Only a device turns; a picked rail or duct does not.
            Action::Rotate if self.ed.panel.is_some() => {
                has && self.open.as_ref().is_some_and(|o| {
                    let picked = self.ed.panel.zip(self.ed.panel_pick);
                    let item = picked.and_then(|(pi, i)| o.project.panels.get(pi)?.items.get(i));
                    matches!(item, Some(wc_core::panel::PanelItem::Device { .. }))
                })
            }
            Action::Mirror if self.ed.panel.is_some() => false,
            // A picture goes on the schematic page, which a panel shown hides.
            Action::InsertPicture => has && self.ed.panel.is_none(),
            Action::Rotate | Action::Mirror if self.ed.tool == Tool::Place => has,
            Action::Rotate | Action::Mirror => {
                has && self.ed.selection.iter().any(|s| matches!(s, Selection::Symbol(_)))
            }
            Action::Paste => has && !self.clipboard.is_empty(),
            _ => has,
        }
    }
}

impl App {
    /// Why the window does not save while a command of the assistant runs.
    pub(crate) const SAVE_WAITS: &str = "Saving waits until the assistant's command has finished.";
    pub(crate) const ARCHIVE_WAITS: &str = "Archiving waits until the assistant's command has finished.";
    pub(crate) const TEMPLATE_WAITS: &str = "Save as template waits until the assistant's command has finished.";

    /// Why the Translations dialog does not save into a folder that is not the open project's.
    pub(crate) const TRANSLATIONS_ELSEWHERE: &str = "Not saved: this dialog was opened for another project folder than the one that is open now. Close it and open Translations again.";

    /// OK in the Translations dialog: save `form`'s dictionary into the open project, as one
    /// undo step however many cells changed (#589). A guest in a shared session is refused as
    /// the assistant's `translations` tool refuses, and nothing is written: the session does
    /// not carry the file. A form that is not for the open project is refused too, and nothing
    /// is written: its save would be in no undo history (after Save as the form follows the
    /// project into the copy, [`App::save_copy`]). While a command of the assistant runs
    /// (`command_running`) nothing is saved, as with Save: what changes on disk meanwhile is
    /// taken as the command's change.
    pub(crate) fn save_translations(
        open: Option<&mut Open>,
        share: &share::Share,
        command_running: bool,
        form: &translations_form::Form,
    ) -> Result<String, String> {
        if command_running {
            return Err(App::SAVE_WAITS.to_owned());
        }
        if share.active() && !share.is_host() {
            return Err(Open::TRANSLATIONS_GUEST.to_owned());
        }
        match open {
            Some(open) if form.is_for(&open.dir) => open.translations_change(|_| form.save()),
            _ => Err(App::TRANSLATIONS_ELSEWHERE.to_owned()),
        }
    }

    /// Keep the open project in step with the shared session, at the end of the frame so this
    /// frame's change goes out. Nothing goes out while a button is held or the live cover form
    /// is open, so one action is one change.
    fn sync_session(&mut self, ctx: &egui::Context) {
        if !self.share.active() {
            self.ed.held_by.clear();
            if let Some(o) = self.open.as_mut() {
                o.held_by_others.clear();
            }
            return;
        }
        // While an assistant command runs, its files are its own: nothing is sent, and a joined
        // copy waits, so the dirty project is not saved over the command's changes.
        let busy = ctx.input(|i| i.pointer.any_down())
            || matches!(
                self.dialog,
                // The unsaved-changes question too: a join would save what it asks about.
                Some(Dialog::Cover { .. } | Dialog::Template { .. } | Dialog::Racks { .. } | Dialog::Unsaved(_))
            )
            || self.assistant.command_running();
        self.share.set_command_running(self.assistant.command_running());
        self.sync_session_now(busy);
        // Others' changes arrive without any input here.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    /// The work of `sync_session`, also used by the assistant's undo so the changes it made
    /// earlier in the same answer are in the session's history first.
    fn sync_session_now(&mut self, busy: bool) {
        if !self.share.active() {
            return;
        }
        // A save waiting for a typed value runs on the project it was asked for first: a
        // joined copy waits for it, also when an assistant's Undo syncs before the panels.
        // So does a close, from the frame it waits for a typed value until the window is gone
        // (after Don't save, a join would save what the person chose to drop), and an Open
        // whose file dialog has not been shown yet. And so does the unsaved-changes question:
        // its answer saves or drops the project it was asked about. And an assistant's open
        // waiting for a typed value, until the panels have entered it (#1091).
        let busy = busy
            || !self.after_typed.is_empty()
            || self.assistant.enter_typed
            || self.closing != Closing::No
            || matches!(self.pending, Some(Pending::Open | Pending::OpenArchive | Pending::Unarchive(true)))
            || matches!(self.dialog, Some(Dialog::Unsaved(_)))
            // A project picked to open waits for the next frame: a join now would replace the
            // open project before the user's Open runs.
            || self.chrome.open_recent.is_some();
        let page = self.open.as_ref().and_then(|o| match self.ed.panel {
            Some(_) => None,
            None => o.project.pages.get(self.ed.page).map(|p| p.id.clone()),
        });
        // The page under the canvas, also under an open panel: it is found again after the
        // sync, and so is what was selected on it.
        let mut shown = self
            .open
            .as_ref()
            .and_then(|o| o.project.pages.get(self.ed.page))
            .map(|p| p.id.clone());
        // The panel shown and its picked item, found again after the sync: a merge replaces
        // whole panels, so their places in the lists can change.
        let panel_before = self.open.as_ref().and_then(|o| panel_pick_before(&self.ed, &o.project));
        // The shown page's graphics, so a selection follows its items when a merge moves them.
        let graphics_before = self
            .open
            .as_ref()
            .and_then(|o| o.project.pages.get(self.ed.page))
            .map(|p| (p.id.clone(), p.graphics.clone(), p.clouds.clone()));
        if let Some(joined) = self.share.frame(self.open.as_mut(), page, busy) {
            // The joined copy replaces the open project: keep its unsaved work first.
            if let Some(o) = self.open.as_mut()
                && o.dirty
                && let Err(e) = o.save()
            {
                self.share.stop();
                self.dialog = Some(Dialog::Message(format!(
                    "Left the session: the open project could not be saved before switching to the shared copy:\n{e}"
                )));
                return;
            }
            self.ed = Editor::default();
            // The fresh editor keeps the user's hidden and locked layers.
            self.apply_layers();
            self.panels.reset();
            self.dialog = None;
            self.prefs.remember(joined.dir.clone());
            self.prefs.save();
            self.open = Some(joined);
            // The id belonged to the project left behind.
            shown = None;
        } else if let (Some((id, pick)), Some(o)) = (&panel_before, &self.open) {
            follow_panel_pick(&mut self.ed, &o.project, id, pick.as_ref());
        }
        // Others may have added or removed pages before this one: keep showing the same page.
        if let (Some(id), Some(o)) = (&shown, &self.open)
            && let Some(i) = o.project.pages.iter().position(|p| &p.id == id)
        {
            self.ed.page = i;
        }
        // A page shown in the navigator may have been removed by someone else.
        if let Some(o) = &self.open
            && self.ed.page >= o.project.pages.len()
        {
            self.ed.page = o.project.pages.len().saturating_sub(1);
        }
        // A wire being drawn may start on a pin that the sync removed.
        if let Some(o) = &self.open
            && let Some((wc_core::Endpoint::Pin { item, .. }, _)) = &self.ed.wire
            && o.project.pages.get(self.ed.page).and_then(|p| p.symbol(item)).is_none()
        {
            self.ed.wire = None;
        }
        let waiting = self.share.unanswered_edits() > 0;
        // A refused change of the page ends the wait: what comes back there is not the paste
        // (the host may have added an equal drawing in the meantime).
        let refused = self.share.take_refused_pages();
        if self
            .ed
            .waiting_graphics
            .as_ref()
            .is_some_and(|w| refused.contains(&w.page))
        {
            self.ed.waiting_graphics = None;
        }
        // A selection made since the last sync is the user's, and ends the wait (looked at
        // before this sync moves selected drawings to where they are now).
        if self
            .ed
            .waiting_graphics
            .as_ref()
            .is_some_and(|w| w.selection != self.ed.selection)
        {
            self.ed.waiting_graphics = None;
        }
        if let Some((id, old, old_clouds)) = &graphics_before {
            match self.open.as_ref().and_then(|o| o.project.pages.get(self.ed.page)) {
                Some(p) if &p.id == id => {
                    edit::remap_clouds(&mut self.ed.selection, old_clouds, &p.clouds);
                    let before = self.ed.selection.clone();
                    edit::remap_graphics(&mut self.ed.selection, old, &p.graphics);
                    // A change of this person's that the host has not answered can show the
                    // page without what it added (a whole page waits for the host): what was
                    // selected of it is selected again once it is back.
                    let lost = edit::lost_graphics(&before, old, &p.graphics);
                    if waiting && !lost.is_empty() {
                        let w = self.ed.waiting_graphics.get_or_insert_with(|| edit::WaitingGraphics {
                            page: id.clone(),
                            items: Vec::new(),
                            selection: Vec::new(),
                        });
                        if &w.page == id {
                            w.items.extend(lost);
                        }
                    }
                }
                // The page was removed: what was selected on it is not on the page shown now.
                _ => self.ed.selection.clear(),
            }
        }
        if let Some(mut w) = self.ed.waiting_graphics.take()
            && let Some(p) = self.open.as_ref().and_then(|o| o.project.pages.get(self.ed.page))
            && p.id == w.page
        {
            edit::restore_graphics(&mut w.items, &mut self.ed.selection, &p.graphics);
            // A drawing back on a layer hidden or locked meanwhile is not selected again.
            let layers = &self.ed.layers;
            self.ed.selection.retain(|s| layers.may_select(s));
            // Still away with every change answered: the host refused it.
            if !w.items.is_empty() && waiting {
                w.selection = self.ed.selection.clone();
                self.ed.waiting_graphics = Some(w);
            }
        }
        self.ed.held_by = self.share.held_by_others();
        if let Some(o) = self.open.as_mut() {
            o.held_by_others = self.ed.held_by.clone();
        }
        if let Some(note) = self.share.take_notes().pop() {
            applog::info(&format!("shared session: {note}"));
            self.ed.message = note;
        }
    }

    fn new(cc: &eframe::CreationContext<'_>, dir: Option<PathBuf>) -> Self {
        let mut prefs = Prefs::load();
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, prefs.theme);
        let mut app = Self {
            prefs: Prefs::default(),
            open: None,
            ed: Editor::default(),
            chrome: Default::default(),
            panels: Default::default(),
            dialog: None,
            clipboard: edit::Clipboard::default(),
            copied_text: None,
            applied_theme: prefs.theme,
            assistant: agent::Assistant::default(),
            open_url: Vec::new(),
            logged: Default::default(),
            log_instead: None,
            share: Default::default(),
            symbol_editor: None,
            find: None,
            project_manager: None,
            pending: None,
            pending_for: None,
            show_layers: prefs.show_layers,
            strip_editor: None,
            library_manager: None,
            library_syncs: Default::default(),
            live: Default::default(),
            check_follows_live: false,
            fetch: None,
            importing: None,
            printing: None,
            printer_lookup: None,
            zipping: None,
            unarchived: None,
            after_typed: Vec::new(),
            closing: Closing::No,
            title: String::new(),
            after_open: None,
            preview_behind: None,
            dock_gen: 0,
            float_unsaved: None,
            float_moved: Default::default(),
            float_place: Default::default(),
            float_opened: Default::default(),
            float_typing: false,
            float_keys: Vec::new(),
            editing: Default::default(),
        };
        // A file given on the command line is opened as File > Open opens it when picked
        // ([`open_target`], #2054): a project.toml opens its folder; another file goes to
        // [`App::open_picked`] once the most recent project is open (#1966).
        let (dir, archive) = match dir {
            Some(f) if f.is_file() => match open_target(&f) {
                OpenTarget::Project(d) => (Some(d), None),
                _ => (None, Some(f)),
            },
            d => (d, None),
        };
        let dir = dir.or_else(|| prefs.recent.first().cloned());
        if let Some(d) = dir {
            app.open_dir(&d, &mut prefs);
        }
        app.chrome = chrome::ChromeState::with_ribbon_tab(prefs.ribbon_tab);
        app.prefs = prefs;
        if let Some(f) = archive {
            app.open_picked(&f);
        }
        app
    }

    /// Open the project in `dir` in place of the open one. With unsaved changes in the open
    /// project the person is asked first whether to save them (#1019); it opens once answered.
    fn open_dir(&mut self, dir: &std::path::Path, prefs: &mut Prefs) {
        if self.held_by_symbol_edits(Leave::Open(PathBuf::new()).not_done()) {
            self.after_open = None;
            return;
        }
        // A black box form changed and not applied (or refused) is not in the project yet either.
        let unsaved = self.unsaved();
        if self.importing.is_none() && unsaved {
            self.ask_unsaved(Leave::Open(dir.to_path_buf()));
            return;
        }
        self.replace_project(dir, prefs);
    }

    /// Open the project in `dir`, dropping the open one as it is.
    fn replace_project(&mut self, dir: &std::path::Path, prefs: &mut Prefs) {
        // Told only when the project it is for opens now; else it no longer applies.
        let after = self.after_open.take();
        // The import writes to the open project's folder and is taken into it when it ends.
        if self.importing.is_some() {
            self.dialog = Some(Dialog::Message(format!("The project was not opened: {IMPORT_RUNNING}")));
            return;
        }
        // An archive being written reads the open project's folder (#2093).
        if self.zipping.is_some() {
            self.dialog = Some(Dialog::Message(format!("The project was not opened: {ZIP_RUNNING}")));
            return;
        }
        let dir = &match prefs::absolute(dir) {
            Ok(d) => d,
            Err(e) => {
                self.dialog = Some(Dialog::Message(format!("Could not open the project: {e}")));
                return;
            }
        };
        match Open::load(dir) {
            Ok(o) => {
                // A form of the old project (Delete page, Save as, properties...) must not act
                // on the new one.
                if self.dialog.as_ref().is_some_and(bound_to_project) {
                    self.dialog = None;
                }
                self.ed = Editor::default();
                // A save waiting for a typed value was for the project left behind.
                self.after_typed.clear();
                // The fresh editor keeps the user's hidden and locked layers (`prefs` is the
                // user's list here: `self.prefs` may be taken out while this runs).
                self.ed.layers = prefs.layers.clone();
                self.panels.reset();
                self.ed.message = format!("Opened {}", dir.display());
                self.open = Some(o);
                prefs.remember(dir.to_path_buf());
                prefs.save();
                if let Some((for_dir, m)) = after
                    && prefs::absolute(&for_dir).is_ok_and(|d| d == *dir)
                {
                    self.dialog = Some(Dialog::Message(m));
                }
            }
            Err(e) => {
                applog::warn(&format!("could not open {}: {e}", dir.display()));
                self.dialog = Some(Dialog::Message(format!("Could not open {}:\n{e}", dir.display())));
            }
        }
    }

    /// Save the open project as a copy in `d` and work on in the copy; the error says why not.
    fn save_as_to(&mut self, d: &Path) -> Result<(), String> {
        let (d, links) = self.save_copy(d)?;
        let mut m = format!("Saved as {}; you are working in the copy now.", d.display());
        m.push_str(&project_manager::links_left_out(&links));
        self.ed.message = m;
        self.prefs.remember(d);
        self.prefs.save();
        Ok(())
    }

    /// The project's part of [`App::save_as_to`]: copy the open project into `d` and work on
    /// there. Returns the copy's folder and the links left out. A Translations dialog open for
    /// the project goes on in the copy, which holds the same `translations.toml`: its OK then
    /// saves there, as an undo step of the project that is open, not into the original.
    pub(crate) fn save_copy(&mut self, d: &Path) -> Result<(PathBuf, Vec<PathBuf>), String> {
        if let Some(why) = self.save_as_refused() {
            return Err(why.into());
        }
        let Some(open) = self.open.as_mut() else {
            return Err("No project is open.".into());
        };
        let from = open.dir.clone();
        let saved = open.save_as(d).map_err(|e| format!("Save as failed:\n{e}"))?;
        if let Some(Dialog::Translations(form)) = self.dialog.as_mut()
            && form.is_for(&from)
        {
            form.dir = open.dir.clone();
        }
        Ok(saved)
    }

    /// Why Save as cannot be done now, checked again when its dialog would open: the assistant
    /// can start a command or a session can start between the action and its dialog.
    fn save_as_refused(&self) -> Option<&'static str> {
        if self.importing.is_some() {
            Some(IMPORT_RUNNING)
        } else if self.zipping.is_some() {
            Some(ZIP_RUNNING)
        } else if self.share.active() {
            Some(
                "Save as is not available in a shared session: it would end the session. Stop sharing (or leave) first.",
            )
        } else if self.assistant.command_running() {
            Some("Saving waits until the assistant's command has finished.")
        } else {
            None
        }
    }

    /// Save as template: keep the open project, as last saved, as the template `name` in the
    /// templates folder. Returns what to tell; the error says why not, with nothing made.
    fn save_template(&mut self, name: &str) -> Result<String, String> {
        let Some(open) = self.open.as_ref() else {
            return Err("No project is open.".into());
        };
        if self.assistant.command_running() {
            return Err(App::TEMPLATE_WAITS.into());
        }
        // An archive started while the dialog was open: the dialog's Save does not pass the
        // check the menu action has.
        if self.zipping.is_some() {
            return Err(ZIP_RUNNING.into());
        }
        // The template is made from the project folder: changes not saved yet would be missing,
        // and so would a black-box draft not applied yet.
        if self.unsaved() {
            return Err("The project has unsaved changes: save it first, then save it as a template.".into());
        }
        let templates = prefs::templates_dir().ok_or("There is no settings folder to keep templates in.")?;
        let dir = prefs::template_dir_for(&templates, name)?;
        wc_core::base::create_template(&open.dir, &dir).map_err(|e| format!("The template was not saved:\n{e}"))?;
        Ok(format!(
            "Saved as the template \"{}\" in {}; New project can start from it.",
            name.trim(),
            dir.display()
        ))
    }

    /// Show the picker an action asked for, then carry the action out with what was picked.
    fn ask(&mut self, p: Pending) {
        if let (Pending::SaveAs, Some(why)) = (&p, self.save_as_refused()) {
            self.ed.message = why.into();
            return;
        }
        if let Pending::Open = p {
            // Next to the open project, so its siblings show; else the usual projects folder.
            let start = self
                .open
                .as_ref()
                .and_then(|o| o.dir.parent())
                .map(Path::to_path_buf)
                .unwrap_or_else(prefs::projects_dir);
            match pick_open_project(&start) {
                Picked::Path(f) => self.open_picked(&f),
                // Without a picker the folder or file can still be typed, or picked from the
                // recent ones.
                Picked::Failed(e) | Picked::Unsure(e) => {
                    let field = prefs::FolderField::typed(start.display().to_string());
                    let why = format!("{e} Type the project folder or the file instead.");
                    self.dialog = Some(Dialog::OpenPath(field, Some(why)));
                }
                Picked::Cancelled => {}
            }
            return;
        }
        if let Pending::OpenArchive = p {
            let start = self
                .open
                .as_ref()
                .and_then(|o| o.dir.parent())
                .map(Path::to_path_buf)
                .unwrap_or_else(prefs::projects_dir);
            match pick_open(Action::OpenArchive.info().tip, &start, imports::ARCHIVE_FILTER) {
                Picked::Path(f) => self.open_archive(&f),
                // Without a picker the file's path can be typed in the Open form, which takes it.
                Picked::Failed(e) | Picked::Unsure(e) => {
                    let field = prefs::FolderField::typed(start.display().to_string());
                    self.dialog = Some(Dialog::OpenPath(field, Some(e)));
                }
                Picked::Cancelled => {}
            }
            return;
        }
        if let Pending::Unarchive(and_open) = p {
            let start = self
                .open
                .as_ref()
                .and_then(|o| o.dir.parent())
                .map(Path::to_path_buf)
                .unwrap_or_else(prefs::projects_dir);
            let title = if and_open {
                Action::UnarchiveOpen.info().tip
            } else {
                Action::Unarchive.info().tip
            };
            match pick_open(title, &start, project_zip::FILTER) {
                Picked::Path(f) => self.unarchive(&f, and_open),
                Picked::Failed(e) | Picked::Unsure(e) => {
                    let e = e.strip_suffix(TYPE_INSTEAD).unwrap_or(&e);
                    self.dialog = Some(Dialog::Message(format!("{e} Nothing was unarchived.")));
                }
                Picked::Cancelled => {}
            }
            return;
        }
        if let Pending::ArchiveProject = p {
            self.archive_project(&pick_save);
            return;
        }
        if let Pending::Import(kind, target) = p {
            self.import(kind, target);
            return;
        }
        let Some(open) = self.open.as_mut() else { return };
        match p {
            Pending::Open
            | Pending::OpenArchive
            | Pending::Unarchive(_)
            | Pending::ArchiveProject
            | Pending::Import(..) => {}
            Pending::Attach(kind, part) => match attach_target(kind, &part, &open.dir, &pick_open) {
                Some(Ok(file)) => {
                    self.ed.message = kind.apply(open, &part, &file);
                    // Asked for from the Library manager's parts tab: it says so there too.
                    if let Some(m) = self.library_manager.as_mut() {
                        m.message = self.ed.message.clone();
                    }
                }
                Some(Err(form)) => self.dialog = Some(form),
                None => {}
            },
            Pending::SaveAs => {
                let parent = open
                    .dir
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(prefs::projects_dir);
                let name = open
                    .dir
                    .file_name()
                    .map(|n| format!("{} copy", n.to_string_lossy()))
                    .unwrap_or_default();
                match pick_save(
                    "Save project as: the name is the new project folder",
                    &parent,
                    &name,
                    None,
                ) {
                    Picked::Path(d) => {
                        if let Err(e) = self.save_as_to(&d) {
                            self.dialog = Some(Dialog::Message(e));
                        }
                    }
                    // Without a save dialog the folder can be typed.
                    Picked::Failed(e) | Picked::Unsure(e) => {
                        let field = prefs::FolderField::typed(parent.join(&name).display().to_string());
                        self.dialog = Some(Dialog::SaveAsPath(
                            field,
                            Some(format!("{e} Type the folder for the copy.")),
                        ));
                    }
                    Picked::Cancelled => {}
                }
            }
            Pending::Export(Export::Drawings) => {
                let default = open.dir.join("export").join("drawings");
                let (dir, note) = match pick_folder("Export the pages as drawings into", &default.display().to_string())
                {
                    Picked::Path(d) => (d, String::new()),
                    Picked::Failed(e) => {
                        // No folder field here: the picker's "type the folder" hint does not apply.
                        let e = e.strip_suffix(TYPE_INSTEAD).unwrap_or(&e);
                        let note = format!("{e} So they go to the usual place, {}.\n\n", default.display());
                        (default, note)
                    }
                    // Perhaps a quick Cancel: nothing is written.
                    Picked::Unsure(e) => {
                        let e = e.strip_suffix(TYPE_INSTEAD).unwrap_or(&e);
                        self.dialog = Some(Dialog::Message(format!("{e} Nothing was exported.")));
                        return;
                    }
                    Picked::Cancelled => return,
                };
                let (shown, logged) = export_drawings_logged(open, &dir);
                self.show_message_logged_as(note.clone() + &shown, note + &logged);
            }
            Pending::Export(Export::WagoConfigurator) if nothing_for_configurator(open) => {
                self.dialog = Some(Dialog::Message(export_wago_configurator_to(
                    open,
                    &open.dir.join("export"),
                )));
            }
            Pending::Export(Export::CutList) if nothing_for_cut_list(open) => {
                self.dialog = Some(Dialog::Message(export_cut_list_to(open, &open.dir.join("export"))));
            }
            Pending::Marking(options) if !marking_strip_listed(open, &options) => {
                self.dialog = Some(Dialog::Message(export_wago_marking_to(
                    open,
                    &options,
                    &open.dir.join("export"),
                )));
            }
            Pending::Export(kind) => {
                if let Some(msg) = export_whole(open, kind, &pick_save) {
                    self.dialog = Some(Dialog::Message(msg));
                }
            }
            Pending::Marking(options) => self.dialog = Some(export_markers(open, &options, &pick_save)),
            Pending::WagoList => {
                let file = match pick_open(
                    "WAGO configurator list with articles",
                    &open.dir.join("export"),
                    ("CSV list", &["csv", "txt"]),
                ) {
                    Picked::Path(f) => f,
                    Picked::Failed(e) | Picked::Unsure(e) => {
                        self.dialog = Some(Dialog::Message(e));
                        return;
                    }
                    Picked::Cancelled => return,
                };
                let msg = match std::fs::read(&file) {
                    Ok(bytes) => open
                        .import_wago_configured(&bytes)
                        .unwrap_or_else(|e| format!("Nothing imported: {e}")),
                    Err(e) => format!("{}: {e}", file.display()),
                };
                self.dialog = Some(Dialog::Message(msg));
            }
            Pending::ReportCsv(kind, excel) => {
                let default = open.dir.join("export").join(format!("{}.csv", kind.name()));
                let title = if excel {
                    "Save report as CSV for Excel"
                } else {
                    "Save report as CSV"
                };
                let (path, note) = match export_target(title, &default, ("CSV", &["csv"]), &pick_save) {
                    Ok(target) => target,
                    Err(why) => {
                        if let Some(why) = why {
                            self.dialog = Some(Dialog::Message(why));
                        }
                        return;
                    }
                };
                let inputs = wc_report::Inputs {
                    project: &open.project,
                    symbols: &open.symbols,
                    parts: &open.parts,
                };
                let table = wc_report::build(kind, &inputs);
                self.ed.message = match write_creating(&path, report_csv(&table, excel)) {
                    Ok(()) => format!("{}Saved {}", note.replace("\n\n", " "), path.display()),
                    Err(e) => format!("Could not save {}: {e}", path.display()),
                };
            }
        }
    }

    /// File > Import: pick the file (and, for parts, the library folder), then run the import
    /// the CLI runs and show what it said.
    fn import(&mut self, kind: imports::Kind, target: Option<import_symbols::ImportTarget>) {
        if let Some(why) = self.import_refused() {
            self.dialog = Some(Dialog::Message(why.to_owned()));
            return;
        }
        let Some(open) = self.open.as_ref() else { return };
        let typed = |file: String, why: String| Dialog::ImportPath {
            kind,
            target: target.clone(),
            file: prefs::FolderField::typed(file),
            lib: prefs::FolderField::default(),
            error: Some(why),
        };
        let file = match pick_open(kind.title(), &open.dir, kind.filter()) {
            Picked::Path(f) => f,
            // Without a picker (or perhaps one that never showed) the path can still be typed.
            Picked::Failed(e) | Picked::Unsure(e) => {
                self.dialog = Some(typed(String::new(), e));
                return;
            }
            Picked::Cancelled => return,
        };
        let lib = if let Some(t) = target.as_ref().filter(|_| kind.needs_library()) {
            Some(t.root.clone())
        } else if kind.needs_library() {
            let start = open.dir.display().to_string();
            match pick_folder("Library folder for the imported parts", &start) {
                Picked::Path(d) => Some(d),
                Picked::Failed(e) | Picked::Unsure(e) => {
                    self.dialog = Some(typed(file.display().to_string(), e));
                    return;
                }
                Picked::Cancelled => return,
            }
        } else {
            None
        };
        self.import_picked(kind, &file, lib.as_deref(), target);
    }

    /// The file is chosen: ask for the options the format has ([`imports::Kind::options`]), or
    /// start at once when it has none.
    fn import_picked(
        &mut self,
        kind: imports::Kind,
        file: &Path,
        lib: Option<&Path>,
        target: Option<import_symbols::ImportTarget>,
    ) {
        if kind.options().is_empty() {
            self.import_from(kind, file, lib, target, &imports::Options::default());
            return;
        }
        let Some(open) = self.open.as_ref() else { return };
        let mut form = imports::Form::new(open, kind, file);
        // The library folders a parts import offers; without the project's library list only
        // another folder can be chosen, and the dialog says why.
        let mut error = None;
        if form.has(imports::Opt::Library) {
            match wc_library::Library::open(&open.dir, &open.project) {
                Ok(library) => form.libraries = library_targets(&library, open),
                Err(e) => {
                    error = Some(format!(
                        "The project's library folders could not be listed: {e}. Another folder can still be chosen."
                    ));
                }
            }
        }
        self.dialog = Some(Dialog::ImportOptions {
            file: file.to_path_buf(),
            lib: lib.map(Path::to_path_buf),
            target,
            form: Box::new(form),
            error,
            new_project: false,
        });
    }

    /// Why an import cannot run now: it writes to the project folder, which a shared session or
    /// a running assistant command owns.
    fn import_refused(&self) -> Option<&'static str> {
        if self.importing.is_some() {
            Some(IMPORT_RUNNING)
        } else if self.zipping.is_some() {
            Some(ZIP_RUNNING)
        } else if self.assistant.busy() {
            // Its turn's undo step would take the import's in with it.
            Some("The assistant is working on the project; import when it is done.")
        } else if self.share.active() {
            Some("Imports are not available in a shared session: leave the session, import, and share again.")
        } else if self.assistant.command_running() {
            Some("The assistant is running a command on the project; import when it is done.")
        } else {
            None
        }
    }

    /// File > Open with the file picked in its file dialog, as [`open_target`] tells (#2054).
    fn open_picked(&mut self, picked: &Path) {
        match open_target(picked) {
            OpenTarget::Project(dir) => {
                let mut prefs = std::mem::take(&mut self.prefs);
                self.open_dir(&dir, &mut prefs);
                self.prefs = prefs;
            }
            OpenTarget::Archive(file) => self.open_archive(&file),
            OpenTarget::Refused(why) => self.dialog = Some(Dialog::Message(why)),
        }
    }

    /// File > Archive project with the zip file asked for with the save dialog `pick` (#2036):
    /// the project as saved goes in, on a worker thread (#2093), and the message says so when
    /// it has unsaved changes.
    fn archive_project(&mut self, pick: PickSave<'_>) {
        let Some(open) = self.open.as_ref() else { return };
        if let Some(why) = self.zip_refused() {
            self.dialog = Some(Dialog::Message(format!("The project was not archived: {why}")));
            return;
        }
        // A command started while the file was being picked: its files are not read now.
        if self.assistant.command_running() {
            self.dialog = Some(Dialog::Message(format!(
                "The project was not archived: {}",
                App::ARCHIVE_WAITS
            )));
            return;
        }
        let name = open
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".to_owned());
        let parent = open
            .dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(prefs::projects_dir);
        let default = parent.join(format!("{name}.zip"));
        let (file, note) = match export_target("Archive project", &default, project_zip::FILTER, pick) {
            Ok(target) => target,
            Err(why) => {
                if let Some(why) = why {
                    self.dialog = Some(Dialog::Message(why));
                }
                return;
            }
        };
        let work = ZipWork::Archive {
            file,
            note,
            unsaved: self.unsaved(),
        };
        let dir = open.dir.clone();
        self.start_zip(work, Some(dir));
    }

    /// File > Unarchive, or Unarchive and open (`and_open`), with the project zip `file`
    /// picked (#2036): it is unpacked into a new folder next to it on a worker thread (#2093),
    /// and then opens (asking about unsaved changes first, as Open does) or is named in a message.
    fn unarchive(&mut self, file: &Path, and_open: bool) {
        if let Some(why) = self.zip_refused() {
            self.dialog = Some(Dialog::Message(format!("Nothing was unarchived: {why}")));
            return;
        }
        let work = ZipWork::Unarchive {
            file: file.to_path_buf(),
            and_open,
        };
        self.start_zip(work, None);
    }

    /// Why Archive project or Unarchive cannot start now: one is running already, or an import is.
    fn zip_refused(&self) -> Option<&'static str> {
        if self.zipping.is_some() {
            Some(ZIP_RUNNING)
        } else if self.importing.is_some() {
            Some(IMPORT_RUNNING)
        } else {
            None
        }
    }

    /// Start `work` on a worker thread (on the project folder `project` for an archive); the
    /// status bar says it runs until [`App::poll_zip`] takes the result in.
    fn start_zip(&mut self, work: ZipWork, project: Option<PathBuf>) {
        applog::info(&format!("{:?} started", work));
        self.zipping = Some(Zipping::start(work, project));
    }

    /// Cancel in the status bar while Archive project or Unarchive runs (#2108).
    fn cancel_zip(&mut self) {
        if let Some(z) = self.zipping.as_ref() {
            applog::info(&format!("{:?} cancelled", z.work));
            z.cancel();
        }
    }

    /// Archive project or Unarchive that runs: take its result in once the worker has ended,
    /// else ask for the next frame to look again.
    fn poll_zip(&mut self, ctx: &egui::Context) {
        let Some(running) = self.zipping.as_ref() else { return };
        let done = match running.done.try_recv() {
            Ok(done) => done,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => match running.work {
                ZipWork::Archive { .. } => ZipDone::Archived(Err("the archive stopped without an answer".into())),
                ZipWork::Unarchive { .. } => ZipDone::Unarchived(Err("the unpacking stopped without an answer".into())),
            },
        };
        let Some(running) = self.zipping.take() else { return };
        self.end_zip(running.work, done);
    }

    /// Show what an ended Archive project or Unarchive did, and open the project unpacked by
    /// Unarchive and open.
    fn end_zip(&mut self, work: ZipWork, done: ZipDone) {
        applog::info(&format!("{:?} ended", work));
        let msg = match (work, done) {
            (ZipWork::Archive { file, note, unsaved }, ZipDone::Archived(r)) => match r {
                Ok(done) => {
                    // Edits made while it ran are not in it either.
                    let unsaved = if unsaved || self.unsaved() {
                        " The changes not saved yet are not in it: save, then archive again to take them in."
                    } else {
                        ""
                    };
                    let links = if done.links.is_empty() {
                        String::new()
                    } else {
                        let list: Vec<String> = done.links.iter().map(|l| l.display().to_string()).collect();
                        format!(" Links are not archived, so these were left out: {}.", list.join(", "))
                    };
                    format!(
                        "{note}Archived the project to {} ({} files).{unsaved}{links}",
                        file.display(),
                        done.files
                    )
                }
                Err(e) => format!("{note}The project was not archived: {e}"),
            },
            (ZipWork::Unarchive { and_open: true, .. }, ZipDone::Unarchived(Ok(dir))) => {
                // Opened once a typed value is entered and no form or editor holds the open
                // project ([`App::poll_unarchived`]).
                self.unarchived = Some(dir);
                return;
            }
            (ZipWork::Unarchive { file, .. }, ZipDone::Unarchived(Ok(dir))) => format!(
                "Unarchived {} into {}. Open it with File > Open.",
                file.display(),
                dir.display()
            ),
            (ZipWork::Unarchive { .. }, ZipDone::Unarchived(Err(e))) => format!("Nothing was unarchived: {e}"),
            (work, done) => format!("{work:?} ended with {done:?}."),
        };
        // A form opened while it ran keeps its edits: the message goes to the status line.
        match &mut self.dialog {
            None => self.dialog = Some(Dialog::Message(msg)),
            Some(Dialog::Message(m)) => {
                m.push('\n');
                m.push_str(&msg);
            }
            Some(_) => self.ed.message = msg,
        }
    }

    /// Open the project Unarchive and open unpacked, once the open project can be left: a
    /// value being typed is entered first (so its change is asked about), and an assistant
    /// turn, an import, an editor or an open dialog are waited for, as for a fetched base project.
    fn poll_unarchived(&mut self, ctx: &egui::Context) {
        if self.unarchived.is_none() {
            return;
        }
        if self.open_project_busy() {
            self.ed.message = "The project is unarchived; it opens once the open project's work is done.".into();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        if ctx.memory(|m| m.focused()).is_some() {
            enter_typed_value(ctx);
            ctx.request_repaint();
            return;
        }
        let Some(dir) = self.unarchived.take() else { return };
        let mut prefs = std::mem::take(&mut self.prefs);
        self.open_dir(&dir, &mut prefs);
        self.prefs = prefs;
    }

    /// Whether something still works on the open project, so another project must not replace
    /// it yet: an assistant turn or command, an import or archive, the symbol, terminal strip
    /// or library editor, or an open dialog (other than the base fetch's progress).
    fn open_project_busy(&self) -> bool {
        self.assistant.busy()
            || self.assistant.command_running()
            || self.importing.is_some()
            || self.zipping.is_some()
            || self.symbol_editor.is_some()
            || self.strip_editor.is_some()
            || self.library_manager.is_some()
            || self.dialog.as_ref().is_some_and(|d| !matches!(d, Dialog::Fetching(_)))
    }

    /// File > Open archive with the file picked (or another tool's project file picked in
    /// File > Open, typed in the Open form, or given on the command line): which import it takes is told from the file ([`imports::archive_kind`]),
    /// then that import's options dialog asks as File > Import does. Nothing is made yet.
    fn open_archive(&mut self, file: &Path) {
        if let Some(why) = self.import_refused() {
            self.dialog = Some(Dialog::Message(why.to_owned()));
            return;
        }
        let kind = match imports::archive_kind(file) {
            Ok(k) => k,
            Err(why) => {
                self.dialog = Some(Dialog::Message(why));
                return;
            }
        };
        self.dialog = Some(Dialog::ImportOptions {
            file: file.to_path_buf(),
            lib: None,
            target: None,
            form: Box::new(imports::Form::for_new_project(kind, file)),
            error: None,
            new_project: true,
        });
    }

    /// Import pressed in File > Open archive's options dialog. Unsaved changes in the open
    /// project are asked about first, as when another project is opened ([`App::open_dir`]).
    fn import_as_new(&mut self, kind: imports::Kind, file: &Path, options: &imports::Options) {
        if let Some(why) = self.import_refused() {
            self.dialog = Some(Dialog::Message(why.to_owned()));
            return;
        }
        if self.held_by_symbol_edits(Leave::Open(PathBuf::new()).not_done()) {
            return;
        }
        if self.unsaved() {
            self.ask_unsaved(Leave::ImportAsNew(Box::new(ImportAsNew {
                kind,
                file: file.to_path_buf(),
                options: options.clone(),
            })));
            return;
        }
        self.make_and_import(kind, file, options);
    }

    /// Make the new project next to `file` ([`imports::new_project_dir`]), open it in place of
    /// the open one and start the import into it. When the import is refused or fails, the
    /// folder is removed again and the project open before is opened again ([`App::drop_made`]).
    fn make_and_import(&mut self, kind: imports::Kind, file: &Path, options: &imports::Options) {
        if let Some(why) = self.import_refused() {
            self.dialog = Some(Dialog::Message(why.to_owned()));
            return;
        }
        // Made here, empty: the folder is ours, and only it is removed again.
        let dir = match prefs::absolute(file).and_then(|f| imports::make_project_dir(&f)) {
            Ok(d) => d,
            Err(e) => {
                self.dialog = Some(Dialog::Message(format!("{} was not opened: {e}", file.display())));
                return;
            }
        };
        let starter = match make_blank_project(&dir) {
            Ok(starter) => starter,
            Err(e) => {
                let msg = format!(
                    "{} was not opened: the project for it could not be made in {}: {e}",
                    file.display(),
                    dir.display()
                );
                self.dialog = Some(Dialog::Message(with_problems(msg, remove_made_dir(&dir))));
                return;
            }
        };
        let before = self.open.as_ref().map(|o| o.dir.clone());
        let made = MadeForImport {
            dir: dir.clone(),
            before: before.clone(),
            starter,
        };
        let mut prefs = std::mem::take(&mut self.prefs);
        self.replace_project(&dir, &mut prefs);
        self.prefs = prefs;
        if self.open.as_ref().map(|o| o.dir.clone()) == before {
            // Not opened: why shows, and the folder goes again.
            let said = self.dialog.take();
            self.fail_made(made, said, file);
            return;
        }
        self.import_from(kind, file, None, None, options);
        match self.importing.as_mut() {
            Some(running) => running.made = Some(made),
            None => {
                let said = self.dialog.take();
                self.fail_made(made, said, file);
            }
        }
    }

    /// A project made for File > Open archive whose import did not start: it goes again
    /// ([`App::drop_made`]) and `said` (why it did not start) shows, with what went wrong
    /// undoing it added.
    fn fail_made(&mut self, made: MadeForImport, said: Option<Dialog>, file: &Path) {
        let problems = self.drop_made(made);
        if problems.is_empty() {
            self.dialog = said;
            return;
        }
        let msg = match said {
            Some(Dialog::Message(m)) => m,
            _ => format!("{} was not opened.", file.display()),
        };
        self.dialog = Some(Dialog::Message(with_problems(msg, problems)));
    }

    /// Remove the project File > Open archive made for an import that did not go through, so
    /// nothing is left next to the file, and open the project that was open before it again
    /// (none: no project is open). Returns what went wrong: why the project before could not
    /// be opened again, why the folder could not be removed. The dialog shown is left as it was.
    fn drop_made(&mut self, made: MadeForImport) -> Vec<String> {
        let mut problems = Vec::new();
        if self.open.as_ref().map(|o| o.dir.clone()) != made.before {
            // Let go of the new project before its folder goes.
            self.open = None;
            self.ed = Editor::default();
            self.ed.layers = self.prefs.layers.clone();
            self.panels.reset();
            if let Some(before) = &made.before {
                let shown = self.dialog.take();
                let mut prefs = std::mem::take(&mut self.prefs);
                self.replace_project(before, &mut prefs);
                self.prefs = prefs;
                if self.open.is_none() {
                    problems.push(match self.dialog.take() {
                        Some(Dialog::Message(m)) => format!("The project open before was not opened again. {m}"),
                        _ => format!("The project open before, {}, was not opened again.", before.display()),
                    });
                }
                self.dialog = shown;
            }
        }
        self.prefs.recent.retain(|r| r != &made.dir);
        self.prefs.save();
        problems.extend(remove_made_dir(&made.dir));
        problems
    }

    /// Start the import of `file` (parts into `lib`) with `options` on a worker thread; [`App::poll_import`]
    /// shows what it says while it runs and takes the result in when it ends. `target` is the
    /// library folder chosen in the parts dialog, declared in the project when it is new.
    fn import_from(
        &mut self,
        kind: imports::Kind,
        file: &Path,
        lib: Option<&Path>,
        target: Option<import_symbols::ImportTarget>,
        options: &imports::Options,
    ) {
        // Checked again here: the typed path form stays open while a session or a command starts.
        if let Some(why) = self.import_refused() {
            self.dialog = Some(Dialog::Message(why.to_owned()));
            return;
        }
        let Some(open) = self.open.as_mut() else { return };
        applog::info(&format!("import {kind:?} {}", file.display()));
        let job = imports::start(open, kind, file, lib, self.ed.page, options);
        // Nothing half done is left: a tool's preview, a wire being drawn.
        self.ed.wire = None;
        self.ed.shape_points.clear();
        self.dialog = None;
        self.importing = Some(Importing {
            job,
            kind,
            file: file.to_path_buf(),
            lib: lib.map(Path::to_path_buf),
            target,
            made: None,
        });
    }

    /// The import that runs: take its result in once the worker has ended (one Undo step, and
    /// the message of what it said), else ask for the next frame to look again.
    fn poll_import(&mut self, ctx: &egui::Context) {
        let Some(running) = self.importing.as_ref() else { return };
        let Some((r, log)) = running.job.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        let Some(running) = self.importing.take() else { return };
        self.end_import(running, r, &log);
    }

    /// Take an ended import's result into the project it was started on.
    fn end_import(&mut self, running: Importing, r: wc_import::run::Res<()>, log: &wc_import::run::Log) {
        let Importing {
            job,
            kind,
            file,
            lib,
            target,
            made,
        } = running;
        // Opening another project is refused while it runs; should it be gone all the same, the
        // result is not taken into another one.
        let Some(open) = self.open.as_mut().filter(|o| o.dir == job.dir) else {
            self.dialog = Some(Dialog::Message(format!(
                "The import of {} ended, but the project it was for ({}) is no longer open: open it again to see what it holds.",
                job.name,
                job.dir.display()
            )));
            return;
        };
        let (done, msg) = job.finish(open, r, log);
        // File > Open archive: a project kept without its starter library says so.
        let starter = made.as_ref().and_then(|m| m.starter.clone());
        // File > Open archive: a project made for an import that failed is not kept.
        if let Some(made) = made.filter(|_| !done) {
            let dir = made.dir.clone();
            let problems = self.drop_made(made);
            let msg = match std::fs::symlink_metadata(&dir) {
                Err(_) => format!("{msg}\n\nThe project made for it was removed again."),
                Ok(_) => msg,
            };
            let msg = with_problems(msg, problems);
            applog::info(&format!("import {kind:?} {} ended", file.display()));
            self.dialog = Some(Dialog::Message(msg));
            return;
        }
        // The project's own folder is listed first once parts are in it, as for symbols; so is
        // a new folder chosen outside the library list.
        let source = match (target, lib.as_deref()) {
            (Some(t), _) => t.declare,
            (None, Some(l)) if kind.needs_library() || kind == imports::Kind::Archive => {
                new_folder_source(&open.dir, l, &open.project.meta.libraries)
            }
            (None, _) => None,
        };
        // An archive may hold no symbol library or parts list: its folder is listed only once
        // something was written there, also when the folder was there before. An archive that
        // failed on a later entry has still written what came before: the folder is listed then
        // too, so its parts are not left where the project does not look.
        let written = job.wrote_to_library();
        if (done || kind == imports::Kind::Archive)
            && written
            && let Some(source) = source
        {
            open.checkpoint();
            open.project.meta.libraries.insert(0, source);
            open.dirty = true;
            open.refresh_library();
        }
        applog::info(&format!("import {kind:?} {} ended", file.display()));
        self.prune_selection();
        self.dialog = Some(Dialog::Message(with_problems(msg, starter)));
    }

    /// While an import runs: a window with what it has said so far, over the editor, which
    /// takes no clicks until the import is done. The window takes the clicks for everything
    /// under it, so the view controls that still work ([`IMPORT_VIEW_CONTROLS`]) and the layer
    /// list are shown in it.
    fn import_window(&mut self, ctx: &egui::Context) {
        let Some(running) = self.importing.as_ref() else { return };
        let lines = running.job.lines();
        let name = running.job.name.clone();
        let mut actions = Vec::new();
        let mut layers_changed = false;
        egui::Modal::new(egui::Id::new("importing")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.strong(format!("Importing {name}…"));
            });
            ui.label("The project can be edited again when the import is done.");
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if lines.is_empty() {
                        ui.weak("Reading the file…");
                    }
                    for line in &lines {
                        ui.label(RichText::new(line).monospace());
                    }
                });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.weak("View:");
                for a in IMPORT_VIEW_CONTROLS {
                    let info = a.info();
                    let on = import_view_control_on(*a, &self.prefs, self.show_layers);
                    if ui
                        .selectable_label(on, info.label)
                        .on_hover_text(chrome::tip_hint(ui.ctx().os(), info.tip))
                        .clicked()
                    {
                        actions.push(*a);
                    }
                }
            });
            if self.show_layers {
                ui.separator();
                layers_changed = self.prefs.layers.ui(ui);
            }
        });
        if layers_changed {
            self.layers_changed();
        }
        for a in actions {
            self.run(a);
        }
    }

    /// Closing the window would stop the import half way through writing the project folder:
    /// while one runs, a close that was asked for is called off.
    /// The same holds for an archive being written or unpacked (#2093): it would be left half
    /// done.
    fn hold_close_while_importing(&mut self, ctx: &egui::Context) {
        let why = if self.importing.is_some() {
            IMPORT_RUNNING
        } else if self.zipping.is_some() {
            ZIP_RUNNING
        } else {
            return;
        };
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ed.message = format!("The window was not closed: {why}");
        }
    }

    /// Closing the window would drop the open project's unsaved changes: a close the person
    /// asked for is called off, and they are asked whether to save them first (#1019). Asked
    /// while a field has the keyboard, the close waits a frame so the value typed there is
    /// entered first and counts as a change ([`App::close_or_ask`]).
    fn ask_before_closing(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.importing.is_some() || self.zipping.is_some() {
            // Called off by `hold_close_while_importing`: a later close asks again.
            self.closing = Closing::No;
            return;
        }
        match self.closing {
            Closing::Going => return,
            Closing::WaitsForTyped => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                return;
            }
            Closing::No | Closing::Go => {}
        }
        if self.held_by_symbol_edits(Leave::Close.not_done()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = Closing::No;
            return;
        }
        let Some(open) = self.open.as_ref() else { return };
        if ctx.memory(|m| m.focused()).is_some() || self.float_typing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = Closing::WaitsForTyped;
            ctx.request_repaint();
        } else if open.dirty || panels::black_box_draft_pending(open, &self.panels, &self.ed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ask_unsaved(Leave::Close);
        } else if self.dialog_holds_work() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = Closing::No;
            self.ed.message = DIALOG_HOLDS_CLOSE.into();
        }
    }

    /// Whether the open dialog holds work of its own not applied yet (Project properties with
    /// a name typed, say): closing the window or asking about unsaved changes waits until it
    /// is finished or closed.
    fn dialog_holds_work(&self) -> bool {
        self.dialog.as_ref().is_some_and(|d| {
            !matches!(
                d,
                Dialog::Message(_)
                    | Dialog::Unsaved(_)
                    | Dialog::OpenPath(..)
                    | Dialog::Report { .. }
                    | Dialog::Fetching(_)
                    | Dialog::Printing
                    | Dialog::ProjectPreview { .. }
            )
        })
    }

    /// The frame after a close waited for a typed value, once the panels entered it: ask about
    /// unsaved changes, or close.
    fn close_or_ask(&mut self) {
        if self.held_by_symbol_edits(Leave::Close.not_done()) {
            self.closing = Closing::No;
        } else if self.unsaved() {
            self.closing = Closing::No;
            self.ask_unsaved(Leave::Close);
        } else if self.dialog_holds_work() {
            self.closing = Closing::No;
            self.ed.message = DIALOG_HOLDS_CLOSE.into();
        } else {
            self.closing = Closing::Go;
        }
    }

    /// True, with a message saying why `what` stops, while the symbol editor holds changes not
    /// saved to the library: leaving the project closes the editor, which would drop them
    /// unasked. They are saved, or the editor closed, first.
    fn held_by_symbol_edits(&mut self, what: &str) -> bool {
        let Some(ed) = self.symbol_editor.as_mut().filter(|e| e.unsaved()) else {
            return false;
        };
        ed.message =
            "This symbol has unsaved changes: save it to the library, or close the editor to drop them.".into();
        self.ed.message = format!(
            "{what}: the symbol editor has unsaved changes. Save the symbol to the library, or close the symbol editor, first."
        );
        true
    }

    /// Ask whether to save the open project's unsaved changes before `leave` drops them. Not
    /// over a dialog that holds work of its own: that is finished or closed first.
    fn ask_unsaved(&mut self, leave: Leave) {
        let what = leave.not_done();
        // The project preview holds no work: it waits behind the question, and comes back.
        if matches!(self.dialog, Some(Dialog::ProjectPreview { .. })) {
            self.preview_behind = self.dialog.take();
        }
        if self.dialog.as_ref().is_some_and(|d| {
            // "Printing…" holds no work: the print's answer goes to the status line then.
            !matches!(
                d,
                Dialog::Message(_) | Dialog::Unsaved(_) | Dialog::OpenPath(..) | Dialog::Printing
            )
        }) {
            self.ed.message =
                format!("{what}: the open project has unsaved changes. Finish or close the open dialog first.");
            return;
        }
        self.ed.message = format!("{what}: the open project has unsaved changes.");
        // What waits for a new project is not for something else asked for in its place.
        if self
            .after_open
            .as_ref()
            .is_some_and(|(d, _)| leave != Leave::Open(d.clone()))
        {
            self.after_open = None;
        }
        self.dialog = Some(Dialog::Unsaved(leave));
    }

    /// Don't save: carry out what was asked, dropping the unsaved changes.
    fn leave(&mut self, leave: Leave) {
        // Symbol edits made while the question was open are not dropped with the project.
        if self.held_by_symbol_edits(leave.not_done()) {
            self.after_open = None;
            return;
        }
        match leave {
            Leave::Open(dir) => {
                let mut prefs = std::mem::take(&mut self.prefs);
                self.replace_project(&dir, &mut prefs);
                self.prefs = prefs;
            }
            Leave::ImportAsNew(a) => self.make_and_import(a.kind, &a.file, &a.options),
            Leave::Close => self.closing = Closing::Go,
            Leave::CloseProject => self.close_project(),
        }
    }

    /// Why Close project cannot be done now, or `None`.
    fn close_project_refused(&self) -> Option<&'static str> {
        if self.open.is_none() {
            Some("No project is open.")
        } else if self.share.active() {
            Some("Close project is not available in a shared session: stop sharing (or leave) first.")
        } else if self.assistant.command_running() {
            Some("Close project waits until the assistant's command has finished.")
        } else {
            None
        }
    }

    /// File > Close project: with unsaved changes the person is asked first whether to save
    /// them (#1019); without, or once answered, the project closes and the start screen shows.
    fn ask_close_project(&mut self) {
        if let Some(why) = self.close_project_refused() {
            self.ed.message = why.into();
            return;
        }
        if self.held_by_symbol_edits(Leave::CloseProject.not_done()) {
            return;
        }
        if self.unsaved() {
            self.ask_unsaved(Leave::CloseProject);
        } else if !self.held_by_dialog(Leave::CloseProject.not_done()) {
            self.close_project();
        }
    }

    /// True, with a message saying why `what` stops, while the open dialog holds work of its
    /// own not applied yet ([`App::dialog_holds_work`]): leaving the project would drop it with
    /// the dialog. As the window's close button ([`App::close_or_ask`]), for a project with
    /// nothing unsaved too.
    fn held_by_dialog(&mut self, what: &str) -> bool {
        if !self.dialog_holds_work() {
            return false;
        }
        self.ed.message = format!("{what}: finish or close the open dialog first.");
        true
    }

    /// Close the open project, dropping it as it is, and show the start screen. Everything
    /// that belongs to it goes with it: its dialogs, the editor state, the find and terminal
    /// strip windows and a save waiting for a typed value.
    fn close_project(&mut self) {
        if let Some(why) = self.close_project_refused() {
            self.ed.message = why.into();
            return;
        }
        let Some(closed) = self.open.take() else { return };
        if self.dialog.as_ref().is_some_and(bound_to_project) {
            self.dialog = None;
        }
        self.ed = Editor::default();
        // The fresh editor keeps the user's hidden and locked layers.
        self.ed.layers = self.prefs.layers.clone();
        self.after_typed.clear();
        self.after_open = None;
        self.panels.reset();
        self.find = None;
        self.strip_editor = None;
        self.library_manager = None;
        self.ed.message = format!("Closed {}", closed.dir.display());
    }

    /// Save, then carry out what was asked. When the save does not go through, or a black box
    /// form's change it applies first is refused (its reason shows, and the form keeps the
    /// change), the project stays open as it is.
    fn save_and_leave(&mut self, leave: Leave) {
        self.carry_out(Action::Save);
        // While an assistant command runs, Save waits (`SAVE_WAITS`): nothing was saved.
        if self.assistant.command_running() || self.unsaved() {
            // Nothing opens: what waited for the project asked for no longer applies.
            self.after_open = None;
            return;
        }
        self.leave(leave);
    }

    /// Whether the open project has changes that closing it would drop: unsaved changes, or a
    /// black box form changed and not applied (or refused) (#1024).
    fn unsaved(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| o.dirty || panels::black_box_draft_pending(o, &self.panels, &self.ed))
    }

    /// Carry out the page move the Pages panel asked for (a dropped page, or Move to folder), as
    /// Page up / Page down do: one undo step, and the moved page stays shown when it was.
    fn apply_page_drop(&mut self) {
        let Some(d) = self.ed.page_drop.take() else {
            return;
        };
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let shown = open.project.pages.get(self.ed.page).map(|p| p.id.clone());
        match open.place_page(d.page, d.to, d.folder.as_ref().map(|f| f.as_deref())) {
            Ok(_) => {
                if let Some(i) = shown.and_then(|id| open.project.pages.iter().position(|p| p.id == id)) {
                    self.ed.page = i;
                }
            }
            Err(e) => self.ed.message = format!("The page was not moved: {e}"),
        }
    }

    /// Carry out an action. A picker it asks for waits until the frame's actions have run; while
    /// one waits, another is not taken (the first stays and the action says so).
    fn run(&mut self, a: Action) {
        // Save as would apply the black box form before its picker is refused: refused here
        // first, so a refused Save as changes nothing (#1019). Insert > Picture opens its picker
        // at once, so it would not wait behind the one waiting either (#2104).
        if matches!(a, Action::SaveAs | Action::InsertPicture) && self.pending.is_some() {
            self.ed.message = format!(
                "{} was not done: another file dialog is waiting to open; try again after it.",
                a.info().label
            );
            return;
        }
        let earlier = self.pending.take();
        if a == Action::Check {
            // Check project shows a check run now, which the live check must not replace.
            self.check_follows_live = false;
        }
        self.carry_out(a);
        // The turn for the symbol on the pointer belongs to the place tool: an action that
        // leaves it sets the turn back, also before the canvas is next drawn.
        if self.ed.tool != Tool::Place {
            self.ed.reset_place_turn();
        }
        match (earlier, self.pending.is_some()) {
            (Some(e), true) => {
                self.pending = Some(e);
                self.ed.message = format!(
                    "{} was not done: another file dialog is waiting to open; try again after it.",
                    a.info().label
                );
            }
            (Some(e), false) => self.pending = Some(e),
            (None, true) => self.pending_for = self.open.as_ref().map(|o| o.dir.clone()),
            (None, false) => {}
        }
    }

    /// Run the command picked in the canvas right-click menu, if any, as its toolbar button
    /// would be (so a page someone else holds refuses it the same way).
    fn run_menu_action(&mut self) {
        if let Some(a) = self.ed.menu_action.take() {
            self.run(a);
        }
    }

    /// Show the picker that waits, if it is still for the project open now.
    fn ask_pending(&mut self) {
        // A picker asked for before the import started waits until it is done.
        if self.importing.is_some() {
            return;
        }
        let Some(p) = self.pending.take() else { return };
        let asked_for = self.pending_for.take();
        let now = self.open.as_ref().map(|o| o.dir.clone());
        if !pending_applies(&p, asked_for.as_deref(), now.as_deref()) {
            self.ed.message = "The file dialog was not shown: another project was opened before it could.".into();
            return;
        }
        self.ask(p);
    }

    /// Queue the picker `p` from a dialog, for the project open now, as [`App::run`] does for an
    /// action; a picker already waiting stays and this one is not taken.
    fn queue(&mut self, p: Pending) {
        let dir = self.open.as_ref().map(|o| o.dir.clone());
        if !queue_pending(&mut self.pending, &mut self.pending_for, p, dir) {
            self.ed.message = "Not done: another file dialog is waiting to open; try again after it.".into();
        }
    }

    fn carry_out(&mut self, a: Action) {
        let page = self.ed.page;
        applog::info(&format!("command {a:?}"));
        // The import owns the project folder until its result is taken in.
        if self.importing.is_some() && !allowed_while_importing(a) {
            self.ed.message = format!("{} was not done: {IMPORT_RUNNING}", a.info().label);
            return;
        }
        // Archive project or Unarchive reads or writes project folders until it ends (#2093).
        if self.zipping.is_some() && waits_for_zip(a) {
            self.ed.message = format!("{} was not done: {ZIP_RUNNING}", a.info().label);
            return;
        }
        if let Some(name) = self.open.as_ref().and_then(|o| held_for(a, &self.ed, &o.project)) {
            self.ed.message = format!("{name} has this page open; it is read-only here until they leave it.");
            return;
        }
        // The keys are held back while the symbol editor is open; the menu, toolbar and
        // assistant are too, so the schematic does not change or get selected under the editor.
        if held_by_symbol_editor(a) && self.symbol_editor.is_some() {
            self.ed.message = symbol_editor_refusal(a.info().label);
            return;
        }
        if a == Action::ReportProblem {
            self.dialog = Some(Dialog::Report {
                log: applog::tail(REPORT_LOG_BYTES),
                include: false,
            });
            return;
        }
        let kind = match a {
            Action::RequestFunction => Some(feedback::Kind::Function),
            Action::ReportMissing => Some(feedback::Kind::Missing),
            _ => None,
        };
        if let Some(kind) = kind {
            self.open_url
                .push(feedback::form_url(kind, &feedback::Request::default()));
            self.ed.message = "Opened the form on GitHub in your browser; what you send goes on the todo list.".into();
            return;
        }
        match a {
            Action::ShareSession => {
                self.share.show_share();
                return;
            }
            Action::Find => {
                if self.open.is_some() {
                    match self.find.as_mut() {
                        // Already open: Ctrl+F again takes you back to its Find field.
                        Some(find) => find.focus_query = true,
                        None => self.find = Some(Default::default()),
                    }
                }
                return;
            }
            Action::TerminalStrips => {
                if let Some(o) = self.open.as_ref() {
                    self.strip_editor
                        .get_or_insert_with(|| strip_editor::StripEditor::for_project(o));
                }
                return;
            }
            Action::JoinSession => {
                self.share.show_join();
                return;
            }
            Action::LibraryManager => {
                if let Some(o) = self.open.as_ref() {
                    self.library_manager
                        .get_or_insert_with(|| library_manager::LibraryManager::for_project(o));
                }
                return;
            }
            _ => {}
        }
        // Each would replace or close the project, and with it the symbol editor: stopped
        // before a picker or form is shown for it.
        if matches!(
            a,
            Action::Open | Action::OpenArchive | Action::UnarchiveOpen | Action::NewProject
        ) && self.held_by_symbol_edits(&format!("{} was not done", a.info().label))
        {
            return;
        }
        match a {
            Action::Open => self.pending = Some(Pending::Open),
            Action::OpenArchive => self.pending = Some(Pending::OpenArchive),
            Action::Unarchive => self.pending = Some(Pending::Unarchive(false)),
            Action::UnarchiveOpen => self.pending = Some(Pending::Unarchive(true)),
            // An assistant command writes the project folder: an archive taken meanwhile could
            // hold half of its change, so it waits as Save does.
            Action::ArchiveProject if self.assistant.command_running() => {
                self.ed.message = App::ARCHIVE_WAITS.into();
            }
            Action::ArchiveProject if self.open.is_some() => self.pending = Some(Pending::ArchiveProject),
            Action::CloseProject => self.ask_close_project(),
            // As the window's close button: asks about unsaved changes first.
            Action::Exit => self.close_or_ask(),
            Action::ProjectManager => {
                if self.project_manager.is_none() {
                    self.project_manager = Some(Default::default());
                }
            }
            Action::OpenRecent => {
                self.ed.message =
                    "Pick a recent project under File > Recent projects, in the ribbon's list or on the start screen."
                        .into();
            }
            Action::NewProject => {
                let location = self
                    .open
                    .as_ref()
                    .and_then(|o| o.dir.parent())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(prefs::projects_dir);
                // A default location that cannot be shown as text is not guessed at: the field
                // starts empty (Create stays off) and says why.
                let mut field = prefs::FolderField::default();
                let error = field.pick(location).err();
                self.dialog = Some(Dialog::NewProject {
                    location: field,
                    name: String::new(),
                    base: String::new(),
                    error,
                });
            }
            Action::ToggleChrome => {
                self.prefs.chrome = match self.prefs.chrome {
                    Chrome::Classic => Chrome::Ribbon,
                    Chrome::Ribbon => Chrome::Classic,
                };
                self.prefs.save();
            }
            Action::ToggleTheme => {
                self.prefs.theme = match self.prefs.theme {
                    theme::Mode::Light => theme::Mode::Dark,
                    theme::Mode::Dark => theme::Mode::Light,
                };
                self.prefs.save();
            }
            Action::ToggleGrid => {
                self.prefs.show_grid = !self.prefs.show_grid;
                self.prefs.save();
            }
            Action::ToggleSnap => {
                self.prefs.snap_on = !self.prefs.snap_on;
                self.prefs.save();
                self.ed.message = if self.prefs.snap_on {
                    format!("Snap is on: clicks and drags snap to {} mm.", self.prefs.snap)
                } else {
                    "Snap is off: clicks and drags land where the pointer is.".into()
                };
            }
            Action::ToggleOrtho => {
                self.prefs.ortho = !self.prefs.ortho;
                self.prefs.save();
                self.ed.message = if self.prefs.ortho {
                    "Orthomode is on: lines and other graphics go horizontal or vertical.".into()
                } else {
                    "Orthomode is off: lines and other graphics go at any angle.".into()
                };
            }
            Action::ToggleObjectSnap => {
                self.prefs.osnap = !self.prefs.osnap;
                self.prefs.save();
                self.ed.message = if self.prefs.osnap {
                    "Object snap is on: drawing clicks catch pins and graphic points nearby.".into()
                } else {
                    "Object snap is off: drawing clicks follow the grid only.".into()
                };
            }
            Action::ToggleLineWeights => {
                self.prefs.line_weights = !self.prefs.line_weights;
                self.prefs.save();
                self.ed.message = if self.prefs.line_weights {
                    "Line weights are shown on the canvas.".into()
                } else {
                    "Line weights are hidden: every line is drawn thin on the canvas (exports are not changed).".into()
                };
            }
            Action::Parameters => {
                self.dialog = Some(Dialog::Parameters {
                    snap: self.prefs.snap,
                    grid: self.prefs.grid,
                    osnap: self.prefs.object_snap(),
                });
            }
            Action::PageSetup => self.dialog = Some(Dialog::PageSetup(self.prefs.page_setup)),
            Action::PrintSetup => self.open_print_setup(print::printers),
            Action::Layers => self.set_layers_open(!self.show_layers),
            Action::ToggleAutoWire => {
                self.prefs.auto_wire = !self.prefs.auto_wire;
                self.prefs.save();
                self.ed.message = if self.prefs.auto_wire {
                    "Auto-wiring is on: pins that line up get a wire (hold Alt to skip once).".into()
                } else {
                    "Auto-wiring is off.".into()
                };
            }
            Action::LiveCheck => {
                self.prefs.live_check = !self.prefs.live_check;
                self.prefs.save();
                self.ed.message = if self.prefs.live_check {
                    "Checking while drawing: problems are marked on the canvas shortly after each edit.".into()
                } else {
                    "Checking while drawing is off; Check (Ctrl+E) still checks the whole project.".into()
                };
            }
            Action::Assistant => {
                self.prefs.show_assistant = !self.prefs.show_assistant;
                self.prefs.save();
            }
            Action::PanePages
            | Action::PanePanels
            | Action::PaneDevices
            | Action::PaneSymbols
            | Action::PaneProperties
            | Action::PaneComments => {
                if let Some(p) = dock_pane(a) {
                    let shown = !self.prefs.dock.pane(p).shown;
                    self.set_pane_shown(p, shown);
                }
            }
            Action::SavePanelLayout => {
                self.prefs.saved_layout = Some(self.prefs.panel_layout());
                self.prefs.save();
                self.ed.message = "Panel layout saved: Restore panel layout brings it back.".into();
            }
            Action::RestorePanelLayout => match self.prefs.saved_layout {
                Some(l) => {
                    self.apply_panel_layout(l);
                    self.ed.message = "The saved panel layout is back.".into();
                }
                None => {
                    self.ed.message = "No panel layout is saved yet: Save panel layout keeps the one shown.".into();
                }
            },
            Action::ResetPanelLayout => {
                self.apply_panel_layout(dock::PanelLayout::default());
                self.ed.message = "The panels are back in the built-in layout.".into();
            }
            Action::Select => {
                self.ed.set_tool(Tool::Select);
                self.ed.wire = None;
                self.ed.shape_points.clear();
            }
            Action::PlaceSymbol => {
                self.ed.set_tool(Tool::Place);
                self.ed.wire = None;
                self.ed.shape_points.clear();
            }
            Action::DrawWire => {
                self.ed.set_tool(Tool::Wire);
                self.ed.shape_points.clear();
            }
            Action::BlackBoxTool => {
                self.ed.set_tool(Tool::BlackBox);
                self.ed.wire = None;
                self.ed.shape_points.clear();
                self.ed.black_box = None;
                self.ed.message = black_box_tool::hint(None).into();
            }
            Action::TextTool
            | Action::LineTool
            | Action::RectTool
            | Action::CircleTool
            | Action::ArcTool
            | Action::PolylineTool
            | Action::DimensionTool
            | Action::CloudTool
            | Action::RevisionTableTool
            | Action::CommentTool => {
                self.ed.set_tool(match a {
                    Action::TextTool => Tool::Text,
                    Action::CommentTool => Tool::Comment,
                    Action::LineTool => Tool::Line,
                    Action::CircleTool => Tool::Circle,
                    Action::ArcTool => Tool::Arc,
                    Action::PolylineTool => Tool::Polyline,
                    Action::DimensionTool => Tool::Dimension,
                    Action::CloudTool => Tool::Cloud,
                    Action::RevisionTableTool => Tool::RevisionTable,
                    _ => Tool::Rect,
                });
                self.ed.wire = None;
                self.ed.shape_points.clear();
                self.ed.message = match a {
                    Action::TextTool => "Click where the text goes.",
                    Action::CommentTool => "Click where the comment goes.",
                    Action::CircleTool => "Click the centre of the circle.",
                    Action::ArcTool => "Click the centre of the arc.",
                    Action::DimensionTool => "Click the first point to measure from.",
                    Action::CloudTool => "Click one corner of the area the cloud goes around.",
                    Action::RevisionTableTool => "Click where the revision table's top-left corner goes.",
                    _ => "Click the first point.",
                }
                .into();
            }
            Action::ZoomIn => self.zoom(1.25),
            Action::ZoomOut => self.zoom(0.8),
            Action::ZoomFit => self.ed.view.fit = true,
            Action::ZoomArea | Action::PanTool => {
                let (vt, hint) = if a == Action::ZoomArea {
                    (
                        canvas::ViewTool::ZoomArea,
                        "Drag a rectangle round the part to show (Esc cancels).",
                    )
                } else {
                    (canvas::ViewTool::Pan, "Drag to move the view; Esc ends panning.")
                };
                self.ed.view_tool = Some(vt);
                self.ed.zoom_area = None;
                self.ed.message = hint.into();
            }
            // Undoing in a shared session takes back only this person's own change: the whole
            // project is not swapped, so other people's work stays.
            Action::Undo | Action::Redo if self.share.active() => {
                // The host's undo writes the project folder, and a guest's sync would send a
                // command's half-written work: neither while a command owns the files.
                if self.assistant.command_running() {
                    self.ed.message = "Undo and Redo wait until the assistant's command has finished.".into();
                    return;
                }
                // Changes not synced yet (an assistant's, made with no frame in between) go into
                // the session's history first, so Undo takes back the latest one.
                self.sync_session_now(false);
                // A panel device drag going on ends here: Escape must not put back a start
                // position the history no longer has.
                self.ed.panel_drag = None;
                let r = if a == Action::Undo {
                    self.share.undo()
                } else {
                    self.share.redo()
                };
                // The host's refusal comes back in the session's notes, which the status line
                // shows; one made here is shown now.
                if let Err(e) = r {
                    self.ed.message = e;
                }
                self.ed.selection.clear();
                // A wire being drawn may start on a pin the undo took away.
                self.ed.wire = None;
                return;
            }
            _ => {}
        }
        let Some(open) = self.open.as_mut() else { return };
        // A black box form changed and not applied yet is applied before the project is saved.
        // Why it was refused, or what to check after it went in, stays in the message the save
        // leaves.
        // Not for a Save as that is refused in a shared session: a refused save changes nothing.
        let refused =
            if saves_project(a) && !self.assistant.command_running() && !(a == Action::SaveAs && self.share.active()) {
                match panels::apply_black_box_draft(open, &mut self.ed, &mut self.panels) {
                    Ok(note) => note,
                    Err(r) => Some(r),
                }
            } else {
                None
            };
        if let Some(r) = &refused {
            self.ed.message = r.clone();
        }
        match a {
            Action::Save if self.assistant.command_running() => {
                self.ed.message = App::SAVE_WAITS.into();
            }
            Action::Save => match open.save() {
                Ok(n) => {
                    self.ed.message = match &refused {
                        Some(r) => format!("{} {r}", state::saved_message(n)),
                        None => state::saved_message(n),
                    }
                }
                // A file changed outside that Save would write over asks first (#662).
                Err(e) => {
                    // Only when that is what stopped this save: another error is shown as it is.
                    self.dialog = Some(match open.changed_outside() {
                        Some(path) if e.contains(state::Open::CHANGED_OUTSIDE) => Dialog::ChangedOutside(path),
                        _ => Dialog::Message(format!("Saving failed:\n{e}")),
                    });
                }
            },
            Action::SaveAs if self.share.active() => {
                self.ed.message = "Save as is not available in a shared session: it would end the session. \
                                   Stop sharing (or leave) first."
                    .into();
            }
            Action::SaveAs if self.assistant.command_running() => {
                self.ed.message = App::SAVE_WAITS.into();
            }
            Action::SaveAs => self.pending = Some(Pending::SaveAs),
            // An assistant command writes the project folder: a template taken meanwhile could
            // hold half of its change.
            Action::SaveAsTemplate if self.assistant.command_running() => {
                self.ed.message = App::TEMPLATE_WAITS.into();
            }
            Action::SaveAsTemplate => {
                self.dialog = Some(Dialog::SaveTemplate {
                    name: open.project.meta.name.clone(),
                    error: None,
                });
            }
            Action::Undo | Action::Redo => {
                let before = panel_pick_before(&self.ed, &open.project);
                let shown = open.project.pages.get(page).map(|p| p.id.clone());
                // As in a shared session: a panel device drag going on ends here.
                self.ed.panel_drag = None;
                let done = if a == Action::Undo { open.undo() } else { open.redo() };
                if done {
                    // The step may have moved the shown page in the list (a page moved up or
                    // renumbered): keep showing it, or a page that is there when it went.
                    let pages = &open.project.pages;
                    self.ed.page = shown
                        .and_then(|id| pages.iter().position(|p| p.id == id))
                        .unwrap_or_else(|| page.min(pages.len().saturating_sub(1)));
                    self.ed.selection.clear();
                    // A wire being drawn may start on a pin the undo took away.
                    self.ed.wire = None;
                    // The whole project is swapped: show the same panel and pick the same item.
                    if let Some((id, pick)) = &before {
                        follow_panel_pick(&mut self.ed, &open.project, id, pick.as_ref());
                    }
                    if let Some(w) = open.take_step_warning() {
                        self.ed.message = format!("Done, but {w}.");
                    }
                } else if let Some(e) = open.take_undo_error() {
                    self.dialog = Some(Dialog::Message(format!("Undo or redo was not done:\n{e}")));
                }
            }
            // Before the panel's own Delete: a panel device being dragged stays too.
            Action::Delete | Action::Cut if self.ed.dragging() => {
                // A delete would change the drag's history under it, and Escape could no
                // longer take the move back (#863).
                self.ed.message = "Let go of the move first, then delete.".into();
            }
            Action::Delete if self.ed.panel.is_some() => {
                if let (Some(pi), Some(item)) = (self.ed.panel, self.ed.panel_pick.take()) {
                    open.delete_panel_item(pi, item);
                }
            }
            Action::NewPanel => {
                add_panel(open, &mut self.ed, |id, n| {
                    wc_core::panel::Panel::with_rails(id, format!("Panel {n}"), 600.0, 800.0)
                });
                self.ed.message = "New panel layout. Page menu → Arrange devices puts the devices on its rails.".into();
            }
            Action::NewDoorPanel => {
                add_panel(open, &mut self.ed, |id, n| {
                    wc_core::panel::Panel::door(id, format!("Door {n}"), 600.0, 800.0)
                });
                self.ed.message =
                    "New door layout. Page menu → Arrange devices puts the door-mounted devices on it.".into();
            }
            Action::ArrangePanel => {
                if let Some(pi) = self.ed.panel
                    && pi < open.project.panels.len()
                {
                    open.checkpoint();
                    // Arranged on a copy, so the project still has its other layouts and a
                    // device on one of them is left off.
                    let mut done = wc_core::panel::Arranged::default();
                    let (mut door, mut size) = (false, wc_core::panel::DEFAULT_SIZE);
                    if let Some(mut panel) = open.project.panels.get(pi).cloned() {
                        (door, size) = (panel.door, panel.default_size());
                        let reserve = open.project.meta.rail_reserve();
                        done =
                            wc_core::panel::arrange_with_reserve(&mut panel, &open.project, &open.parts, None, reserve);
                        if let Some(slot) = open.project.panels.get_mut(pi) {
                            *slot = panel;
                        }
                    }
                    let mut m = format!(
                        "Placed {} device(s) {}.",
                        done.placed.len(),
                        if door { "on the door" } else { "on the rails" }
                    );
                    if !done.estimated.is_empty() {
                        m.push_str(&format!(
                            "\n\nNo Width/Height on the part, drawn {} x {} mm:\n{}",
                            size.0,
                            size.1,
                            done.estimated.join(", ")
                        ));
                    }
                    if !done.did_not_fit.is_empty() {
                        m.push_str(&format!(
                            "\n\nNo room left {} for:\n{}",
                            if door { "on the door" } else { "on the rails" },
                            done.did_not_fit.join(", ")
                        ));
                    }
                    if !done.on_other_plates.is_empty() {
                        m.push_str(&format!(
                            "\n\nAlready on another panel layout, left off:\n{}",
                            done.on_other_plates.join(", ")
                        ));
                    }
                    self.dialog = Some(Dialog::Message(m));
                }
            }
            Action::CopyPanel => {
                if let Some(from) = self.ed.panel.and_then(|pi| open.project.panels.get(pi)).cloned() {
                    add_panel(open, &mut self.ed, |id, _| {
                        from.copy_as(id, format!("{} (copy)", from.name))
                    });
                    self.ed.message = format!(
                        "Copied {} without its devices. Page menu → Arrange devices puts devices on its rails.",
                        from.name
                    );
                }
            }
            Action::DeletePanel => {
                if let Some(pi) = self.ed.panel.take()
                    && pi < open.project.panels.len()
                {
                    open.checkpoint();
                    open.project.panels.remove(pi);
                    self.ed.panel_pick = None;
                    self.ed.view.fit = true;
                }
            }
            Action::Delete => {
                let sel = std::mem::take(&mut self.ed.selection);
                open.delete_many(page, &sel);
            }
            // As Delete: a turn would end the drag under the pointer, and Escape could no
            // longer put the device back as it was (#1257).
            Action::Rotate if self.ed.panel.is_some() && self.ed.panel_drag.is_some() => {
                self.ed.message = "Let go of the move first, then turn the device.".into();
            }
            Action::Rotate if self.ed.panel.is_some() => {
                if let (Some(pi), Some(item)) = (self.ed.panel, self.ed.panel_pick)
                    && !open.rotate_panel_device(pi, item)
                {
                    self.ed.message = "Turned, the device would not fit on the plate.".into();
                }
            }
            Action::Rotate | Action::Mirror if self.ed.tool == Tool::Place && self.ed.panel.is_none() => {
                canvas::turn_place(&mut self.ed, a == Action::Mirror);
            }
            Action::Rotate => open.rotate_many(page, &self.ed.selection),
            Action::Mirror => open.mirror_many(page, &self.ed.selection),
            // From the keyboard too: the schematic page is hidden behind the panel (#824).
            Action::SelectAll | Action::Copy | Action::Cut | Action::Paste if self.ed.panel.is_some() => {
                self.ed.message = format!(
                    "{} works on schematic pages: close the panel layout first.",
                    a.info().label
                );
            }
            Action::SelectAll => {
                self.ed.set_tool(Tool::Select);
                self.ed.selection = self.prefs.layers.keep(open.select_all(page));
            }
            Action::Copy | Action::Cut => {
                let clip = open.copy(page, &self.ed.selection);
                if clip.is_empty() && only_uncopied(&self.ed.selection) {
                    self.ed.message = format!("{} was not done: {NOT_COPIED}", a.info().label);
                } else if !clip.is_empty() {
                    let n = clip.count();
                    self.copied_text = Some(clip.summary());
                    let copied_wires: std::collections::BTreeSet<String> =
                        clip.wires.iter().map(|w| w.id.clone()).collect();
                    self.clipboard = clip;
                    if a == Action::Cut {
                        // Revision clouds, the revision table and wires the copy left out (an
                        // end on a missing symbol or pin) are not copied: they stay, selected,
                        // rather than go without a way back by Paste.
                        let (kept, sel): (Vec<_>, Vec<_>) = std::mem::take(&mut self.ed.selection)
                            .into_iter()
                            .partition(|s| match s {
                                Selection::Cloud(_) | Selection::RevisionTable => true,
                                Selection::Wire(id) => !copied_wires.contains(id),
                                _ => false,
                            });
                        open.delete_many(page, &sel);
                        self.ed.selection = kept;
                        self.ed.message = format!("Cut {n}.");
                    } else {
                        self.ed.message = format!("Copied {n}.");
                    }
                }
            }
            // Like the drawing tools, a copy with drawings or texts is not pasted while their
            // layer is hidden or locked: they could not be seen or picked afterwards.
            Action::Paste
                if !self.clipboard.graphics.is_empty()
                    && self.prefs.layers.refusal(layers::Layer::Drawings).is_some() =>
            {
                self.ed.message = self.prefs.layers.refusal(layers::Layer::Drawings).unwrap_or_default();
            }
            Action::Paste => {
                // At the pointer when it is over the sheet, otherwise a little below the original.
                // The pointer on the desk beside the sheet would paste off the page (#1293).
                // Below the original is off a smaller page, or past an edge: then near the
                // sheet's top-left corner (#1545).
                let near = |p: wc_core::geom::Point| p + wc_core::geom::Point::new(10.0, 10.0);
                let below = Some(near(self.clipboard.anchor)).filter(|&at| canvas::on_paper(open, page, at));
                let at = self
                    .ed
                    .cursor
                    .filter(|&at| canvas::on_paper(open, page, at))
                    .or(below)
                    .unwrap_or(near(wc_core::geom::Point::new(0.0, 0.0)));
                match open.paste(page, &self.clipboard, at) {
                    Ok(pasted) if !pasted.is_empty() => {
                        self.ed.message = format!(
                            "Pasted {} item{}.",
                            pasted.len(),
                            if pasted.len() == 1 { "" } else { "s" }
                        );
                        self.ed.set_tool(Tool::Select);
                        self.ed.selection = pasted;
                    }
                    Ok(_) => {}
                    Err(e) => self.ed.message = format!("Nothing was pasted: {e}"),
                }
            }
            Action::Duplicate => {
                // A copy one grid step down and right, through the paste (one undo step, next
                // free tags), without touching the clipboard.
                let clip = open.copy(page, &self.ed.selection);
                let step = if self.prefs.snap > 0.0 { self.prefs.snap } else { 2.5 };
                match open.paste(page, &clip, clip.anchor + wc_core::geom::Point::new(step, step)) {
                    Ok(copies) if !copies.is_empty() => {
                        let n = copies.len();
                        self.ed.message = format!("Duplicated {n} {}.", if n == 1 { "item" } else { "items" });
                        self.ed.tool = Tool::Select;
                        self.ed.selection = copies;
                    }
                    Ok(_) if only_uncopied(&self.ed.selection) => {
                        self.ed.message = format!("Nothing was duplicated: {NOT_COPIED}");
                    }
                    Ok(_) => {}
                    Err(e) => self.ed.message = format!("Nothing was duplicated: {e}"),
                }
            }
            // The new page is shown, also when a panel layout was shown (#1241).
            Action::AddPage => {
                self.ed.page = open.add_page();
                self.ed.panel = None;
                self.ed.panel_pick = None;
                self.ed.panel_drag = None;
                self.ed.selection.clear();
                self.ed.view.fit = true;
            }
            Action::DuplicatePage => match open.duplicate_page(page) {
                Ok(i) => {
                    self.ed.page = i;
                    self.ed.panel = None;
                    self.ed.panel_pick = None;
                    self.ed.panel_drag = None;
                    self.ed.selection.clear();
                    self.ed.view.fit = true;
                }
                Err(e) => self.ed.message = format!("The page was not copied: {e}"),
            },
            Action::NewPageFolder | Action::MovePageToFolder | Action::RenamePageFolder => {
                if let Some(p) = open.project.pages.get(page) {
                    let rename = (a == Action::RenamePageFolder).then(|| p.folder.clone()).flatten();
                    if a == Action::RenamePageFolder && rename.is_none() {
                        self.ed.message = "This page is in no folder.".into();
                    } else {
                        self.dialog = Some(Dialog::PageFolder {
                            id: p.id.clone(),
                            new: a == Action::NewPageFolder,
                            name: match a {
                                Action::NewPageFolder => String::new(),
                                _ => p.folder.clone().unwrap_or_default(),
                            },
                            rename,
                            error: None,
                        });
                    }
                }
            }
            Action::PageUp | Action::PageDown => {
                if let Some(i) = open.move_page(page, a == Action::PageUp) {
                    self.ed.page = i;
                }
            }
            // Only the page shown changes, as a click in the page tree: no page is renumbered.
            Action::PrevPage | Action::NextPage => {
                let to = match a {
                    Action::PrevPage => page.checked_sub(1),
                    _ => Some(page + 1),
                };
                // A wire started on this page cannot end on another one.
                if let Some(i) = to.filter(|&i| i < open.project.pages.len())
                    && self.ed.show_page(i)
                {
                    self.ed.wire = None;
                }
            }
            Action::GoToPage => {
                self.dialog = Some(Dialog::GoToPage {
                    text: String::new(),
                    focused: false,
                    error: None,
                });
            }
            Action::PageProps => {
                if let Some(p) = open.project.pages.get(page) {
                    self.dialog = Some(Dialog::PageProps {
                        id: p.id.clone(),
                        number: p.number.clone(),
                        title: p.title.clone(),
                        size: p.size,
                        kind: state::PageKind::of(p),
                        kind_loaded: state::PageKind::of(p),
                        fields: own_fields(p),
                        loaded: own_fields(p),
                        template: p.template.clone(),
                        template_loaded: p.template.clone(),
                        error: None,
                    });
                }
            }
            Action::RenumberPages => {
                self.dialog = Some(Dialog::RenumberPages {
                    from: None,
                    shown: open.project.pages.get(page).map(|p| (p.id.clone(), p.number.clone())),
                    prefix: String::new(),
                    start: 1,
                    step: 1,
                    error: None,
                });
            }
            Action::DeletePage => self.dialog = Some(Dialog::DeletePage(page)),
            Action::ProjectProps => self.dialog = Some(project_props_dialog(open)),
            Action::CoverPage => {
                // Compare page ids: a new cover can take the index the shown page had.
                let shown = open.project.pages.get(self.ed.page).map(|p| p.id.clone());
                let i = match open.cover_page() {
                    Ok(i) => i,
                    Err(e) => {
                        self.dialog = Some(Dialog::Message(e));
                        return;
                    }
                };
                let cover = open.project.pages.get(i).map(|p| p.id.clone());
                if shown != cover || self.ed.panel.is_some() {
                    self.ed.panel = None;
                    self.ed.selection.clear();
                    self.ed.wire = None;
                }
                self.ed.page = i;
                self.ed.view.fit = true;
                self.dialog = Some(Dialog::Cover {
                    name: open.project.meta.name.clone(),
                    fields: form_fields(&open.project.meta.title_block),
                    since: open.start_live_form(),
                    before: open.props_snapshot(),
                    seen: open.history_count(),
                });
            }
            Action::PageTemplate => {
                let template = open.project.meta.template.clone();
                self.dialog = Some(Dialog::Template {
                    draft: template.clone(),
                    since: open.start_live_form(),
                    before: template,
                    seen: open.history_count(),
                });
            }
            Action::PlcRacks => {
                let racks = open.project.meta.racks.clone();
                self.dialog = Some(Dialog::Racks {
                    draft: racks.clone(),
                    since: open.start_live_form(),
                    before: racks,
                    seen: open.history_count(),
                    warnings: None,
                });
            }
            Action::Print => self.dialog = Some(Dialog::Print { current: false }),
            Action::ExportPdf => {
                // A project with translations is asked which language to print, then where to save;
                // one without is asked only where, and printed in the language it is drawn in.
                match wc_core::translate::Dictionary::load(&open.dir) {
                    Ok(d) if d.languages().len() > 1 => {
                        self.dialog = Some(Dialog::PdfLanguage {
                            langs: d.languages(),
                            first: 0,
                            second: 0,
                        });
                    }
                    Ok(_) => self.pending = Some(Pending::Export(Export::Pdf(Vec::new()))),
                    Err(e) => self.dialog = Some(Dialog::Message(format!("Export failed: {e}"))),
                }
            }
            Action::Translations => {
                self.dialog = Some(match translations_form::Form::open(&open.dir, &open.project) {
                    Ok(f) => Dialog::Translations(f),
                    Err(e) => Dialog::Message(format!("The translations could not be read:\n{e}")),
                });
            }
            Action::SaveMacro => {
                let clip = open.copy(page, &self.ed.selection);
                if !clip.is_empty() {
                    self.dialog = Some(Dialog::SaveMacro {
                        clip,
                        page: None,
                        name: String::new(),
                        description: String::new(),
                        error: None,
                    });
                }
            }
            // Everything on the page, kept where it is: the dialog counts what it holds.
            Action::SavePageMacro => match open
                .page_macro(page, "", "")
                .and_then(|m| Ok((m, open.project.pages.get(page).ok_or("No page is open.")?.id.clone())))
            {
                Ok((m, id)) => {
                    self.dialog = Some(Dialog::SaveMacro {
                        clip: m.into(),
                        page: Some(id),
                        name: String::new(),
                        description: String::new(),
                        error: None,
                    })
                }
                Err(e) => self.ed.message = e,
            },
            Action::InsertMacro => self.dialog = Some(Dialog::Macros(open.macros())),
            // The schematic page is hidden behind the panel, as for Paste (#824).
            Action::InsertPicture if self.ed.panel.is_some() => {
                self.ed.message = format!(
                    "{} works on schematic pages: close the panel layout first.",
                    a.info().label
                );
            }
            // A picture could not be seen or picked on a hidden or locked Drawings layer; refused
            // before the file is copied into the project.
            Action::InsertPicture if self.prefs.layers.refusal(layers::Layer::Drawings).is_some() => {
                self.ed.message = self.prefs.layers.refusal(layers::Layer::Drawings).unwrap_or_default();
            }
            Action::InsertPicture => {
                let src = match pick_open("Picture to place", &open.dir, ("Pictures", &["png", "jpg", "jpeg"])) {
                    Picked::Path(f) => f,
                    Picked::Cancelled => return,
                    Picked::Failed(e) | Picked::Unsure(e) => {
                        self.dialog = Some(Dialog::Message(e));
                        return;
                    }
                };
                match open.place_picture_from(page, &src) {
                    Ok((file, i)) => {
                        self.ed.message = format!("Placed {file}; drag it to move it.");
                        self.ed.set_tool(Tool::Select);
                        self.ed.selection = vec![Selection::Graphic(i)];
                    }
                    Err(e) => self.ed.message = format!("The picture was not placed: {e}"),
                }
            }
            Action::ExportDrawings => self.pending = Some(Pending::Export(Export::Drawings)),
            a if imports::Kind::of(a).is_some() => {
                if let Some(kind) = imports::Kind::of(a) {
                    match kind
                        .needs_library()
                        .then(|| wc_library::Library::open(&open.dir, &open.project))
                    {
                        Some(Ok(lib)) => {
                            self.dialog = Some(Dialog::ImportParts {
                                kind,
                                targets: library_targets(&lib, open),
                                chosen: 0,
                            });
                        }
                        // Without the project's library list the folder picker asks instead,
                        // and the status line says why the list is not offered.
                        Some(Err(e)) => {
                            self.ed.message = format!(
                                "The project's libraries could not be read ({e}); pick the library folder for the parts."
                            );
                            self.pending = Some(Pending::Import(kind, None));
                        }
                        None => self.pending = Some(Pending::Import(kind, None)),
                    }
                }
            }
            Action::ExportAml => self.pending = Some(Pending::Export(Export::Aml)),
            Action::ExportWagoMarking => {
                let strip = self.ed.marking_strip.take();
                self.dialog = Some(wago_marking_dialog(open, strip));
            }
            Action::ExportWagoConfigurator => self.pending = Some(Pending::Export(Export::WagoConfigurator)),
            Action::ExportCutList => self.pending = Some(Pending::Export(Export::CutList)),
            Action::ImportWagoConfigurator => self.pending = Some(Pending::WagoList),
            Action::PotentialSpecs => {
                self.dialog = Some(potential_specs_dialog(&open.project.meta.potential_specs));
            }
            Action::NumberWires => {
                let done = open.number_wires(wc_core::numbering::Rule::PageColumn);
                self.dialog = Some(Dialog::Message(done.report()));
            }
            Action::Reports => self.dialog = Some(Dialog::Reports(wc_report::Kind::Parts)),
            Action::Check => {
                let found = run_check(open);
                self.ed.message = live_check::check_message(&found);
                self.dialog = Some(Dialog::Check(found));
            }
            Action::NewSymbol | Action::EditSymbol => {
                let (lib, lib_error) = match wc_library::Library::open(&open.dir, &open.project) {
                    Ok(l) => (Some(l), None),
                    Err(e) => (None, Some(format!("The project's library could not be opened: {e}"))),
                };
                let targets = lib.as_ref().map(|l| folder_targets(l, open)).unwrap_or_default();
                let selected = self.ed.selection.iter().find_map(|s| match s {
                    Selection::Symbol(item) => open
                        .project
                        .pages
                        .get(self.ed.page)
                        .and_then(|pg| pg.symbols.iter().find(|p| &p.id == item))
                        .map(|p| p.symbol.clone()),
                    _ => None,
                });
                let mut ed = match (a, selected, lib.as_ref()) {
                    (Action::EditSymbol, Some(id), Some(lib)) => match lib.symbol(&id) {
                        Ok((s, source)) => symbol_editor::SymbolEditor::edit(&id, s, &source, targets),
                        Err(err) => {
                            let mut e = symbol_editor::SymbolEditor::new(targets);
                            e.message = format!("Symbol {id} could not be opened from the library: {err}");
                            e
                        }
                    },
                    _ => symbol_editor::SymbolEditor::new(targets),
                };
                ed.owner = Some(open.dir.clone());
                if let Some(e) = lib_error {
                    ed.message = e;
                }
                if a == Action::EditSymbol {
                    ed.choices = open.library.iter().map(|e| (e.id.clone(), e.name.clone())).collect();
                    if ed.opened_as.is_none() && ed.message.is_empty() {
                        ed.message = "Pick the symbol to change under \"Open a library symbol\".".into();
                    }
                }
                self.symbol_editor = Some(ed);
            }
            Action::ImportSymbols => match wc_library::Library::open(&open.dir, &open.project) {
                Ok(lib) => {
                    self.dialog = Some(Dialog::ImportSymbols {
                        targets: library_targets(&lib, open),
                        chosen: 0,
                        replace: false,
                    });
                }
                Err(e) => self.dialog = Some(Dialog::Message(format!("The library could not be opened:\n{e}"))),
            },
            Action::LibraryStatus | Action::LibraryUpdate => {
                match wc_library::Library::open(&open.dir, &open.project) {
                    Ok(lib) => {
                        if a == Action::LibraryUpdate {
                            match open.update_library(&lib, None) {
                                Ok(done) => {
                                    // The symbol list, editor choices and search show the new
                                    // names and descriptions.
                                    open.refresh_library();
                                    self.ed.message = format!("Updated {} library items.", done.len());
                                }
                                Err(e) => self.ed.message = format!("Update failed: {e}"),
                            }
                        }
                        self.dialog = Some(Dialog::Library(wc_library::status(&open.dir, &open.project, &lib)));
                    }
                    Err(e) => self.dialog = Some(Dialog::Message(format!("The library could not be opened:\n{e}"))),
                }
            }
            Action::Commit => self.dialog = Some(Dialog::Commit(String::new(), false)),
            Action::NewBranch => self.dialog = Some(Dialog::NewBranch(String::new(), false)),
            Action::History => match wc_vcs::subway::history(&wc_vcs::Git::new(&open.dir), 200) {
                Ok(rows) => self.dialog = Some(Dialog::History(rows)),
                Err(e) => self.dialog = Some(Dialog::Message(format!("No history yet:\n{e}"))),
            },
            Action::PageHistory => {
                if let Some(pg) = open.project.pages.get(page) {
                    let (id, number) = (pg.id.clone(), pg.number.clone());
                    match wc_vcs::page_history(&wc_vcs::Git::new(&open.dir), &id, 100) {
                        Ok(v) => self.dialog = Some(Dialog::PageHistory(number, v)),
                        Err(e) => self.dialog = Some(Dialog::Message(format!("No history yet:\n{e}"))),
                    }
                }
            }
            _ => {}
        }
    }

    fn zoom(&mut self, f: f32) {
        self.ed.zoom_keys(f);
    }

    /// The arrow keys move the selection on the page by one snap step, one undo step a press.
    /// With auto-wiring on, pins of moved symbols that now line up are wired in the same step,
    /// as when a move drag ends. Nothing moves while a drag is under way.
    fn nudge_by_arrows(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some()
            || ctx.wants_keyboard_input()
            || self.importing.is_some()
            || self.symbol_editor.is_some()
            || self.ed.panel.is_some()
            || self.ed.dragging()
            || self.ed.selection.is_empty()
        {
            return;
        }
        let steps = ctx.input(|i| arrow_steps(i, self.prefs.snap));
        if steps.is_empty() {
            return;
        }
        let Some(open) = self.open.as_mut() else {
            return;
        };
        if let Some(name) = held_for(Action::Rotate, &self.ed, &open.project) {
            self.ed.message = format!("{name} has this page open; it is read-only here until they leave it.");
            return;
        }
        let moved: std::collections::BTreeSet<String> = self
            .ed
            .selection
            .iter()
            .filter_map(|s| match s {
                Selection::Symbol(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let mut wired = 0;
        for d in steps {
            open.checkpoint();
            open.move_by(self.ed.page, &self.ed.selection, d);
            if self.prefs.auto_wire && !moved.is_empty() {
                wired += open.auto_wire(self.ed.page, &moved);
            }
        }
        if wired > 0 {
            self.ed.message = if wired == 1 {
                "Connected 1 wire to pins that line up.".to_owned()
            } else {
                format!("Connected {wired} wires to pins that line up.")
            };
        }
    }

    /// Whether keyboard edits may change the project now: no dialog, import or symbol editor
    /// has the keyboard.
    fn keyboard_edits(&self) -> bool {
        self.dialog.is_none() && self.importing.is_none() && self.symbol_editor.is_none()
    }

    /// The panel view's arrow presses this frame, with the Undo and Redo shortcuts among them,
    /// taken out of the input in the order they came; none when the arrows do not move the
    /// picked device now (as when a dialog has the keyboard). None either when a mouse button
    /// went down or up this frame: a click can pick another device, which the panel view does
    /// later in the frame, so the keys are left to it.
    fn panel_keys(&self, ctx: &egui::Context) -> Vec<panel_view::PanelKey> {
        if ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
            return Vec::new();
        }
        match self.open.as_ref() {
            Some(open) if panel_view::arrows_move(ctx, open, &self.ed, self.keyboard_edits()) => {
                ctx.input_mut(|i| panel_view::take_keys(i, true))
            }
            _ => Vec::new(),
        }
    }

    /// Moves the picked panel device and runs Undo and Redo in the order the keys came. A
    /// dialog opened meanwhile (by a shortcut in the same frame, or a failed undo) takes the
    /// keyboard: the keys left over then do nothing.
    fn run_panel_keys(&mut self, keys: Vec<panel_view::PanelKey>) {
        for key in keys {
            if !self.keyboard_edits() {
                break;
            }
            match key {
                panel_view::PanelKey::Nudge(dx, dy) => {
                    if let (Some(open), Some(panel), Some(i)) = (self.open.as_mut(), self.ed.panel, self.ed.panel_pick)
                    {
                        panel_view::nudge(open, panel, i, self.prefs.snap, dx, dy);
                    }
                }
                panel_view::PanelKey::Undo => self.run(Action::Undo),
                panel_view::PanelKey::Redo => self.run(Action::Redo),
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<Action> {
        // An open dialog takes the keyboard: a shortcut would change the project under it (the
        // cover form's Cancel takes back only what the form changed).
        let dialog_open = self.dialog.is_some();
        let mut out = ctrl_shortcuts(ctx, dialog_open, text_field_focused(ctx));
        if dialog_open {
            return out;
        }
        if ctx.wants_keyboard_input() {
            return out;
        }
        ctx.input(|i| {
            out.extend(plain_shortcuts(i));
            // While the symbol editor is open, Enter and Escape are the editor's (it ends or
            // drops its own half-drawn shape), so the schematic's drawing and tool are left alone.
            if self.symbol_editor.is_some() {
                return;
            }
            if pressed_with(i, Key::Enter, Modifiers::is_none)
                && matches!(self.ed.tool, Tool::Polyline | Tool::BlackBox)
            {
                self.ed.finish_shape = true;
            }
            if i.key_pressed(Key::Escape) && self.ed.escape() {
                out.push(Action::Select);
            }
        });
        out
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.dialog.is_none() {
            self.dialog = self.preview_behind.take();
        }
        let Some(mut dialog) = self.dialog.take() else { return };
        let mut keep = true;
        let mut then: Option<Then> = None;
        let title = match &dialog {
            Dialog::OpenPath(..) => "Open project",
            Dialog::SaveAsPath(..) => "Save project as",
            Dialog::SaveTemplate { .. } => "Save as template",
            Dialog::NewProject { .. } => "New project",
            Dialog::ProjectProps { .. } => "Project properties",
            Dialog::ProjectPreview { .. } => "Project preview",
            Dialog::PotentialSpecs { .. } => "Wire values by potential",
            Dialog::Cover { .. } => "Cover page",
            Dialog::Template { .. } => "Page template",
            Dialog::Racks { .. } => "PLC racks",
            Dialog::PageProps { .. } => "Page properties",
            Dialog::RenumberPages { .. } => "Renumber pages",
            Dialog::DeletePage(_) => "Delete page",
            Dialog::GoToPage { .. } => "Go to page",
            Dialog::Parameters { .. } => "Parameters",
            Dialog::PageFolder { rename: Some(_), .. } => "Rename folder",
            Dialog::PageFolder { new: true, .. } => "New folder",
            Dialog::PageFolder { .. } => "Move to folder",
            Dialog::Text(..) => "Text",
            Dialog::Comment(..) => "Comment",
            Dialog::BoxPin { .. } => "Connection point",
            Dialog::BoxTag { .. } => "Black box",
            Dialog::PageHistory(..) => "Page history",
            Dialog::Reports(_) => "Reports",
            Dialog::ReportLayout { .. } => "Report layout",
            Dialog::Check(_) => "Project check",
            Dialog::Translations(_) => "Translations",
            Dialog::PdfLanguage { .. } => "Export PDF",
            Dialog::Print { .. } => "Print",
            Dialog::PageSetup(_) => "Page setup",
            Dialog::PrintSetup { .. } => "Print setup",
            Dialog::Printing => "Print",
            Dialog::Rules { .. } => "Check rules",
            Dialog::Commit(..) => "Record a version",
            Dialog::NewBranch(..) => "New branch",
            Dialog::History(_) => "History",
            Dialog::Library(_) => "Library status",
            Dialog::Message(_) => "WiringCraft",
            Dialog::ChangedOutside(_) => "Save",
            Dialog::Unsaved(_) => "Unsaved changes",
            Dialog::Fetching(_) => "New project",
            Dialog::SaveMacro { page: Some(_), .. } => "Save page as macro",
            Dialog::SaveMacro { .. } => "Save as macro",
            Dialog::Macros(_) => "Insert macro",
            Dialog::MacroEdit { .. } => "Macro placeholders",
            Dialog::ImportSymbols { .. } => "Import symbols",
            Dialog::ImportParts { .. } => "Import parts",
            Dialog::ImportPath { .. } => "Import",
            Dialog::ImportOptions { .. } => "Import options",
            Dialog::AttachPath { kind, .. } => kind.title(),
            Dialog::Report { .. } => "Report a problem",
            Dialog::WagoMarking { .. } => "WAGO marking",
        };
        let wide = matches!(
            dialog,
            Dialog::Reports(_)
                | Dialog::ReportLayout { .. }
                | Dialog::Check(_)
                | Dialog::Translations(_)
                | Dialog::ProjectPreview { .. }
        );
        let screen = ctx.screen_rect();
        // The symbol editor (its window shows after this one) owns an Escape that drops its
        // half-drawn shape or cancels its drag: one press does one thing.
        let editor_escape = self.symbol_editor.as_ref().is_some_and(|e| e.wants_escape(ctx));
        let escape = !editor_escape && escape_cancels(ctx);
        egui::Window::new(title)
            .collapsible(false)
            .resizable(true)
            .min_width(if wide { (screen.width() * 0.75).min(1100.0) } else { 0.0 })
            // The cover form sits at the side, so the page it changes stays in view.
            .anchor(
                if matches!(dialog, Dialog::Cover { .. } | Dialog::Template { .. }) {
                    egui::Align2::RIGHT_TOP
                } else {
                    egui::Align2::CENTER_CENTER
                },
                if matches!(dialog, Dialog::Cover { .. } | Dialog::Template { .. }) {
                    Vec2::new(-16.0, 96.0)
                } else {
                    Vec2::ZERO
                },
            )
            .show(ctx, |ui| match &mut dialog {
                Dialog::SaveMacro {
                    clip,
                    page,
                    name,
                    description,
                    error,
                } => {
                    ui.label(format!(
                        "{} symbols, {} wires and {} drawings. Saved in the project's macros folder; copy the \
                         file to a library's macros folder to share it.",
                        clip.symbols.len(),
                        clip.wires.len(),
                        clip.graphics.len()
                    ));
                    let enter = egui::Grid::new("macro")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Name");
                            let n = ui.add(
                                egui::TextEdit::singleline(name)
                                    .hint_text("Motor starter DOL")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Description");
                            let d = ui.add(egui::TextEdit::singleline(description).desired_width(320.0));
                            ui.end_row();
                            (n.lost_focus() || d.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter))
                        })
                        .inner;
                    if let Some(e) = error {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if (ui
                            .add_enabled(!name.trim().is_empty(), egui::Button::new("Save"))
                            .on_disabled_hover_text("Give the macro a name first.")
                            .clicked()
                            || enter)
                            && !name.trim().is_empty()
                            && let Some(open) = &mut self.open
                        {
                            let saved = match page {
                                Some(id) => match open.project.pages.iter().position(|p| p.id == *id) {
                                    Some(i) => open.save_page_macro(i, name, description),
                                    None => Err("The page was removed.".to_owned()),
                                },
                                None => open.save_macro(clip, name, description),
                            };
                            match saved {
                                Ok(path) => {
                                    self.ed.message = format!("Saved macro {}", path.display());
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::Macros(list) => {
                    // Rules for From table…: a row naming no macro takes one from another column.
                    if let Some(open) = &mut self.open {
                        ui.horizontal(|ui| {
                            ui.label("Rules for From table…:").on_hover_text(
                                "One a line, column=value:macro (e.g. type=VFD:motor.vfd): a row with no \
                                 macro cell whose column holds the value places that macro. The first \
                                 rule a row matches wins.",
                            );
                            ui.add(
                                egui::TextEdit::multiline(&mut open.table_rules)
                                    .desired_rows(2)
                                    .hint_text("type=VFD:motor.vfd"),
                            );
                        });
                        if let Err(e) = open.parsed_table_rules() {
                            ui.colored_label(theme::Theme::of(ui.ctx()).error, e);
                        }
                        ui.checkbox(&mut open.table_join, "Join copies side by side").on_hover_text(
                            "From table… draws a wire from each free wire end on a copy's right edge to the \
                             free end at the same height on the next copy's left edge, so the rails run on \
                             through the row. Where the next copy starts a new row or page, each rail goes on \
                             through a pair of interruption points with one tag per rail.",
                        );
                        ui.horizontal(|ui| {
                            ui.label("Feed rails from").on_hover_text(
                                "The tags of the project's interruption points the joined rails come from, top to \
                                 bottom (a supply page's -L1, -L2, -L3, say): the first copy's free wire ends on \
                                 its left edge get interruption points with them, and the rails keep them at every \
                                 break. Joins the copies too.",
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut open.table_feed)
                                    .desired_width(200.0)
                                    .hint_text("-L1, -L2, -L3, -N, -PE"),
                            );
                        });
                        if let Err(e) = open.parsed_table_feed() {
                            ui.colored_label(theme::Theme::of(ui.ctx()).error, e);
                        }
                        ui.checkbox(&mut open.table_join_down, "Join copies down a column").on_hover_text(
                            "From table… draws a wire from each free wire end on a copy's bottom edge to the \
                             free end straight below it on the top edge of the copy below on the same page, so \
                             the rails a control rung draws down its sides run on. Over a page break each rail goes \
                             on through a pair of interruption points.",
                        );
                    }
                    if list.is_empty() {
                        ui.label(
                            "No macros yet. Select symbols and wires, then Insert > Save as macro. Library \
                             sources can hold macros in a macros folder too.",
                        );
                    }
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        egui::Grid::new("macros").striped(true).num_columns(5).show(ui, |ui| {
                            for m in list.iter() {
                                ui.vertical(|ui| {
                                    ui.set_min_width(320.0);
                                    ui.strong(m.name.as_str());
                                    if let Some(e) = &m.error {
                                        ui.colored_label(theme::Theme::of(ui.ctx()).error, e.as_str());
                                    } else if !m.description.is_empty() {
                                        ui.label(m.description.as_str());
                                    }
                                });
                                ui.label(m.source.as_str());
                                // A table places it once per row on new pages.
                                let hint = "Pick a CSV or Excel table: one copy per row on new pages, its columns \
                                            filling the placeholders (a column \"set\" picks the variant, a column \"macro\" another macro)";
                                if m.value_sets.is_empty() || m.error.is_some() {
                                    if ui
                                        .add_enabled(m.error.is_none(), egui::Button::new("From table…"))
                                        .on_hover_text(hint)
                                        .clicked()
                                    {
                                        let (path, name) = (m.path.clone(), m.name.clone());
                                        then = Some(Box::new(move |app: &mut App| app.macro_from_table(&path, &name, None)));
                                        keep = false;
                                    }
                                } else {
                                    ui.menu_button("From table…", |ui| {
                                        ui.label("Variant for this macro's rows without a set column:");
                                        let choices = std::iter::once(None).chain(m.value_sets.iter().map(Some));
                                        for set in choices {
                                            if ui.button(set.map_or("None: every row names one", String::as_str)).clicked() {
                                                let (path, name, set) = (m.path.clone(), m.name.clone(), set.cloned());
                                                then = Some(Box::new(move |app: &mut App| {
                                                    app.macro_from_table(&path, &name, set.as_deref())
                                                }));
                                                keep = false;
                                                ui.close_menu();
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text(hint);
                                }
                                // A project macro's placeholders and variants are edited here; a
                                // library's macros belong to the library.
                                if m.project {
                                    if ui
                                        .button("Placeholders…")
                                        .on_hover_text("Declare its placeholders and the value sets of its variants")
                                        .clicked()
                                    {
                                        let path = m.path.clone();
                                        then = Some(Box::new(move |app: &mut App| app.edit_macro(&path)));
                                        keep = false;
                                    }
                                } else {
                                    ui.label("");
                                }
                                if m.value_sets.is_empty() || m.error.is_some() {
                                    if ui.add_enabled(m.error.is_none(), egui::Button::new("Insert")).clicked() {
                                        let path = m.path.clone();
                                        let name = m.name.clone();
                                        then = Some(Box::new(move |app: &mut App| app.insert_macro(&path, &name, None)));
                                        keep = false;
                                    }
                                } else {
                                    // A macro with variants asks which one to insert.
                                    ui.menu_button("Insert…", |ui| {
                                        ui.label("Which variant?");
                                        for set in &m.value_sets {
                                            if ui.button(set.as_str()).clicked() {
                                                let (path, name, set) = (m.path.clone(), m.name.clone(), set.clone());
                                                then = Some(Box::new(move |app: &mut App| {
                                                    app.insert_macro(&path, &name, Some(&set))
                                                }));
                                                keep = false;
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                }
                                ui.end_row();
                            }
                        });
                    });
                    if ui.button("Close").clicked() {
                        keep = false;
                    }
                }
                Dialog::MacroEdit { form, error } => {
                    egui::ScrollArea::vertical()
                        .id_salt("macro-edit-scroll")
                        .max_height(ui.ctx().screen_rect().height() * 0.6)
                        .show(ui, |ui| macro_form::show(ui, form));
                    // What keeps the form from being a macro is shown as it is typed, and Save
                    // waits for it, as OK does in the rules and report layout dialogs.
                    let bad = form.to_macro().err();
                    if let Some(e) = error {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, e.as_str());
                    }
                    if let Some(why) = bad.as_ref().filter(|b| error.as_ref() != Some(*b)) {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, why.as_str());
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.add_enabled(bad.is_none(), egui::Button::new("Save")).clicked() {
                            // Saved through the project, so the save is one undo step.
                            let form = form.clone();
                            then = Some(Box::new(move |app: &mut App| {
                                let Some(open) = app.open.as_mut() else {
                                    return;
                                };
                                let saved = if app.share.active() {
                                    Err(Open::MACRO_SAVE_SHARED.to_owned())
                                } else {
                                    open.save_macro_form(&form)
                                };
                                match saved {
                                    Ok(path) => {
                                        app.ed.message = format!("Saved macro {}", path.display());
                                        app.dialog = Some(Dialog::Macros(open.macros()));
                                    }
                                    Err(e) => {
                                        app.dialog = Some(Dialog::MacroEdit { form, error: Some(e) });
                                    }
                                }
                            }));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || escape {
                            then = Some(Box::new(|app: &mut App| {
                                if let Some(open) = &app.open {
                                    app.dialog = Some(Dialog::Macros(open.macros()));
                                }
                            }));
                            keep = false;
                        }
                    });
                }
                Dialog::Report { log, include } => {
                    ui.label(
                        "This is WiringCraft's log of what happened recently. Home folders, keys, tokens, \
                         email addresses and device tags are already hidden, and no drawing is in it. Messages \
                         WiringCraft showed are in it and can name a page, so look it over first. Nothing is \
                         sent unless you choose to.",
                    );
                    if let Some(e) = applog::error() {
                        ui.colored_label(
                            theme::Theme::of(ui.ctx()).error,
                            format!("The log could not be written: {e}"),
                        );
                    }
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        let shown = if log.is_empty() {
                            "(The log is empty.)"
                        } else {
                            log.as_str()
                        };
                        ui.add(egui::Label::new(RichText::new(shown).monospace().small()).wrap());
                    });
                    // An empty log has nothing to include: the box is greyed out and shown
                    // unticked, so it does not claim a log goes with the report.
                    let (enabled, mut ticked) = include_log_box(log, *include);
                    ui.add_enabled(enabled, egui::Checkbox::new(&mut ticked, "Include this log in my report"))
                        .on_disabled_hover_text("The log is empty.");
                    if enabled {
                        *include = ticked;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Open the report form").clicked() {
                            let (request, copy) = report_request(log, *include);
                            if let Some(copy) = copy {
                                self.copied_text = Some(copy);
                                self.ed.message = "The log is on the clipboard: paste it into the report if the \
                                                   form shows only its end."
                                    .into();
                            }
                            self.open_url
                                .push(feedback::form_url(feedback::Kind::Problem, &request));
                            applog::info(if *include && !log.is_empty() {
                                "report form opened with the log"
                            } else {
                                "report form opened without the log"
                            });
                            keep = false;
                        }
                        if let Some(dir) = applog::dir()
                            && ui.button("Show the log folder").clicked()
                        {
                            self.open_url.push(format!("file://{}", dir.display()));
                        }
                        // Escape is Cancel, as in the other dialogs: no form opens.
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::Fetching(source) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Fetching the base project from\n{source}…"));
                    });
                    if ui.button("Cancel").clicked() {
                        then = Some(Box::new(|app: &mut App| app.cancel_fetch()));
                        keep = false;
                    }
                }
                Dialog::ChangedOutside(path) => {
                    ui.label(format!(
                        "Not saved: {} was changed outside WiringCraft while it waited to be written \
                         as the project needs it.\n\nKeep the version changed outside, or write \
                         the project's version over it?",
                        path.display()
                    ));
                    ui.horizontal(|ui| {
                        for (label, keep_outside) in
                            [("Keep the outside version", true), ("Write the project's version", false)]
                        {
                            if ui.button(label).clicked() {
                                let path = path.clone();
                                then = Some(Box::new(move |app: &mut App| {
                                    if let Some(open) = app.open.as_mut() {
                                        if keep_outside {
                                            // A file the project cannot take in is not kept:
                                            // say why, and Save is not tried again.
                                            if let Err(e) = open.keep_outside_version(&path) {
                                                app.dialog = Some(Dialog::Message(e));
                                                return;
                                            }
                                        } else {
                                            open.write_over_outside_version(&path);
                                        }
                                    }
                                    app.carry_out(Action::Save);
                                }));
                                keep = false;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Unsaved(leave) => {
                    let name = self.open.as_ref().map(|o| o.project.meta.name.as_str()).unwrap_or_default();
                    ui.label(format!("Save changes to {name}?"));
                    ui.label(match leave {
                        Leave::Open(dir) => format!("{} opens in its place.", dir.display()),
                        Leave::ImportAsNew(a) => {
                            format!("A new project made from {} opens in its place.", a.file.display())
                        }
                        Leave::Close => "The window closes.".into(),
                        Leave::CloseProject => "The project closes and the start screen shows.".into(),
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            let leave = leave.clone();
                            then = Some(Box::new(move |app: &mut App| app.save_and_leave(leave)));
                            keep = false;
                        }
                        if ui.button("Don't save").clicked() {
                            let leave = leave.clone();
                            then = Some(Box::new(move |app: &mut App| app.leave(leave)));
                            keep = false;
                        }
                        // Escape is Cancel, as in the other dialogs: nothing is saved or dropped.
                        // It is used up here, so the symbol editor does not also drop its shape.
                        if ui.button("Cancel").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            // Nothing opens: what waited for the project asked for goes (#1978).
                            then = Some(Box::new(|app: &mut App| app.after_open = None));
                            keep = false;
                        }
                    });
                }
                Dialog::Message(m) => {
                    // A long message (an import listing every symbol) scrolls; OK stays in view.
                    egui::ScrollArea::vertical()
                        .max_height((screen.height() * 0.6).max(120.0))
                        .show(ui, |ui| ui.label(m.as_str()));
                    // OK is the only answer: Enter and Escape give it too.
                    if ui.button("OK").clicked() || ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                }
                Dialog::OpenPath(path, error) => {
                    ui.label(
                        "Project folder (the one holding project.toml), or a SolidWorks Electrical or EPLAN project file to open as a new project:",
                    );
                    let r = ui
                        .horizontal(|ui| {
                            let r = ui.add(egui::TextEdit::singleline(&mut path.text).desired_width(340.0));
                            focus_on_open(ui, &r);
                            if ui.button("Browse…").clicked() {
                                match pick_folder_for("Open project", path) {
                                    Picked::Path(d) => *error = path.pick(d).err(),
                                    Picked::Failed(e) | Picked::Unsure(e) => *error = Some(e),
                                    Picked::Cancelled => {}
                                }
                            }
                            r
                        })
                        .inner;
                    for recent in &self.prefs.recent {
                        if ui.link(recent.display().to_string()).clicked() {
                            *error = path.pick(recent.clone()).err();
                        }
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                            match path.path() {
                                Ok(p) => {
                                    then = Some(Box::new(move |app: &mut App| {
                                        // A typed file goes where the same file picked in
                                        // File > Open's dialog goes ([`open_target`], #2054).
                                        if p.is_file() {
                                            app.open_picked(&p);
                                            return;
                                        }
                                        let mut prefs = std::mem::take(&mut app.prefs);
                                        app.open_dir(&p, &mut prefs);
                                        app.prefs = prefs;
                                    }));
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::SaveAsPath(path, error) => {
                    ui.label("Folder for the copy (new, or empty):");
                    let r = ui.add(egui::TextEdit::singleline(&mut path.text).desired_width(380.0));
                    focus_on_open(ui, &r);
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        let go = ui.button("Save as").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                        if go && path.is_empty() {
                            // A blank field would mean the projects folder itself.
                            *error = Some("Type the folder for the copy.".into());
                        } else if go {
                            match path.path() {
                                Ok(p) => {
                                    let field = path.clone();
                                    // Refused: the form comes back with the path, to edit and retry.
                                    then = Some(Box::new(move |app: &mut App| {
                                        if let Err(e) = app.save_as_to(&p) {
                                            app.dialog = Some(Dialog::SaveAsPath(field, Some(e)));
                                        }
                                    }));
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::SaveTemplate { name, error } => {
                    ui.label("Name of the template:");
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(380.0));
                    focus_on_open(ui, &r);
                    let t = theme::Theme::of(ui.ctx());
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(t.error));
                    }
                    ui.label(
                        RichText::new(
                            "The saved project is kept as a template, without its comments, history and exports. \
                             New project lists it under Start from. {name} and {date} in its title block and \
                             page titles stay, to become each new project's name and date.",
                        )
                        .color(t.muted),
                    );
                    ui.horizontal(|ui| {
                        let go = ui.button("Save").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                        if go {
                            let n = name.clone();
                            // Refused: the form comes back with the name, to edit and retry.
                            then = Some(Box::new(move |app: &mut App| match app.save_template(&n) {
                                Ok(m) => app.ed.message = m,
                                Err(e) => {
                                    app.dialog = Some(Dialog::SaveTemplate {
                                        name: n,
                                        error: Some(e),
                                    })
                                }
                            }));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::NewProject {
                    location,
                    name,
                    base,
                    error,
                } => {
                    egui::Grid::new("newproj")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Name");
                            ui.add(
                                egui::TextEdit::singleline(name)
                                    .hint_text("also the folder name")
                                    .desired_width(380.0),
                            );
                            ui.end_row();
                            ui.label("Location");
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut location.text).desired_width(300.0));
                                if ui.button("Browse…").clicked() {
                                    match pick_folder_for("Where to create the project", location) {
                                        Picked::Path(d) => *error = location.pick(d).err(),
                                        Picked::Failed(e) | Picked::Unsure(e) => *error = Some(e),
                                        Picked::Cancelled => {}
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label("Start from");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(base)
                                        .hint_text("blank, or a base project folder or git URL")
                                        .desired_width(300.0),
                                );
                                if ui.button("Browse…").clicked() {
                                    match pick_folder("Base project to start from", base) {
                                        Picked::Path(d) => match d.to_str() {
                                            Some(t) => *base = t.to_owned(),
                                            None => *error = Some("That folder's name is not text.".into()),
                                        },
                                        Picked::Failed(e) | Picked::Unsure(e) => *error = Some(e),
                                        Picked::Cancelled => {}
                                    }
                                }
                            });
                            ui.end_row();
                            // The templates kept with Save as template, by name.
                            let templates = match prefs::templates() {
                                Ok(t) => t,
                                Err(e) => {
                                    ui.label("Templates");
                                    ui.label(RichText::new(e).color(theme::Theme::of(ui.ctx()).error));
                                    ui.end_row();
                                    Vec::new()
                                }
                            };
                            if !templates.is_empty() {
                                ui.label("Templates");
                                let shown = templates
                                    .iter()
                                    .find(|(_, d)| d.to_str() == Some(base.trim()))
                                    .map_or("Pick a template…", |(n, _)| n.as_str());
                                egui::ComboBox::from_id_salt("newproj_template")
                                    .selected_text(shown)
                                    .width(300.0)
                                    .show_ui(ui, |ui| {
                                        for (n, d) in &templates {
                                            if ui.selectable_label(d.to_str() == Some(base.trim()), n).clicked() {
                                                match d.to_str() {
                                                    Some(t) => *base = t.to_owned(),
                                                    None => *error = Some("That template's folder name is not text.".into()),
                                                }
                                            }
                                        }
                                    });
                                ui.end_row();
                            }
                        });
                    // The folder follows the name and the location, whichever is typed last.
                    let target = location.path().and_then(|l| prefs::new_project_dir(&l, name));
                    let t = theme::Theme::of(ui.ctx());
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(t.error));
                    }
                    match &target {
                        Ok(d) => ui.label(RichText::new(format!("Creates {}", d.display())).color(t.muted)),
                        Err(e) => ui.label(RichText::new(e.as_str()).color(t.error)),
                    };
                    ui.label(
                        RichText::new(if base.trim().is_empty() {
                            "A new folder with one cover page, recorded as a git repository."
                        } else {
                            "A new folder with the base project's pages, settings, title block and libraries \
                             (not its comments or history), recorded as a git repository. {name} and {date} in \
                             its title block and page titles become this project's name and today's date."
                        })
                        .color(t.muted),
                    );
                    ui.horizontal(|ui| {
                        if let Ok(d) = target
                            && ui
                                .add_enabled(!location.is_empty(), egui::Button::new("Create"))
                                .clicked()
                        {
                            let n = name.trim().to_owned();
                            let b = Some(base.trim().to_owned()).filter(|b| !b.is_empty());
                            then = Some(Box::new(move |app: &mut App| app.start_new_project(&d, &n, b.as_deref())));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::Translations(form) => {
                    translations_form::show(ui, form);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            let running = self.assistant.command_running();
                            match App::save_translations(self.open.as_mut(), &self.share, running, form) {
                                Ok(m) => {
                                    then = Some(Box::new(move |app: &mut App| app.ed.message = m));
                                    keep = false;
                                }
                                Err(e)
                                    if e == Open::TRANSLATIONS_GUEST
                                        || e == App::SAVE_WAITS
                                        || e == App::TRANSLATIONS_ELSEWHERE =>
                                {
                                    form.error = Some(e);
                                }
                                Err(e) => form.error = Some(format!("Saving failed: {e}")),
                            }
                        }
                        if ui.button("Cancel").clicked() || escape {
                            keep = false;
                        }
                    });
                }
                Dialog::Print { current } => {
                    ui.radio_value(current, false, "All pages and the reports");
                    // A panel layout is not a page: the option would print the schematic page
                    // behind it, not what is shown.
                    let on_page = self.ed.panel.is_none();
                    if !on_page {
                        *current = false;
                    }
                    ui.add_enabled_ui(on_page, |ui| {
                        ui.radio_value(current, true, "The page shown")
                            .on_disabled_hover_text("A panel layout is shown; it prints with all pages.");
                    });
                    ui.label(
                        RichText::new(format!(
                            "To {}, {}. Change them in Print setup and Page setup.",
                            self.prefs.print_setup.shown(),
                            self.prefs.page_setup.summary()
                        ))
                        .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Print").clicked() {
                            let current = *current;
                            then = Some(Box::new(move |app: &mut App| app.print(current)));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::PageSetup(setup) => {
                    egui::Grid::new("pagesetup").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                        ui.label("Sheet");
                        egui::ComboBox::from_id_salt("pagesetup_sheet")
                            .selected_text(setup.sheet.label())
                            .show_ui(ui, |ui| {
                                for s in print::Sheet::ALL {
                                    ui.selectable_value(&mut setup.sheet, s, s.label());
                                }
                            });
                        ui.end_row();
                        let sized = setup.sheet != print::Sheet::AsDrawn;
                        ui.label("Orientation");
                        ui.add_enabled_ui(sized, |ui| {
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut setup.orientation, print::Orientation::Landscape, "Landscape");
                                ui.radio_value(&mut setup.orientation, print::Orientation::Portrait, "Portrait");
                            });
                        });
                        ui.end_row();
                        ui.label("Scale");
                        ui.add_enabled_ui(sized, |ui| {
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut setup.fit, true, "Fit to the sheet");
                                ui.radio_value(&mut setup.fit, false, "At");
                                ui.add_enabled(
                                    !setup.fit,
                                    egui::DragValue::new(&mut setup.percent)
                                        .range(print::PERCENT_LIMITS.0..=print::PERCENT_LIMITS.1)
                                        .suffix(" %"),
                                );
                            });
                        });
                        ui.end_row();
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            self.prefs.page_setup = *setup;
                            self.prefs.save();
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::PrintSetup {
                    printer,
                    found,
                    error,
                    looking,
                } => {
                    ui.label("Printer (empty for the system's default printer)");
                    ui.add(egui::TextEdit::singleline(printer).desired_width(280.0));
                    if *looking {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Looking for printers…");
                        });
                    } else if let Some(why) = error {
                        ui.label(
                            RichText::new(format!("The printers could not be listed ({why}); a name can still be typed."))
                                .color(theme::Theme::of(ui.ctx()).muted),
                        );
                    } else if found.is_empty() {
                        ui.label(
                            RichText::new("The system lists no printers; a name can still be typed.")
                                .color(theme::Theme::of(ui.ctx()).muted),
                        );
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            if ui.selectable_label(printer.trim().is_empty(), "Default").clicked() {
                                printer.clear();
                            }
                            for f in found.iter() {
                                if ui.selectable_label(printer.trim() == f, f.as_str()).clicked() {
                                    printer.clone_from(f);
                                }
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            self.prefs.print_setup.printer = printer.trim().to_owned();
                            self.prefs.save();
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::Printing => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Printing…");
                    });
                    ui.label(
                        RichText::new("The print command's answer is shown once it ends.")
                            .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                }
                Dialog::PdfLanguage { langs, first, second } => {
                    egui::Grid::new("pdflang").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                        ui.label("Language");
                        egui::ComboBox::from_id_salt("pdflang1")
                            .selected_text(langs.get(*first).cloned().unwrap_or_default())
                            .show_ui(ui, |ui| {
                                for (k, l) in langs.iter().enumerate() {
                                    ui.selectable_value(first, k, l);
                                }
                            });
                        ui.end_row();
                        ui.label("Shown with");
                        let none = "(none)".to_owned();
                        egui::ComboBox::from_id_salt("pdflang2")
                            .selected_text(if *second == 0 { none.clone() } else { langs.get(*second - 1).cloned().unwrap_or(none.clone()) })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(second, 0, none);
                                for (k, l) in langs.iter().enumerate() {
                                    ui.selectable_value(second, k + 1, l);
                                }
                            });
                        ui.end_row();
                    });
                    ui.label(
                        RichText::new("Texts without a translation are printed as drawn and listed as warnings.")
                            .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Export").clicked() {
                            let mut chosen: Vec<String> = langs.get(*first).cloned().into_iter().collect();
                            if let Some(l) = second.checked_sub(1).and_then(|k| langs.get(k))
                                && !chosen.contains(l)
                            {
                                chosen.push(l.clone());
                            }
                            then = Some(Box::new(move |app: &mut App| {
                                app.ask(Pending::Export(Export::Pdf(chosen)));
                            }));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Rules { rows, loaded, dir } => {
                    rules_form::show(ui, rows);
                    let bad = rules_form::rules_of(rows).err();
                    if let Some(why) = &bad {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, why);
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(bad.is_none(), egui::Button::new("OK"))
                            .on_disabled_hover_text(bad.as_deref().unwrap_or_default())
                            .clicked()
                        {
                            let (rows, loaded, dir) = (rows.clone(), loaded.clone(), dir.clone());
                            then = Some(Box::new(move |app: &mut App| {
                                if let Err(e) = app.apply_rules(&rows, &loaded, &dir) {
                                    app.ed.message = e;
                                }
                            }));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || escape {
                            keep = false;
                            then = Some(Box::new(|app: &mut App| app.show_check()));
                        }
                    });
                }
                Dialog::PotentialSpecs { rows, overwrite, loaded } => {
                    ui.label(
                        RichText::new(
                            "Apply gives the wires of each potential these values: a wire's own potential name, \
                             else its net's. Values left empty are not changed.",
                        )
                        .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    let mut drop = None;
                    egui::ScrollArea::vertical()
                        .id_salt("potentialspecs-scroll")
                        .max_height(300.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("potentialspecs")
                                .num_columns(7)
                                .spacing([6.0, 6.0])
                                .show(ui, |ui| {
                                    for h in ["Potential", "Cross-section", "Colour", "Wire type", "From end", "To end", ""] {
                                        ui.strong(h);
                                    }
                                    ui.end_row();
                                    let hints = ["24V", "0.75 mm²", "BU", "H05V-K", "ferrule", "ferrule"];
                                    for (k, row) in rows.iter_mut().enumerate() {
                                        for (cell, hint) in row.iter_mut().zip(hints) {
                                            ui.add(egui::TextEdit::singleline(cell).hint_text(hint).desired_width(80.0));
                                        }
                                        if ui.button("Remove").clicked() {
                                            drop = Some(k);
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    if let Some(k) = drop {
                        rows.remove(k);
                    }
                    if ui.button("Add potential").clicked() {
                        rows.push(Default::default());
                    }
                    ui.checkbox(overwrite, "Apply replaces values the wires already have");
                    let specs = potential_specs_of(rows);
                    let bad = wc_core::potential_spec::problem(&specs);
                    if let Some(why) = &bad {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, why);
                    }
                    ui.horizontal(|ui| {
                        for (label, apply) in [("Apply to wires", Some(*overwrite)), ("OK", None)] {
                            if ui.add_enabled(bad.is_none(), egui::Button::new(label)).clicked() {
                                let specs = specs.clone();
                                let loaded = loaded.clone();
                                then = Some(Box::new(move |app: &mut App| {
                                    let Some(o) = app.open.as_mut() else {
                                        return;
                                    };
                                    if o.project.meta.potential_specs != loaded {
                                        // Opened again with the table as it is now, so nothing
                                        // newer is put back unseen.
                                        let mut again = potential_specs_dialog(&o.project.meta.potential_specs);
                                        if let Dialog::PotentialSpecs { overwrite: o2, .. } = &mut again {
                                            *o2 = apply.unwrap_or(false);
                                        }
                                        app.dialog = Some(again);
                                        app.ed.message = "The table was changed by someone else while this window was open: \
                                                          nothing was changed. It shows their table now; make your change again."
                                            .into();
                                        return;
                                    }
                                    match o.set_potential_specs(specs, apply) {
                                        Err(e) => app.ed.message = e,
                                        Ok((changed, skipped)) if apply.is_some() => {
                                            let mut msg = format!("{changed} wire(s) changed.");
                                            if !skipped.is_empty() {
                                                msg.push_str(&format!(
                                                    " Pages {} are open for someone else in the session and were left as they are.",
                                                    skipped.join(", ")
                                                ));
                                            }
                                            app.dialog = Some(Dialog::Message(msg));
                                        }
                                        Ok(_) => {}
                                    }
                                }));
                                keep = false;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::ProjectProps {
                    name,
                    fields,
                    locations,
                    loaded_locations,
                    revisions,
                    loaded_revisions,
                    pdf_reports,
                    loaded_pdf_reports,
                    pdf_reports_unknown,
                    reserve,
                    loaded_reserve,
                    depth,
                    loaded_depth,
                    rail_reserve,
                    loaded_rail_reserve,
                    other,
                } => {
                    if let Some(o) = other.as_deref() {
                        ui.label(
                            RichText::new(format!("{} (not opened)", o.dir.display()))
                                .color(theme::Theme::of(ui.ctx()).muted),
                        );
                    }
                    egui::Grid::new("projprops")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Project name");
                            ui.add(egui::TextEdit::singleline(name).desired_width(300.0));
                            ui.end_row();
                            for (k, v) in fields.iter_mut() {
                                ui.label(wc_core::project::title_field_label(k));
                                ui.add(egui::TextEdit::singleline(v).desired_width(300.0));
                                ui.end_row();
                            }
                        });
                    ui.label(
                        RichText::new("These fields fill the title block on every page.")
                            .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Locations").strong());
                    let mut drop = None;
                    // A long list scrolls; OK and Cancel stay in view below it.
                    egui::ScrollArea::vertical()
                        .id_salt("projlocations-scroll")
                        .max_height(220.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("projlocations")
                                .num_columns(3)
                                .spacing([8.0, 6.0])
                                .show(ui, |ui| {
                                    for (k, (path, description)) in locations.iter_mut().enumerate() {
                                        ui.add(egui::TextEdit::singleline(path).hint_text("+L1").desired_width(100.0));
                                        ui.add(
                                            egui::TextEdit::singleline(description)
                                                .hint_text("What it is")
                                                .desired_width(250.0),
                                        );
                                        if ui.button("Remove").clicked() {
                                            drop = Some(k);
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    if let Some(k) = drop {
                        locations.remove(k);
                    }
                    if ui.button("Add location").clicked() {
                        locations.push((String::new(), String::new()));
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Revisions").strong());
                    let mut drop = None;
                    egui::ScrollArea::vertical()
                        .id_salt("projrevisions-scroll")
                        .max_height(180.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            egui::Grid::new("projrevisions")
                                .num_columns(5)
                                .spacing([8.0, 6.0])
                                .show(ui, |ui| {
                                    for h in ["Rev.", "Date", "Description", "By", ""] {
                                        ui.strong(h);
                                    }
                                    ui.end_row();
                                    for (k, r) in revisions.iter_mut().enumerate() {
                                        // A listed revision keeps its letter: its clouds carry it.
                                        let new = r.was.trim().is_empty();
                                        ui.add_enabled(
                                            new,
                                            egui::TextEdit::singleline(&mut r.letter).hint_text("A").desired_width(40.0),
                                        );
                                        ui.add(egui::TextEdit::singleline(&mut r.date).hint_text("2026-11-19").desired_width(90.0));
                                        ui.add(egui::TextEdit::singleline(&mut r.text).hint_text("What changed").desired_width(200.0));
                                        ui.add(egui::TextEdit::singleline(&mut r.author).desired_width(60.0));
                                        if ui.button("Remove").clicked() {
                                            drop = Some(k);
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    if let Some(k) = drop {
                        revisions.remove(k);
                    }
                    if ui.button("Add revision").clicked() {
                        revisions.push(state::RevisionRow::default());
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Reports in the PDF").strong());
                    let mut choose = pdf_reports.is_some();
                    if ui
                        .checkbox(&mut choose, "Print only these reports (otherwise every report with rows)")
                        .changed()
                    {
                        // The reports Export PDF prints now: the cut list only when chosen.
                        *pdf_reports = choose.then(|| {
                            wc_report::Kind::ALL
                                .into_iter()
                                .filter(|k| k.printed_unnamed())
                                .collect()
                        });
                    }
                    if !pdf_reports_unknown.is_empty() {
                        ui.colored_label(
                            theme::Theme::of(ui.ctx()).error,
                            format!(
                                "project.toml names no report {}; OK saves the choice shown here instead.",
                                pdf_reports_unknown.join(", ")
                            ),
                        );
                    }
                    if let Some(chosen) = pdf_reports.as_mut() {
                        ui.horizontal_wrapped(|ui| {
                            for k in wc_report::Kind::ALL {
                                let mut on = chosen.contains(&k);
                                if ui.checkbox(&mut on, report_title(k)).changed() {
                                    if on {
                                        chosen.push(k);
                                        // Printed in the usual order.
                                        chosen.sort_by_key(|c| wc_report::Kind::ALL.iter().position(|a| a == c));
                                    } else {
                                        chosen.retain(|c| *c != k);
                                    }
                                }
                            }
                        });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Cut list reserve per wire (mm)");
                        ui.add(egui::TextEdit::singleline(reserve).hint_text("0").desired_width(60.0))
                            .on_hover_text("Added to every wire's length on the cut list, for the loops at its two ends");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Wire duct depth (mm)");
                        ui.add(egui::TextEdit::singleline(depth).hint_text("60").desired_width(60.0))
                            .on_hover_text("How deep the wire ducts are, for how full they are (panel view, project check)");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Rail reserve (%)");
                        ui.add(egui::TextEdit::singleline(rail_reserve).hint_text("0").desired_width(60.0))
                            .on_hover_text("The share of each rail's length Arrange devices keeps free for later changes");
                    });
                    let rev_bad = other
                        .as_deref()
                        .or(self.open.as_ref())
                        .and_then(|o| o.revision_draft_problem(loaded_revisions, revisions));
                    let reserve_bad = parse_reserve(reserve).err();
                    // A depth left as loaded is not checked: a hand-edited one that is no
                    // depth (60 mm is taken) must not block other changes.
                    let depth_bad = (depth != loaded_depth).then(|| parse_depth(depth).err()).flatten();
                    let rail_bad = (rail_reserve != loaded_rail_reserve)
                        .then(|| parse_rail_reserve(rail_reserve).err())
                        .flatten();
                    let bad = wc_core::project::location_rows(locations)
                        .err()
                        .or(rev_bad)
                        .or(reserve_bad)
                        .or(depth_bad)
                        .or(rail_bad);
                    if let Some(why) = &bad {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, why);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!name.trim().is_empty() && bad.is_none(), egui::Button::new("OK"))
                            .clicked()
                        {
                            let n = name.clone();
                            let f = fields.clone();
                            // Untouched locations are left as the project has them now.
                            let l = (locations != loaded_locations).then(|| locations.clone());
                            let r = (revisions != loaded_revisions).then(|| revisions.clone());
                            let loaded = loaded_revisions.clone();
                            let pdf = pdf_choice_change(pdf_reports, loaded_pdf_reports, pdf_reports_unknown);
                            let panel = state::PanelSettings {
                                wire_reserve: (reserve != loaded_reserve).then(|| parse_reserve(reserve).ok()).flatten(),
                                duct_depth: (depth != loaded_depth).then(|| parse_depth(depth).ok()).flatten(),
                                rail_reserve: (rail_reserve != loaded_rail_reserve)
                                    .then(|| parse_rail_reserve(rail_reserve).ok())
                                    .flatten(),
                            };
                            // Another project's form saves that project, and only its project.toml
                            // changes (the project manager's Properties).
                            if let Some(mut o) = other.take() {
                                then = Some(Box::new(move |app: &mut App| {
                                    // The form writes the whole title block it loaded: a change
                                    // another program made to the project since is not written
                                    // over unasked.
                                    let done = unchanged_since_loaded(&o)
                                        .and_then(|()| {
                                            o.set_project_props_with(&n, &f, l.as_deref(), r.as_deref(), pdf, panel)
                                        })
                                        .and_then(|()| o.save().map(|_| ()));
                                    let note = match done {
                                        Ok(()) => format!("Saved the properties of {}", o.dir.display()),
                                        Err(e) => e,
                                    };
                                    match app.project_manager.as_mut() {
                                        Some(pm) => {
                                            pm.reload();
                                            pm.note = Some(note);
                                        }
                                        None => app.ed.message = note,
                                    }
                                }));
                                keep = false;
                                return;
                            }
                            then = Some(Box::new(move |app: &mut App| {
                                let Some(o) = app.open.as_mut() else {
                                    return;
                                };
                                // Checked again: a sync may have come in since the dialog was drawn.
                                if let Some(why) = r.as_deref().and_then(|r| o.revision_draft_problem(&loaded, r)) {
                                    app.ed.message = why;
                                } else if let Err(e) = o.set_project_props_with(&n, &f, l.as_deref(), r.as_deref(), pdf, panel) {
                                    app.ed.message = e;
                                }
                            }));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Cover {
                    name,
                    fields,
                    since,
                    before,
                    seen,
                } => {
                    if let Some(now) = self.open.as_ref().and_then(|o| o.props_if_changed(seen)) {
                        *name = now.name;
                        *fields = form_fields(&now.title_block);
                    }
                    let mut changed = false;
                    egui::Grid::new("cover")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Project name");
                            changed |= ui.add(egui::TextEdit::singleline(name).desired_width(300.0)).changed();
                            ui.end_row();
                            for (k, v) in fields.iter_mut() {
                                ui.label(wc_core::project::title_field_label(k));
                                changed |= ui.add(egui::TextEdit::singleline(v).desired_width(300.0)).changed();
                                ui.end_row();
                            }
                        });
                    if changed && let Some(o) = self.open.as_mut() {
                        o.set_project_props_live(name, fields);
                        *seen = o.history_count();
                    }
                    // The logo is its own undo step, taken at once (Cancel leaves it).
                    if let Some(o) = self.open.as_mut() {
                        ui.horizontal(|ui| {
                            ui.label("Logo");
                            let current = o.project.meta.logo.as_ref().map(|l| l.file.clone());
                            ui.label(
                                RichText::new(current.as_deref().unwrap_or("none"))
                                    .color(theme::Theme::of(ui.ctx()).muted),
                            );
                            if ui
                                .button("Logo...")
                                .on_hover_text("Pick a PNG or JPEG picture; it is copied into the project")
                                .clicked()
                                && let Some(src) = rfd::FileDialog::new()
                                    .set_title("Project logo")
                                    .add_filter("Pictures", &["png", "jpg", "jpeg"])
                                    .pick_file()
                            {
                                match o.set_logo_from(&src) {
                                    Ok(file) => self.ed.message = format!("Logo set to {file}"),
                                    Err(e) => self.ed.message = e,
                                }
                                *seen = o.history_count();
                            }
                            if current.is_some() && ui.button("Remove").clicked() {
                                o.remove_logo();
                                *seen = o.history_count();
                            }
                        });
                    }
                    ui.label(
                        RichText::new(
                            "Shown on the cover and in the title block of every page as you type. \
                             Add free text on the cover with the Text tool. Drag the logo on the \
                             cover to move it, or its bottom-right corner to size it.",
                        )
                        .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            if let Some(o) = self.open.as_mut() {
                                o.revert_live(*since, before);
                            }
                            keep = false;
                        }
                    });
                }
                Dialog::Template {
                    draft,
                    since,
                    before,
                    seen,
                } => {
                    // A change made elsewhere (an undo, the assistant) is shown in the form.
                    if let Some(o) = self.open.as_ref()
                        && o.history_count() != *seen
                    {
                        draft.clone_from(&o.project.meta.template);
                        *seen = o.history_count();
                    }
                    let keys = self
                        .open
                        .as_ref()
                        .map(|o| template_form::value_keys(&o.project))
                        .unwrap_or_default();
                    if template_form::show(ui, draft, &keys)
                        && let Some(o) = self.open.as_mut()
                    {
                        o.set_template_live(draft);
                        *seen = o.history_count();
                    }
                    ui.label(
                        RichText::new(
                            "Every page shows each change at once. The layout is kept in \
                             project.toml; a project on the built-in layout leaves it out.",
                        )
                        .color(theme::Theme::of(ui.ctx()).muted),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || escape {
                            if let Some(o) = self.open.as_mut() {
                                o.revert_template(*since, before);
                            }
                            keep = false;
                        }
                    });
                }
                Dialog::Racks {
                    draft,
                    since,
                    before,
                    seen,
                    warnings,
                } => {
                    // A change made elsewhere (an undo, the assistant) is shown in the form.
                    if let Some(o) = self.open.as_ref()
                        && o.history_count() != *seen
                    {
                        draft.clone_from(&o.project.meta.racks);
                        *seen = o.history_count();
                    }
                    if racks_form::show(ui, draft)
                        && let Some(o) = self.open.as_mut()
                    {
                        o.set_racks_live(draft);
                        *seen = o.history_count();
                    }
                    if let Some(o) = self.open.as_ref()
                        && warnings.as_ref().is_none_or(|(rev, _)| *rev != o.revision())
                    {
                        *warnings = Some((o.revision(), rack_warnings(o)));
                    }
                    let warnings = warnings.as_ref().map(|(_, w)| w.as_slice()).unwrap_or_default();
                    let t = theme::Theme::of(ui.ctx());
                    // Many cards can give many warnings: they scroll, so OK and Cancel stay
                    // on screen.
                    let height = (ui.ctx().screen_rect().height() * 0.15).min(140.0);
                    egui::ScrollArea::vertical()
                        .id_salt("rack-warnings")
                        .max_height(height)
                        .show(ui, |ui| {
                            for w in warnings {
                                ui.label(RichText::new(w).color(t.warning));
                            }
                        });
                    ui.label(
                        RichText::new(
                            "The PLC cards report shows each change at once. The racks are kept \
                             in project.toml.",
                        )
                        .color(t.muted),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || escape {
                            if let Some(o) = self.open.as_mut() {
                                o.revert_racks(*since, before);
                            }
                            keep = false;
                        }
                    });
                }
                Dialog::PageProps {
                    id,
                    number,
                    title,
                    size,
                    kind,
                    kind_loaded,
                    fields,
                    loaded,
                    template,
                    template_loaded,
                    error,
                } => {
                    let saved_blocks: Vec<String> = self
                        .open
                        .as_ref()
                        .map(|o| o.project.meta.saved_title_blocks.iter().map(|s| s.name.trim().to_owned()).collect())
                        .unwrap_or_default();
                    let project_fields = self
                        .open
                        .as_ref()
                        .map(|o| o.project.meta.title_block.clone())
                        .unwrap_or_default();
                    egui::Grid::new("pageprops")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Number");
                            ui.add(egui::TextEdit::singleline(number).desired_width(120.0));
                            ui.end_row();
                            ui.label("Title");
                            ui.add(egui::TextEdit::singleline(title).desired_width(300.0));
                            ui.end_row();
                            ui.label("Sheet size");
                            egui::ComboBox::from_id_salt("pagesize")
                                .selected_text(size.label())
                                .show_ui(ui, |ui| {
                                    for s in PageSize::NAMED {
                                        ui.selectable_value(size, s, s.label());
                                    }
                                    if !matches!(size, PageSize::Custom { .. }) {
                                        ui.selectable_value(size, custom_from(*size), "Custom size…");
                                    }
                                });
                            if let PageSize::Custom { width, height } = size {
                                ui.end_row();
                                ui.label("Custom size (mm)");
                                ui.horizontal(|ui| {
                                    let range = PageSize::MIN_MM..=PageSize::MAX_MM;
                                    ui.add(egui::DragValue::new(width).range(range.clone()).suffix(" wide"));
                                    ui.add(egui::DragValue::new(height).range(range).suffix(" high"));
                                });
                            }
                            ui.end_row();
                            ui.label("Page type");
                            egui::ComboBox::from_id_salt("pagekind")
                                .selected_text(kind.label())
                                .show_ui(ui, |ui| {
                                    for k in state::PageKind::all() {
                                        ui.selectable_value(kind, k, k.label());
                                    }
                                })
                                .response
                                .on_hover_text(
                                    "A line diagram shows devices again that schematic pages draw in detail; its symbols do not count as drawings in the project check. A graphic page holds drawings only: symbols and wires are refused on it. A report page is where the PDF prints that report, among the pages, instead of after them.",
                                );
                            ui.end_row();
                            if !saved_blocks.is_empty() || template.is_some() {
                                ui.label("Title block");
                                const PROJECT: &str = "The project's page template";
                                egui::ComboBox::from_id_salt("pagetemplate")
                                    .selected_text(template.as_deref().unwrap_or(PROJECT))
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(template, None, PROJECT);
                                        for name in &saved_blocks {
                                            ui.selectable_value(template, Some(name.clone()), name.as_str());
                                        }
                                    })
                                    .response
                                    .on_hover_text(
                                        "The frame's columns and the title block's boxes this page is drawn with: the project's page template, or one of the title blocks saved in the Library manager. Cross-references on the page count its columns.",
                                    );
                                ui.end_row();
                            }
                        });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Title block on this page").strong()).on_hover_text(
                        "Values here win over the project's on this page only. Leave a field empty to show the project's value (shown greyed).",
                    );
                    egui::Grid::new("pagefields")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            for (key, value) in fields.iter_mut() {
                                ui.label(wc_core::project::title_field_label(key));
                                let hint = project_fields.get(key.as_str()).map_or("", String::as_str);
                                ui.add(
                                    egui::TextEdit::singleline(value)
                                        .hint_text(hint)
                                        .desired_width(200.0),
                                );
                                ui.end_row();
                            }
                        });
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked()
                            && let Some(o) = self.open.as_mut()
                        {
                            let own = changed_fields(loaded, fields);
                            match confirm_page_props(
                                o,
                                &self.ed,
                                id,
                                number,
                                title,
                                *size,
                                (*kind != *kind_loaded).then_some(*kind),
                                &own,
                                (*template != *template_loaded).then_some(template.as_deref()),
                            )
                            {
                                Ok(i) => {
                                    self.ed.page = i;
                                    self.ed.view.fit = true;
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::PageFolder {
                    id,
                    rename,
                    new,
                    name,
                    error,
                } => {
                    let folders = self.open.as_ref().map(|o| o.project.page_folders()).unwrap_or_default();
                    let enter = ui
                        .horizontal(|ui| {
                            ui.label("Folder");
                            let r = ui.add(
                                egui::TextEdit::singleline(name)
                                    .hint_text(if *new || rename.is_some() { "such as Power" } else { "no folder" })
                                    .desired_width(220.0),
                            );
                            r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                        })
                        .inner;
                    if rename.is_none() && !*new && !folders.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for f in &folders {
                                if ui.small_button(f.as_str()).clicked() {
                                    *name = f.clone();
                                }
                            }
                        });
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        if (ui.button("OK").clicked() || enter)
                            && let Some(o) = self.open.as_mut()
                        {
                            match page_folder_ok(o, id, rename.as_deref(), *new, name) {
                                Ok((i, say)) => {
                                    if let Some(i) = i {
                                        self.ed.page = i;
                                    }
                                    if !say.is_empty() {
                                        self.ed.message = say;
                                    }
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() || escape {
                            keep = false;
                        }
                    });
                }
                Dialog::RenumberPages {
                    from,
                    shown,
                    prefix,
                    start,
                    step,
                    error,
                } => {
                    egui::Grid::new("renumber")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Prefix");
                            ui.add(
                                egui::TextEdit::singleline(prefix)
                                    .hint_text("such as =A1/")
                                    .desired_width(120.0),
                            );
                            ui.end_row();
                            ui.label("First number");
                            ui.add(egui::DragValue::new(start));
                            ui.end_row();
                            ui.label("Step");
                            ui.add(egui::DragValue::new(step).range(1..=1000));
                            ui.end_row();
                        });
                    if let Some((id, number)) = shown {
                        let mut only = from.is_some();
                        if ui
                            .checkbox(&mut only, format!("Only from page {number} on"))
                            .on_hover_text("The pages before it keep their numbers.")
                            .changed()
                        {
                            *from = only.then(|| id.clone());
                        }
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked()
                            && let Some(o) = self.open.as_mut()
                        {
                            let id = o.project.pages.get(self.ed.page).map(|p| p.id.clone());
                            match o.renumber_pages(from.as_deref(), prefix, *start, *step) {
                                Ok(_) => {
                                    // The page shown stays shown under its new number.
                                    if let Some(i) = id.and_then(|id| o.project.pages.iter().position(|p| p.id == id)) {
                                        self.ed.page = i;
                                    }
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Check(found) => {
                    let t = theme::Theme::of(ui.ctx());
                    if found.is_empty() {
                        ui.label("No problems found.");
                    }
                    let mut go: Option<(String, Option<String>)> = None;
                    egui::ScrollArea::vertical()
                        .max_height(ui.ctx().screen_rect().height() * 0.6)
                        .show(ui, |ui| {
                            egui::Grid::new("check")
                                .striped(true)
                                .spacing([12.0, 4.0])
                                .show(ui, |ui| {
                                    for f in found.iter() {
                                        let c = severity_colour(&t, f.severity);
                                        ui.label(RichText::new(f.severity.label()).color(c));
                                        let page = f
                                            .page_id
                                            .as_deref()
                                            .and_then(|id| self.open.as_ref().and_then(|o| o.project.page(id)))
                                            .map(|pg| pg.number.clone())
                                            .unwrap_or_default();
                                        ui.label(page);
                                        match &f.page_id {
                                            Some(pid) => {
                                                if ui.link(&f.message).on_hover_text("Show it").clicked() {
                                                    go = Some((pid.clone(), f.item.clone()));
                                                }
                                            }
                                            None => {
                                                ui.label(&f.message);
                                            }
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Check again").clicked()
                            && let Some(o) = self.open.as_ref()
                        {
                            *found = run_check(o);
                            self.check_follows_live = false;
                        }
                        if ui
                            .button("Rules…")
                            .on_hover_text("Add, change, reorder or delete the project's own check rules")
                            .clicked()
                        {
                            keep = false;
                            then = Some(Box::new(|app: &mut App| app.edit_rules()));
                        }
                        // Escape closes the list, as it does the other read-only dialogs.
                        if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                    if let Some((pid, item)) = go
                        && let Some(o) = self.open.as_ref()
                        && let Some(i) = o.project.pages.iter().position(|p| p.id == pid)
                    {
                        show_check_result(&mut self.ed, &o.project.pages[i], i, item);
                    }
                }
                Dialog::Reports(kind) => {
                    if let Some(o) = self.open.as_ref() {
                        let inputs = wc_report::Inputs {
                            project: &o.project,
                            symbols: &o.symbols,
                            parts: &o.parts,
                        };
                        ui.horizontal(|ui| {
                            for k in wc_report::Kind::ALL {
                                let label = report_title(k);
                                if ui.selectable_label(*kind == k, label).clicked() {
                                    *kind = k;
                                }
                            }
                        });
                        ui.separator();
                        let table = wc_report::build(*kind, &inputs);
                        report_table(ui, &table);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("Save as CSV…").clicked() {
                                let kind = *kind;
                                then = Some(Box::new(move |app: &mut App| app.ask(Pending::ReportCsv(kind, false))));
                            }
                            if ui
                                .button("Save as CSV for Excel (semicolon)…")
                                .on_hover_text("Semicolon-separated with a UTF-8 byte order mark, so Excel opens it in columns with æ ø å intact")
                                .clicked()
                            {
                                let kind = *kind;
                                then = Some(Box::new(move |app: &mut App| app.ask(Pending::ReportCsv(kind, true))));
                            }
                            if ui.button("Save as Excel").clicked() {
                                let path = o.dir.join("export").join(format!("{}.xlsx", kind.name()));
                                let res = std::fs::create_dir_all(o.dir.join("export"))
                                    .and_then(|()| table.to_xlsx())
                                    .and_then(|bytes| std::fs::write(&path, bytes));
                                self.ed.message = match res {
                                    Ok(()) => format!("Saved {}", path.display()),
                                    Err(e) => format!("Could not save {}: {e}", path.display()),
                                };
                            }
                            if ui
                                .button("Layout…")
                                .on_hover_text("Pick, order and rename the columns, sort and group the rows")
                                .clicked()
                            {
                                let k = *kind;
                                then = Some(Box::new(move |app: &mut App| app.edit_report_layout(k)));
                                keep = false;
                            }
                            if ui.button("Close").clicked() {
                                keep = false;
                            }
                            ui.label(
                                RichText::new(format!("{} rows", table.rows.len()))
                                    .color(theme::Theme::of(ui.ctx()).muted),
                            );
                        });
                    } else {
                        keep = false;
                    }
                }
                Dialog::ReportLayout { form, dir } => {
                    if let Some(o) = self.open.as_ref() {
                        // The form and preview scroll; OK and Cancel stay in view below them.
                        egui::ScrollArea::vertical()
                            .id_salt("reportlayout-scroll")
                            .max_height(ui.ctx().screen_rect().height() * 0.6)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                report_layout_form::show(ui, form);
                                // What the layout names that the report or the title block does
                                // not have, in the scroll area so OK and Cancel stay in view.
                                for p in form.problems(&o.project) {
                                    ui.colored_label(theme::Theme::of(ui.ctx()).warning, p);
                                }
                                ui.separator();
                                let inputs = wc_report::Inputs {
                                    project: &o.project,
                                    symbols: &o.symbols,
                                    parts: &o.parts,
                                };
                                let draft = form.layout();
                                let table = wc_report::build_with(form.kind, &inputs, draft.as_ref());
                                ui.label(RichText::new(&table.title).strong());
                                report_table(ui, &table);
                            });
                        let bad = form.problem();
                        if let Some(why) = &bad {
                            ui.colored_label(theme::Theme::of(ui.ctx()).error, why);
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(bad.is_none(), egui::Button::new("OK"))
                                .on_disabled_hover_text(bad.as_deref().unwrap_or_default())
                                .clicked()
                            {
                                let (form, dir) = (form.as_ref().clone(), dir.clone());
                                then = Some(Box::new(move |app: &mut App| {
                                    if let Err(e) = app.apply_report_layout(&form, &dir) {
                                        app.ed.message = e;
                                    }
                                }));
                                keep = false;
                            }
                            if ui.button("Built-in layout").on_hover_text("Clear the form to the report's own columns").clicked() {
                                **form = form.cleared();
                            }
                            if ui.button("Cancel").clicked() || escape {
                                let k = form.kind;
                                then = Some(Box::new(move |app: &mut App| app.dialog = Some(Dialog::Reports(k))));
                                keep = false;
                            }
                        });
                    } else {
                        keep = false;
                    }
                }
                Dialog::Text(at, text, focused) => {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(320.0));
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    ui.horizontal(|ui| {
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if (ui
                            .add_enabled(!text.trim().is_empty(), egui::Button::new("OK"))
                            .clicked()
                            || enter)
                            && !text.trim().is_empty()
                        {
                            self.add_text(*at, text);
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::Comment(at, text, focused) => {
                    ui.label(
                        RichText::new(format!("As {}", state::author_name())).color(theme::Theme::of(ui.ctx()).muted),
                    );
                    let r = ui.add(egui::TextEdit::multiline(text).desired_width(360.0).desired_rows(4));
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!text.trim().is_empty(), egui::Button::new("Add comment"))
                            .on_disabled_hover_text("Type the comment first.")
                            .clicked()
                        {
                            self.add_comment_at(*at, text);
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::BoxPin {
                    side,
                    offset,
                    name,
                    focused,
                    error,
                } => {
                    ui.label(format!("On the {} edge, {offset:.1} mm along it.", side_name(*side)));
                    let r = ui.add(
                        egui::TextEdit::singleline(name)
                            .hint_text("Connection point name")
                            .desired_width(240.0),
                    );
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    if let Some(e) = error.as_ref() {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, e);
                    }
                    ui.horizontal(|ui| {
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if ui.button("Add").clicked() || enter {
                            match self.ed.black_box.as_mut() {
                                Some(d) => match d.add_pin(*side, *offset, name) {
                                    Ok(()) => {
                                        self.ed.message = black_box_tool::hint(Some(d)).into();
                                        keep = false;
                                    }
                                    Err(e) => *error = Some(e),
                                },
                                None => keep = false,
                            }
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::BoxTag { tag, focused, error } => {
                    let pins = self.ed.black_box.as_ref().map_or(0, |d| d.pins.len());
                    ui.label(format!(
                        "{pins} connection point{}. The tag can be left empty.",
                        if pins == 1 { "" } else { "s" }
                    ));
                    let r = ui.add(egui::TextEdit::singleline(tag).hint_text("-A1").desired_width(240.0));
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    if let Some(e) = error.as_ref() {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, e);
                    }
                    ui.horizontal(|ui| {
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if ui.button("Put on page").clicked() || enter {
                            match self.add_black_box(tag) {
                                Ok(()) => keep = false,
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Back").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::ProjectPreview { other, ed } => {
                    if project_preview_ui(ui, other, ed, screen.height()) || escape {
                        keep = false;
                    }
                }
                Dialog::PageHistory(page, versions) => {
                    let t = theme::Theme::of(ui.ctx());
                    if versions.is_empty() {
                        ui.label(format!("Page {page} has no recorded versions yet."));
                        ui.label(
                            RichText::new("Record a version (Versions menu) to start its history.").color(t.muted),
                        );
                    }
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        for v in versions.iter() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&v.commit[..v.commit.len().min(8)])
                                        .monospace()
                                        .color(t.muted),
                                );
                                ui.label(RichText::new(&v.subject).strong());
                            });
                            ui.label(
                                RichText::new(format!("{}  ·  {}", v.author, wc_core::review::utc_date(v.time)))
                                    .color(t.muted)
                                    .small(),
                            );
                            for c in &v.changes {
                                ui.label(RichText::new(format!("   {c}")).small());
                            }
                            if v.changes.is_empty() {
                                ui.label(
                                    RichText::new("   no changes to symbols or wires")
                                        .small()
                                        .color(t.muted),
                                );
                            }
                            ui.add_space(6.0);
                        }
                    });
                    if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                }
                Dialog::WagoMarking {
                    kinds,
                    lines,
                    language,
                    strip,
                    strips,
                    level_separator,
                } => {
                    use wc_report::{Language, LineField, MarkerKind};
                    let field_label = |f: LineField| match f {
                        LineField::Marker => "Marker text",
                        LineField::Tag => "Tag",
                        LineField::Description => "Description",
                        LineField::Location => "Location",
                    };
                    ui.horizontal(|ui| {
                        ui.label("Markers");
                        for (k, on) in MarkerKind::ALL.iter().zip(kinds.iter_mut()) {
                            ui.checkbox(on, k.name());
                        }
                    });
                    egui::Grid::new("wago-marking")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Terminal strip");
                            egui::ComboBox::from_id_salt("wago-strip")
                                .selected_text(strip.clone().unwrap_or_else(|| "All strips".into()))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(strip, None, "All strips");
                                    for s in strips.iter() {
                                        ui.selectable_value(strip, Some(s.clone()), s);
                                    }
                                });
                            ui.end_row();
                            // A line is offered only after a chosen one, so the columns stay
                            // in order; clearing a line clears the ones after it.
                            let mut open_line = true;
                            for (n, line) in lines.iter_mut().enumerate() {
                                if !open_line {
                                    *line = None;
                                }
                                ui.label(format!("Line {}", n + 1));
                                ui.add_enabled_ui(open_line, |ui| {
                                    egui::ComboBox::from_id_salt(("wago-line", n))
                                        .selected_text(line.map_or("(none)", field_label))
                                        .show_ui(ui, |ui| {
                                            if n > 0 {
                                                ui.selectable_value(line, None, "(none)");
                                            }
                                            for f in LineField::ALL {
                                                ui.selectable_value(line, Some(f), field_label(f));
                                            }
                                        });
                                });
                                open_line = line.is_some();
                                ui.end_row();
                            }
                            ui.label("Language");
                            egui::ComboBox::from_id_salt("wago-language")
                                .selected_text(language.name())
                                .show_ui(ui, |ui| {
                                    for l in Language::ALL {
                                        ui.selectable_value(language, l, l.name());
                                    }
                                });
                            ui.end_row();
                            ui.label("Level separator");
                            ui.add(egui::TextEdit::singleline(level_separator).desired_width(60.0))
                                .on_hover_text(
                                    "Between the numbers of a multi-level terminal's levels on its one marker \
                                     (a terminal's level is its Level property)",
                                );
                            ui.end_row();
                        });
                    ui.weak(
                        "The marker text is a device's Marker property when it has one, otherwise its tag. \
                         With more than one line, smartScript maps the Line columns to the marker's lines.",
                    );
                    if strip.is_some() && kinds.iter().skip(1).any(|k| *k) {
                        ui.weak("The strip limits the terminals; the other kinds are exported in full.");
                    }
                    let none = !kinds.iter().any(|k| *k);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!none, egui::Button::new("Export")).clicked() {
                            let options = wc_report::MarkingOptions {
                                kinds: MarkerKind::ALL
                                    .into_iter()
                                    .zip(kinds.iter())
                                    .filter(|(_, on)| **on)
                                    .map(|(k, _)| k)
                                    .collect(),
                                lines: chosen_lines(lines),
                                language: *language,
                                strip: strip.clone(),
                                level_separator: level_separator.clone(),
                            };
                            then = Some(Box::new(move |app: &mut App| app.ask(Pending::Marking(options))));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::Parameters { snap, grid, osnap } => {
                    egui::Grid::new("parameters").num_columns(2).show(ui, |ui| {
                        ui.label("Snap step (mm)");
                        // Every step the preferences take; a valid step is shown and saved as it
                        // is, never pulled up to the field's own lower end.
                        ui.add(
                            egui::DragValue::new(snap)
                                .speed(0.1)
                                .range(prefs::MIN_TYPED_SNAP..=prefs::MAX_SNAP)
                                .clamp_existing_to_range(false),
                        );
                        ui.end_row();
                        ui.label("Grid spacing (mm)");
                        ui.add(egui::DragValue::new(grid).speed(0.5).range(prefs::GRID_LIMITS.0..=prefs::GRID_LIMITS.1));
                        ui.end_row();
                    });
                    ui.label("Object snap catches pins, and:");
                    ui.checkbox(&mut osnap.endpoints, "Endpoints");
                    ui.checkbox(&mut osnap.midpoints, "Midpoints");
                    ui.checkbox(&mut osnap.centres, "Circle and arc centres");
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            self.set_parameters(*snap, *grid);
                            self.prefs.set_object_snap_kinds(*osnap);
                            self.prefs.save();
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::GoToPage { text, focused, error } => {
                    ui.label("Page number, or a part of the page title:");
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(260.0));
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    if let Some(e) = error.as_ref() {
                        ui.colored_label(theme::Theme::of(ui.ctx()).error, e.as_str());
                    }
                    ui.horizontal(|ui| {
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if ui.add_enabled(!text.trim().is_empty(), egui::Button::new("Go")).clicked() || enter {
                            match self.go_to_page(text) {
                                Ok(()) => keep = false,
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::DeletePage(i) => {
                    let i = *i;
                    let what = self
                        .open
                        .as_ref()
                        .and_then(|o| o.project.pages.get(i))
                        .map(|p| {
                            format!(
                                "page {} \u{201c}{}\u{201d} with {} symbols and {} wires",
                                p.number,
                                p.title,
                                p.symbols.len(),
                                p.wires.len()
                            )
                        })
                        .unwrap_or_default();
                    // In a shared session too: undo there takes back this person's own change.
                    ui.label(format!("Delete {what}? Undo brings it back."));
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            if let Some(o) = self.open.as_mut() {
                                match o.delete_page(i) {
                                    Ok(next) => {
                                        self.ed.page = next;
                                        self.ed.selection.clear();
                                        self.ed.wire = None;
                                        self.ed.view.fit = true;
                                    }
                                    Err(e) => self.ed.message = e,
                                }
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Commit(msg, focused) => {
                    ui.label("What changed?");
                    let r = ui.add(egui::TextEdit::multiline(msg).desired_rows(3).desired_width(380.0));
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    ui.horizontal(|ui| {
                        // Enter starts a new line in the message; Ctrl+Enter records it.
                        let enter = r.has_focus() && ui.input(|i| pressed_with(i, Key::Enter, |m| m.command_only()));
                        if (ui
                            .add_enabled(!msg.trim().is_empty(), egui::Button::new("Commit"))
                            .on_disabled_hover_text("Describe what changed first.")
                            .clicked()
                            || enter)
                            && !msg.trim().is_empty()
                        {
                            let m = msg.trim().to_owned();
                            then = Some(Box::new(move |app: &mut App| app.commit(&m)));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::ImportPath {
                    kind,
                    target,
                    file,
                    lib,
                    error,
                } => {
                    ui.label(kind.title());
                    let (label, extensions) = kind.filter();
                    ui.label(format!("File ({label}: .{}), full path:", extensions.join(", .")));
                    let r = ui.add(egui::TextEdit::singleline(&mut file.text).desired_width(380.0));
                    let ask_lib = kind.needs_library() && target.is_none();
                    if ask_lib {
                        ui.label("Library folder for the parts:");
                        ui.add(egui::TextEdit::singleline(&mut lib.text).desired_width(380.0));
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        let go = ui.button("Import").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                        if go {
                            let folder = typed_library(ask_lib, lib);
                            match file.path().and_then(|f| folder.map(|l| (f, l))) {
                                Ok((f, _)) if !f.is_file() => *error = Some(format!("{} is not a file.", f.display())),
                                Ok((f, l)) => {
                                    let (kind, target) = (*kind, target.clone());
                                    let l = l.or_else(|| target.as_ref().map(|t| t.root.clone()));
                                    then = Some(Box::new(move |app: &mut App| {
                                        app.import_picked(kind, &f, l.as_deref(), target);
                                    }));
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::ImportOptions {
                    file,
                    lib,
                    target,
                    form,
                    error,
                    new_project,
                } => {
                    ui.label(form.kind.title());
                    ui.label(file.display().to_string());
                    if *new_project {
                        ui.label(new_project_note(file));
                    }
                    egui::Grid::new("import_options").num_columns(2).show(ui, |ui| {
                        if form.has(imports::Opt::Scale) {
                            ui.label("Scale").on_hover_text(
                                "The drawing's coordinates are multiplied by this to get mm: 1 for a drawing in mm, 10 for one in cm, 25.4 for one in inches",
                            );
                            ui.add(egui::TextEdit::singleline(&mut form.scale).desired_width(80.0));
                            ui.end_row();
                        }
                        if form.has(imports::Opt::Project) {
                            ui.label("Project")
                                .on_hover_text("The archive holds several projects; one is imported");
                            let shown = form.projects.get(form.project).cloned().unwrap_or_default();
                            egui::ComboBox::from_id_salt("import_swe_project")
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    for (k, name) in form.projects.iter().enumerate() {
                                        ui.selectable_value(&mut form.project, k, name);
                                    }
                                });
                            ui.end_row();
                            if let Some(note) = &form.projects_note {
                                ui.label("");
                                ui.label(RichText::new(note.as_str()).weak());
                                ui.end_row();
                            }
                        }
                        if form.has(imports::Opt::FirstPage) {
                            ui.label("First page number")
                                .on_hover_text("The first new page takes this number; the others follow it");
                            let numbered = !(form.kind == imports::Kind::Swe && form.keep_numbers);
                            ui.add_enabled(
                                numbered,
                                egui::TextEdit::singleline(&mut form.first_page).desired_width(80.0),
                            );
                            ui.end_row();
                            if form.kind == imports::Kind::Swe {
                                ui.label("");
                                ui.checkbox(&mut form.keep_numbers, "Keep the source's page numbers");
                                ui.end_row();
                            }
                        }
                        if form.has(imports::Opt::Library) {
                            ui.label("Symbol libraries and parts lists").on_hover_text(
                                "KiCad symbol libraries and parts lists inside the archive go into a library folder; without one they are listed, not imported",
                            );
                            egui::ComboBox::from_id_salt("import_archive_lib")
                                .selected_text(form.library_label(form.library))
                                .show_ui(ui, |ui| {
                                    for k in 0..=form.libraries.len() + 1 {
                                        let label = form.library_label(k);
                                        ui.selectable_value(&mut form.library, k, label);
                                    }
                                });
                            ui.end_row();
                            if form.other_library() {
                                ui.label("");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut form.library_folder.text)
                                            .hint_text("library folder")
                                            .desired_width(300.0),
                                    );
                                    if ui.button("Browse…").clicked() {
                                        let picked = if form.library_folder.is_empty() {
                                            pick_folder("Library folder", &file.display().to_string())
                                        } else {
                                            pick_folder_for("Library folder", &form.library_folder)
                                        };
                                        match picked {
                                            Picked::Path(d) => *error = form.library_folder.pick(d).err(),
                                            Picked::Failed(e) | Picked::Unsure(e) => {
                                                *error = Some(format!("{e} Type the library folder instead."));
                                            }
                                            Picked::Cancelled => {}
                                        }
                                    }
                                });
                                ui.end_row();
                            }
                        }
                        if form.has(imports::Opt::SymbolMap) {
                            ui.label("Symbol map").on_hover_text(
                                "Optional: a text file with one `source name = symbol id` per line, which gives a source block or macro a library symbol",
                            );
                            ui.horizontal(|ui| {
                                // The hint is cut short in a narrow field: it is the hover text too.
                                let hint = imports::symbol_map_hint();
                                ui.add(
                                    egui::TextEdit::singleline(&mut form.symbol_map.text)
                                        .hint_text(hint.as_str())
                                        .desired_width(300.0),
                                )
                                .on_hover_text(hint);
                                if ui.button("Browse…").clicked() {
                                    let start = file.parent().unwrap_or(file.as_path());
                                    match pick_open("Symbol map", start, ("Symbol map (text file)", &["txt", "map", "*"])) {
                                        Picked::Path(f) => *error = form.symbol_map.pick(f).err(),
                                        Picked::Failed(e) | Picked::Unsure(e) => {
                                            *error = Some(format!("{e} Type the symbol map's path instead."));
                                        }
                                        Picked::Cancelled => {}
                                    }
                                }
                            });
                            ui.end_row();
                        }
                    });
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Import").clicked() {
                            match form.options() {
                                Ok(options) => {
                                    // An archive's library folder is chosen here, a parts
                                    // import's before the file.
                                    let l = options.lib.clone().or_else(|| lib.clone());
                                    let target = form.library_target().cloned().or_else(|| target.clone());
                                    let (kind, f) = (form.kind, file.clone());
                                    let new_project = *new_project;
                                    then = Some(Box::new(move |app: &mut App| {
                                        if new_project {
                                            app.import_as_new(kind, &f, &options);
                                        } else {
                                            app.import_from(kind, &f, l.as_deref(), target, &options);
                                        }
                                    }));
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::AttachPath {
                    kind,
                    part,
                    file,
                    error,
                } => {
                    let (label, extensions) = kind.filter();
                    ui.label(format!("{} for {part}", kind.title()));
                    ui.label(format!("File ({label}: .{}), full path:", extensions.join(", .")));
                    let r = ui.add(egui::TextEdit::singleline(&mut file.text).desired_width(380.0));
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::Theme::of(ui.ctx()).error));
                    }
                    ui.horizontal(|ui| {
                        let go = ui.button("Attach").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                        if go {
                            match typed_file(file) {
                                Ok(f) => {
                                    let (kind, part) = (*kind, part.clone());
                                    then = Some(Box::new(move |app: &mut App| {
                                        if let Some(open) = app.open.as_mut() {
                                            app.ed.message = kind.apply(open, &part, &f);
                                        }
                                    }));
                                    keep = false;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::ImportParts { kind, targets, chosen } => {
                    ui.label(kind.title());
                    ui.horizontal(|ui| {
                        ui.label("Library folder");
                        let other = "Another folder…".to_owned();
                        let shown = |k: usize| targets.get(k).map_or_else(|| other.clone(), |t| t.label());
                        egui::ComboBox::from_id_salt("import_parts_lib")
                            .selected_text(shown(*chosen))
                            .show_ui(ui, |ui| {
                                for k in 0..=targets.len() {
                                    ui.selectable_value(chosen, k, shown(k));
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Choose the file and import…").clicked() {
                            let pending = Pending::Import(*kind, targets.get(*chosen).cloned());
                            then = Some(Box::new(move |app: &mut App| app.queue(pending)));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::ImportSymbols {
                    targets,
                    chosen,
                    replace,
                } => {
                    ui.label(
                        "Pick DXF, SVG, KiCad (.kicad_sym) or QElectroTech (.elmt) files. Each is read by its \
                         extension and its symbols are written into the library folder below.",
                    );
                    ui.horizontal(|ui| {
                        ui.label("Library folder");
                        let shown = |t: &import_symbols::ImportTarget| t.label();
                        egui::ComboBox::from_id_salt("import_lib")
                            .selected_text(targets.get(*chosen).map(shown).unwrap_or_default())
                            .show_ui(ui, |ui| {
                                for (k, t) in targets.iter().enumerate() {
                                    ui.selectable_value(chosen, k, shown(t));
                                }
                            });
                    });
                    ui.checkbox(replace, "Replace symbols already in the library")
                        .on_hover_text("Off: a symbol with the same id stays as it is, and the result lists it");
                    ui.horizontal(|ui| {
                        if ui.button("Choose files and import…").clicked()
                            && let Some(target) = targets.get(*chosen)
                            && let Some(files) = rfd::FileDialog::new()
                                .set_title("Import symbols")
                                .add_filter("Symbol files", import_symbols::EXTENSIONS)
                                .pick_files()
                        {
                            let target = target.clone();
                            let root = target.root.clone();
                            let replace = *replace;
                            then = Some(Box::new(move |app: &mut App| {
                                let out = import_symbols::import(&files, &root, replace);
                                if let Some(open) = app.open.as_mut() {
                                    // The project's own folder is listed first once something is in it.
                                    if !out.written.is_empty()
                                        && let Some(source) = target.declare
                                    {
                                        open.checkpoint();
                                        open.project.meta.libraries.insert(0, source);
                                        open.edited();
                                    }
                                    open.refresh_library();
                                }
                                app.ed.message =
                                    format!("Imported {} symbols, {} failed.", out.written.len(), out.failed.len());
                                app.dialog = Some(Dialog::Message(out.report(&root)));
                            }));
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::NewBranch(name, focused) => {
                    ui.label("Branch name (for example customer-changes):");
                    let r = ui.text_edit_singleline(name);
                    if !*focused {
                        r.request_focus();
                        *focused = true;
                    }
                    ui.horizontal(|ui| {
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if (ui
                            .add_enabled(!name.trim().is_empty(), egui::Button::new("Create and switch"))
                            .on_disabled_hover_text("Name the branch first.")
                            .clicked()
                            || enter)
                            && !name.trim().is_empty()
                        {
                            let n = name.trim().to_owned();
                            then = Some(Box::new(move |app: &mut App| app.branch(&n)));
                            keep = false;
                        }
                        else if enter {
                            // Enter on a blank name took the keyboard from the field: give it back.
                            r.request_focus();
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            keep = false;
                        }
                    });
                }
                Dialog::History(rows) => {
                    subway(ui, rows);
                    if ui.button("Close").clicked() {
                        keep = false;
                    }
                }
                Dialog::Library(items) => {
                    let t = theme::Theme::of(ui.ctx());
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        egui::Grid::new("libstatus")
                            .striped(true)
                            .num_columns(3)
                            .show(ui, |ui| {
                                for it in items.iter() {
                                    let (c, s) = library_state_look(&t, it.state);
                                    chrome::dot(ui, c);
                                    ui.label(RichText::new(&it.id).monospace());
                                    if it.state == wc_library::State::WrongId {
                                        // Names the source and the id its file declares.
                                        ui.label(format!("{s}: {}", it.changes.join("; ")));
                                    } else {
                                        ui.label(s);
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        if items.iter().any(|i| i.state == wc_library::State::Changed)
                            && ui.button("Take all newer versions").clicked()
                        {
                            then = Some(Box::new(|app: &mut App| app.run(Action::LibraryUpdate)));
                            keep = false;
                        }
                        if ui.button("Close").clicked() {
                            keep = false;
                        }
                    });
                }
            });
        if keep {
            self.dialog = Some(dialog);
        }
        if let Some(f) = then {
            f(self);
        }
        // The preview set aside for the save question is back in the same frame, so no key
        // pressed in the next one edits the project behind it.
        if self.dialog.is_none() {
            self.dialog = self.preview_behind.take();
        }
    }

    /// Print all pages and the reports, or (`current`) the page shown, with this user's Page
    /// setup and Print setup, and say how it went (#2075).
    fn print(&mut self, current: bool) {
        self.print_with(current, print::run);
    }

    /// [`App::print`], handing the command to `send` on a worker thread (#2128): the window
    /// shows "Printing…" and keeps drawing until [`App::poll_print`] takes the answer in.
    fn print_with(
        &mut self,
        current: bool,
        send: impl FnOnce(std::process::Command) -> Result<(), String> + Send + 'static,
    ) {
        let Some(open) = self.open.as_ref() else { return };
        if self.printing.is_some() {
            self.dialog = Some(Dialog::Message(
                "Not printed: the print sent before is still with the print command. Try again once it has answered."
                    .into(),
            ));
            return;
        }
        let page = current
            .then(|| open.project.pages.get(self.ed.page).map(|p| p.id.clone()))
            .flatten();
        match print_job(open, page, &self.prefs.page_setup, &self.prefs.print_setup) {
            Ok(job) => {
                self.printing = Some(print::Pending::start(move || job.send(send)));
                self.dialog = Some(Dialog::Printing);
            }
            Err(m) => self.dialog = Some(Dialog::Message(m)),
        }
    }

    /// The print command that runs: show its answer once it has ended (in place of
    /// "Printing…", or on the status line when another dialog was opened since), else ask for
    /// the next frame to look again.
    fn poll_print(&mut self, ctx: &egui::Context) {
        let Some(running) = self.printing.as_ref() else { return };
        let Some(r) = running.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        self.printing = None;
        let m = r.unwrap_or_else(|why| format!("Print failed: {why}"));
        match self.dialog {
            None | Some(Dialog::Printing) => self.dialog = Some(Dialog::Message(m)),
            Some(_) => self.ed.message = m,
        }
    }

    /// File > Print setup: open it at once and ask `lookup` (the system, in the app) for the
    /// printers on a worker thread; the list fills in when it answers (#2128). A lookup still
    /// running from an earlier open is kept and fills this one: a stalled one is not joined by
    /// another worker on each reopen.
    fn open_print_setup(&mut self, lookup: impl FnOnce() -> Result<Vec<String>, String> + Send + 'static) {
        if self.printer_lookup.is_none() {
            self.printer_lookup = Some(print::Pending::start(lookup));
        }
        self.dialog = Some(Dialog::PrintSetup {
            printer: self.prefs.print_setup.printer.clone(),
            found: Vec::new(),
            error: None,
            looking: true,
        });
    }

    /// The printer lookup that runs: fill Print setup's list once it has answered, else ask
    /// for the next frame to look again.
    fn poll_printer_lookup(&mut self, ctx: &egui::Context) {
        let Some(running) = self.printer_lookup.as_ref() else {
            return;
        };
        let Some(r) = running.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        self.printer_lookup = None;
        if let Some(Dialog::PrintSetup {
            found, error, looking, ..
        }) = self.dialog.as_mut()
        {
            *looking = false;
            match r.and_then(|r| r) {
                Ok(f) => *found = f,
                Err(why) => *error = Some(why),
            }
        }
    }

    /// Open the check rules dialog on the project's rules.
    fn edit_rules(&mut self) {
        if let Some(o) = self.open.as_ref() {
            let loaded = o.project.meta.rules.clone();
            self.dialog = Some(Dialog::Rules {
                rows: rules_form::rows_of(&loaded),
                loaded,
                dir: o.dir.clone(),
            });
        }
    }

    /// Open the layout dialog for report `kind` on the project's layout for it.
    fn edit_report_layout(&mut self, kind: wc_report::Kind) {
        if let Some(o) = self.open.as_ref() {
            let inputs = wc_report::Inputs {
                project: &o.project,
                symbols: &o.symbols,
                parts: &o.parts,
            };
            let builtin = wc_report::build_builtin(kind, &inputs).columns;
            self.dialog = Some(Dialog::ReportLayout {
                form: Box::new(report_layout_form::Form::new(
                    kind,
                    builtin,
                    wc_report::layout_for(&o.project, kind),
                )),
                dir: o.dir.clone(),
            });
        }
    }

    /// Keep the layout dialog's layout (one undo step) and show the report in it. As with
    /// [`App::apply_rules`], a layout changed in the project while the dialog was open keeps
    /// the dialog open on the draft, and another project open now gets nothing.
    fn apply_report_layout(&mut self, form: &report_layout_form::Form, dir: &std::path::Path) -> Result<(), String> {
        let layout = form.kept()?;
        let Some(o) = self.open.as_mut().filter(|o| o.dir == dir) else {
            return Err("The report layout was not kept: another project was opened while it was edited.".into());
        };
        let now = wc_report::layout_for(&o.project, form.kind).cloned();
        if form.edited() {
            if now != form.loaded {
                self.dialog = Some(Dialog::ReportLayout {
                    // Against the layout as it is now: OK keeps the draft whenever it differs
                    // from that one, even if it went back to the layout the dialog opened on.
                    form: Box::new(report_layout_form::Form {
                        initial: report_layout_form::Form::new(form.kind, form.builtin.clone(), now.as_ref()).layout(),
                        loaded: now,
                        ..form.clone()
                    }),
                    dir: dir.to_path_buf(),
                });
                return Err(
                    "The report layout changed while you edited it. Your edits are still open: OK keeps them in place of the new layout, Cancel keeps the new one."
                        .into(),
                );
            }
            o.set_report_layout(form.kind, layout);
        }
        self.dialog = Some(Dialog::Reports(form.kind));
        Ok(())
    }

    /// Show the project check, run now.
    fn show_check(&mut self) {
        if let Some(o) = self.open.as_ref() {
            self.check_follows_live = false;
            self.dialog = Some(Dialog::Check(run_check(o)));
        }
    }

    /// Keep the rules of the check rules dialog (one undo step), then show the check with
    /// them. Rows left as they were loaded leave the project's rules as they are now (the
    /// assistant may have changed them meanwhile). `dir` is the project the dialog opened on:
    /// when another one is open now, nothing is changed.
    fn apply_rules(
        &mut self,
        rows: &[rules_form::RuleRow],
        loaded: &[wc_core::check_rule::CheckRule],
        dir: &std::path::Path,
    ) -> Result<(), String> {
        let rules = rules_form::rules_of(rows)?;
        let Some(o) = self.open.as_mut().filter(|o| o.dir == dir) else {
            return Err("The rules were not kept: another project was opened while they were edited.".into());
        };
        // Compared as rows: a value the dialog does not write (a cable rule's max) is no edit.
        if rows != rules_form::rows_of(loaded) {
            // The rules changed since the dialog opened (the assistant, someone in a shared
            // session): the draft would put back what they changed. It stays open on the
            // rules as they are now, so OK again keeps the draft and Cancel theirs.
            if o.project.meta.rules != loaded {
                self.dialog = Some(Dialog::Rules {
                    rows: rows.to_vec(),
                    loaded: o.project.meta.rules.clone(),
                    dir: dir.to_path_buf(),
                });
                return Err(
                    "The check rules changed while you edited them. Your edits are still open: OK keeps them in place of the new rules, Cancel keeps the new rules."
                        .into(),
                );
            }
            o.set_check_rules(rules);
        }
        self.show_check();
        Ok(())
    }

    /// The name for a new project in `dir`: `name`, or the folder's name when it is blank.
    fn project_name(dir: &std::path::Path, name: &str) -> String {
        if name.is_empty() {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Project".into())
        } else {
            name.to_owned()
        }
    }

    /// New project, Create: as [`App::new_project`], except that a base project in a git
    /// repository is fetched on a thread of its own ([`App::fetch`]), with a note and Cancel,
    /// and the project opens once it is there.
    fn start_new_project(&mut self, dir: &std::path::Path, name: &str, base: Option<&str>) {
        // Checked before the project is made: it would open in place of this one.
        if self.held_by_symbol_edits("The project was not made") {
            return;
        }
        let Some(source) = base.filter(|b| wc_vcs::base::is_url(b)) else {
            self.new_project(dir, name, base);
            return;
        };
        if let Some(f) = &self.fetch {
            if f.made {
                self.dialog = None;
                self.ed.message = "The last new project is made and opens once the open project's work is done; create this one after that.".into();
            } else {
                // The running fetch keeps its note and Cancel.
                self.dialog = Some(Dialog::Fetching(f.source.clone()));
                self.ed.message = "A base project is being fetched already; wait for it or cancel it first.".into();
            }
            return;
        }
        let name = Self::project_name(dir, name);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let (tx, done) = std::sync::mpsc::channel();
        let (to, from, stop) = (dir.to_path_buf(), source.to_owned(), cancel.clone());
        std::thread::spawn(move || {
            let made = wc_vcs::base::create_from_base_until(&from, &to, &name, &wc_core::base::today(), &stop);
            let _ = tx.send(made.map(|_| ()).map_err(|e| match e {
                wc_vcs::Error::Cancelled => None,
                e => Some(e.to_string()),
            }));
        });
        self.fetch = Some(BaseFetch {
            dir: dir.to_path_buf(),
            source: source.to_owned(),
            was_open: self.open.as_ref().map(|o| o.dir.clone()),
            made: false,
            cancel,
            done,
        });
        self.dialog = Some(Dialog::Fetching(source.to_owned()));
    }

    /// Stop the base project being fetched: nothing is made.
    fn cancel_fetch(&mut self) {
        match &self.fetch {
            Some(f) if f.made => {
                self.ed.message =
                    "The new project is made already; it opens once the open project's work is done.".into();
            }
            Some(f) => {
                f.cancel.store(true, Ordering::Relaxed);
                self.ed.message = "Cancelling the new project…".into();
            }
            None => {}
        }
    }

    /// Take in the base project fetched for a new project, once it is there: the project opens,
    /// or the reason it could not be made shows. Until then the window keeps drawing.
    fn poll_fetch(&mut self, ctx: &egui::Context) {
        let Some(f) = self.fetch.as_mut() else { return };
        if !f.made {
            let failed = match f.done.try_recv() {
                Ok(Ok(())) => {
                    f.made = true;
                    None
                }
                Ok(Err(e)) => Some(e),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Some("the fetch stopped without an answer".into()))
                }
            };
            // Cancelled or failed: said at once, whatever else is open.
            if let Some(why) = failed {
                let Some(f) = self.fetch.take() else { return };
                let fetching = matches!(self.dialog, Some(Dialog::Fetching(_)));
                if fetching {
                    self.dialog = None;
                }
                match why {
                    None => self.ed.message = "Cancelled: the new project was not made.".into(),
                    Some(e) => {
                        let m = format!("Could not create the project in\n{}:\n{e}", f.dir.display());
                        if fetching || self.dialog.is_none() {
                            self.dialog = Some(Dialog::Message(m));
                        } else {
                            self.ed.message = m.replace('\n', " ");
                        }
                    }
                }
                return;
            }
        }
        // Made. The open project is not saved or replaced while something still works on it:
        // an assistant turn or command, an open dialog, or the symbol or terminal strip editor.
        // The new project waits until they are done, and Cancel is no longer offered.
        // An archive being written reads the open project's folder (#2093).
        if self.open_project_busy() {
            if matches!(self.dialog, Some(Dialog::Fetching(_))) {
                self.dialog = None;
            }
            self.ed.message = "The new project is made; it opens once the open project's work is done.".into();
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let Some(f) = self.fetch.take() else { return };
        if matches!(self.dialog, Some(Dialog::Fetching(_))) {
            self.dialog = None;
        }
        if self.open.as_ref().map(|o| &o.dir) != f.was_open.as_ref() {
            // Another project was opened meanwhile: it stays, and the new one waits.
            let recorded = record_new_project(&f.dir);
            self.prefs.remember(f.dir.clone());
            self.prefs.save();
            self.dialog = Some(Dialog::Message(match recorded {
                Ok(()) => format!(
                    "The new project is ready in\n{}\nOpen it from File, Open when you want it.",
                    f.dir.display()
                ),
                Err(e) => format!(
                    "The new project is in\n{}\nbut its first version could not be recorded:\n{e}",
                    f.dir.display()
                ),
            }));
        } else {
            self.finish_new_project(&f.dir, false);
        }
    }

    /// Create a project in `dir`: blank, or from the base project (folder or git URL) `base`.
    fn new_project(&mut self, dir: &std::path::Path, name: &str, base: Option<&str>) {
        let name = Self::project_name(dir, name);
        let made = match base {
            Some(b) => {
                wc_vcs::base::create_from_base(b, dir, &name, &wc_core::base::today()).map_err(|e| e.to_string())
            }
            None => wc_core::store::create(dir, &name).map_err(|e| e.to_string()),
        };
        if let Err(e) = made {
            self.dialog = Some(Dialog::Message(format!(
                "Could not create the project in\n{}:\n{e}",
                dir.display()
            )));
            return;
        }
        self.finish_new_project(dir, base.is_none());
    }

    /// After a project was made in `dir`: a blank one gets the starter library, then it is
    /// recorded as a first version and opened.
    fn finish_new_project(&mut self, dir: &std::path::Path, blank: bool) {
        // A base project brings its own library sources.
        let starter = if blank { add_starter_library(dir).err() } else { None };
        let recorded = record_new_project(dir);
        // The new project replaces the open one: keep its unsaved work first.
        if let Some(o) = self.open.as_mut()
            && o.dirty
            && let Err(e) = o.save()
        {
            let mut m = format!(
                "The new project is in\n{}\nbut the open project could not be saved first, so it stays open:\n{e}",
                dir.display()
            );
            if let Err(e) = recorded {
                m.push_str(&format!(
                    "\nThe new project's first version could not be recorded either:\n{e}"
                ));
            }
            self.dialog = Some(Dialog::Message(with_problems(m, starter)));
            return;
        }
        let mut prefs = std::mem::take(&mut self.prefs);
        self.open_dir(dir, &mut prefs);
        self.prefs = prefs;
        if let Some(Dialog::Unsaved(Leave::Open(asked))) = &self.dialog {
            // The open project's unsaved changes are asked about first: the question stays, and
            // the new project is not open yet. What to tell about it waits until it opens, which
            // rebuilds the editor and its status line (#1978).
            let mut told = recorded
                .err()
                .map(|e| format!("The new project is open, but its first version could not be recorded:\n{e}"));
            if let Some(starter) = starter {
                told = Some(match told {
                    Some(m) => format!("{m}\n{starter}"),
                    None => starter,
                });
            }
            self.after_open = told.map(|m| (asked.clone(), m));
            return;
        }
        if let Err(e) = recorded {
            self.dialog = Some(Dialog::Message(match self.dialog.take() {
                // Opening it failed too: both reasons show.
                Some(Dialog::Message(m)) => format!("{m}\nIts first version could not be recorded either:\n{e}"),
                _ => format!("The new project is open, but its first version could not be recorded:\n{e}"),
            }));
        }
        // The starter library's problem is told with whatever else is said, or on its own.
        if let Some(starter) = starter {
            match &mut self.dialog {
                Some(Dialog::Message(m)) => m.push_str(&format!("\n{starter}")),
                None => self.dialog = Some(Dialog::Message(starter)),
                // Another dialog stays (one that holds work keeps the unsaved changes from being
                // asked about, and the new project is not opened).
                Some(_) => {
                    self.ed.message = with_problems(std::mem::take(&mut self.ed.message), [starter])
                        .trim_start()
                        .to_owned();
                }
            }
        }
    }

    /// Whether a fetched base project may replace the open one now: not while a save waits for
    /// a typed value, which first goes into the project it was asked for, nor while a close is
    /// under way, which asks about the project open now. Nor while an Open waits for its file
    /// dialog: it asks about the project open now too, and once the dialog has run (or was
    /// cancelled) the fetch is taken up again. Nor while an assistant's open waits for a typed
    /// value (#1091).
    fn fetch_may_open(&self) -> bool {
        self.after_typed.is_empty()
            && !self.assistant.enter_typed
            && self.closing == Closing::No
            && !matches!(
                self.pending,
                Some(Pending::Open | Pending::OpenArchive | Pending::Unarchive(true))
            )
    }

    /// Insert a macro on the current page, selected so it can be dragged into place.
    /// Open the placeholders dialog on the project macro in `path`.
    fn edit_macro(&mut self, path: &std::path::Path) {
        self.dialog = Some(match macro_form::Form::open(path) {
            Ok(form) => Dialog::MacroEdit {
                form: Box::new(form),
                error: None,
            },
            Err(e) => Dialog::Message(format!("The macro could not be read:\n{e}")),
        });
    }

    /// Insert > Macro, From table…: ask for the table, then place the macro once per row on new
    /// pages and show the first of them.
    fn macro_from_table(&mut self, path: &std::path::Path, name: &str, default_set: Option<&str>) {
        let page = self.ed.page;
        let Some(open) = self.open.as_mut() else { return };
        let table = match pick_open("Table for the macro", &open.dir, ("Tables", &["csv", "txt", "xlsx"])) {
            Picked::Path(f) => f,
            Picked::Cancelled => return,
            Picked::Failed(e) | Picked::Unsure(e) => {
                self.dialog = Some(Dialog::Message(format!(
                    "{e}\nThe command line does the same: wiringcraft-cli macro generate <macro> --table <file>"
                )));
                return;
            }
        };
        let generated = open
            .parsed_table_rules()
            .and_then(|rules| open.generate_from_table_ruled(page, path, &table, default_set, &rules));
        match generated {
            Ok(done) => {
                if let Some(first) = done.pages.first()
                    && let Some(i) = open.project.pages.iter().position(|p| &p.id == first)
                {
                    self.ed.show_page(i);
                }
                self.ed.selection.clear();
                let pages = if done.pages.len() == 1 { "page" } else { "pages" };
                let joined = match done.joins {
                    0 => String::new(),
                    1 => ", joined by 1 wire".to_owned(),
                    n => format!(", joined by {n} wires"),
                };
                let joined = match done.breaks {
                    0 => joined,
                    1 => format!("{joined}, 1 rail carried over a break"),
                    n => format!("{joined}, {n} rails carried over a break"),
                };
                // Named by the macros placed: a table's macro column can pick others.
                self.ed.message = format!(
                    "{} on {} new {pages}{joined}.",
                    done.copies_text(str::to_owned),
                    done.pages.len()
                );
            }
            Err(e) => self.dialog = Some(Dialog::Message(format!("Could not place {name} from the table:\n{e}"))),
        }
    }

    fn insert_macro(&mut self, path: &std::path::Path, name: &str, value_set: Option<&str>) {
        let page = self.ed.page;
        let Some(open) = self.open.as_mut() else { return };
        match open.insert_macro(page, path, value_set) {
            Ok(items) if !items.is_empty() => {
                self.ed.set_tool(Tool::Select);
                let name = match value_set {
                    Some(set) => format!("{name} ({set})"),
                    None => name.to_owned(),
                };
                self.ed.message = format!("Inserted macro {name}: drag it into place.");
                self.ed.selection = items;
            }
            Ok(_) => self.ed.message = format!("Macro {name} is empty."),
            Err(e) => self.dialog = Some(Dialog::Message(format!("Could not insert {name}:\n{e}"))),
        }
    }

    fn commit(&mut self, msg: &str) {
        if self.assistant.command_running() {
            self.ed.message = "Recording a version waits until the assistant's command has finished.".into();
            return;
        }
        let Some(open) = self.open.as_mut() else { return };
        if let Err(e) = open.save() {
            self.dialog = Some(Dialog::Message(format!("Saving failed:\n{e}")));
            return;
        }
        let git = wc_vcs::Git::new(&open.dir);
        let res = if git.is_repo() { Ok(()) } else { git.init() }.and_then(|()| git.commit(msg));
        match res {
            Ok(Some(id)) => self.ed.message = format!("Recorded version {}.", id.get(..8).unwrap_or(&id)),
            Ok(None) => self.ed.message = "Nothing changed since the last version.".into(),
            Err(e) => self.dialog = Some(Dialog::Message(format!("Commit failed:\n{e}"))),
        }
        open.branch = git.current_branch().unwrap_or_default();
    }

    fn branch(&mut self, name: &str) {
        let Some(open) = self.open.as_mut() else { return };
        let git = wc_vcs::Git::new(&open.dir);
        // Switches too, keeping changes not yet recorded (a second `switch` would refuse them).
        match git.create_branch(name) {
            Ok(()) => {
                open.branch = name.to_owned();
                self.ed.message = format!("Now on branch {name}.");
            }
            Err(e) => self.dialog = Some(Dialog::Message(format!("Could not create the branch:\n{e}"))),
        }
    }
}

/// What the folder picker gave.
#[derive(Debug, Clone, PartialEq)]
enum Picked {
    Path(PathBuf),
    Cancelled,
    /// The picker could not open; the reason is for the dialog.
    Failed(String),
    /// No path, at once, and no error logged: the picker may never have shown, or the person
    /// cancelled very quickly. A fallback that only asks (a folder field) is fine; nothing is
    /// written on it.
    Unsure(String),
}

/// The system's folder picker, starting in `start` (or its nearest existing parent). Blocks the
/// window while open, like any modal dialog.
fn pick_folder(title: &str, start: &str) -> Picked {
    pick_folder_in(title, picker_start(start))
}

/// [`pick_folder`] for a folder field: a folder picked into it earlier starts the picker
/// exactly as picked (a name ending in a space included), typed text as [`pick_folder`] reads it.
fn pick_folder_for(title: &str, field: &prefs::FolderField) -> Picked {
    pick_folder_in(title, field_picker_start(field))
}

/// Where [`pick_folder_for`] opens for `field`.
fn field_picker_start(field: &prefs::FolderField) -> Option<PathBuf> {
    match field.path() {
        Ok(p) if !field.is_empty() => nearest_dir(&p),
        _ => picker_start(&field.text),
    }
}

#[cfg(test)]
thread_local! {
    /// What the next folder picker gives in a test, instead of showing the system's (#1092).
    static PICKED_FOLDER: std::cell::Cell<Option<Picked>> = const { std::cell::Cell::new(None) };
}

/// The system's folder picker, opening in `start` when given.
fn pick_folder_in(title: &str, start: Option<PathBuf>) -> Picked {
    #[cfg(test)]
    if let Some(p) = PICKED_FOLDER.take() {
        return p;
    }
    // On Linux rfd tries the desktop portal, then zenity; both are given their chance.
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(d) = start {
        dialog = dialog.set_directory(d);
    }
    applog::take_picker_errors();
    let shown = std::time::Instant::now();
    let r = dialog.pick_folder();
    match picker_outcome(r, shown.elapsed(), &applog::take_picker_errors()) {
        Picked::Failed(e) => Picked::Failed(format!("{e}{TYPE_INSTEAD}")),
        Picked::Unsure(e) => Picked::Unsure(format!("{e}{TYPE_INSTEAD}")),
        p => p,
    }
}

/// The system's save dialog, in `dir` when it exists, with `name` filled in and, when given,
/// only files of one kind shown. Blocks the window while open, like any modal dialog.
fn pick_save(title: &str, dir: &Path, name: &str, filter: Option<(&str, &[&str])>) -> Picked {
    let mut dialog = rfd::FileDialog::new().set_title(title).set_file_name(name);
    if let Some(d) = nearest_dir(dir) {
        dialog = dialog.set_directory(d);
    }
    if let Some((label, extensions)) = filter {
        dialog = dialog.add_filter(label, extensions);
    }
    applog::take_picker_errors();
    let shown = std::time::Instant::now();
    let r = dialog.save_file();
    picker_outcome(r, shown.elapsed(), &applog::take_picker_errors())
}

/// The system's file picker for one file of a kind, in `dir` or its nearest existing folder.
/// Blocks the window while open, like any modal dialog.
fn pick_open(title: &str, dir: &Path, filter: (&str, &[&str])) -> Picked {
    let mut dialog = rfd::FileDialog::new().set_title(title).add_filter(filter.0, filter.1);
    if let Some(d) = nearest_dir(dir) {
        dialog = dialog.set_directory(d);
    }
    applog::take_picker_errors();
    let shown = std::time::Instant::now();
    let r = dialog.pick_file();
    picker_outcome(r, shown.elapsed(), &applog::take_picker_errors())
}

/// File > Open's file dialog title (#2054).
const OPEN_TITLE: &str = "Open a WiringCraft project or another tool's project file";

/// File > Open's file type filters, in the order the dialog lists them: the first combines
/// the others (#2054). A project is picked by its `project.toml`; filters go by extension, so
/// any `.toml` shows and [`open_target`] refuses one with another name.
const OPEN_FILTERS: &[(&str, &[&str])] = &[
    ("All openable files", &["toml", "tewzip", "elk", "zip"]),
    ("WiringCraft project (project.toml)", &["toml"]),
    ("SolidWorks Electrical archive (*.tewzip)", &["tewzip"]),
    ("EPLAN project (*.elk, *.zip)", &["elk", "zip"]),
];

/// What File > Open does with what was picked in its file dialog ([`open_target`]).
#[derive(Debug, Clone, PartialEq)]
enum OpenTarget {
    /// The project in this folder: its `project.toml` was picked.
    Project(PathBuf),
    /// Another tool's project file, opened as File > Open archive does ([`App::open_archive`]).
    Archive(PathBuf),
    /// Not a file File > Open takes; the message lists the types it does.
    Refused(String),
}

/// What File > Open does with `picked` (#2054): a `project.toml` opens its folder, a
/// SolidWorks Electrical or EPLAN project file goes to File > Open archive (which tells an
/// EPLAN zip from another zip), and anything else is refused with the types listed. A folder
/// holding a `project.toml` (some pickers may hand one back) opens as before.
fn open_target(picked: &Path) -> OpenTarget {
    let project = wc_core::store::PROJECT_FILE;
    if picked.is_dir() && picked.join(project).is_file() {
        return OpenTarget::Project(picked.to_path_buf());
    }
    let name = picked
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case(project) {
        let dir = picked.parent().map(Path::to_path_buf).unwrap_or_default();
        return OpenTarget::Project(dir);
    }
    let ext = picked
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "tewzip" | "elk" | "zip") {
        return OpenTarget::Archive(picked.to_path_buf());
    }
    OpenTarget::Refused(format!(
        "{} is not a file WiringCraft opens. File > Open takes a WiringCraft project (the {project} in its folder), \
         a SolidWorks Electrical archive (.tewzip) or an EPLAN project (.elk, .zip).",
        picked.display()
    ))
}

#[cfg(test)]
thread_local! {
    /// What the next File > Open file dialog gives in a test, instead of showing the system's.
    static PICKED_OPEN: std::cell::Cell<Option<Picked>> = const { std::cell::Cell::new(None) };
}

/// File > Open's file dialog ([`OPEN_TITLE`], [`OPEN_FILTERS`]), in `dir` or its nearest
/// existing folder. Blocks the window while open, like any modal dialog.
fn pick_open_project(dir: &Path) -> Picked {
    #[cfg(test)]
    if let Some(p) = PICKED_OPEN.take() {
        return p;
    }
    let mut dialog = rfd::FileDialog::new().set_title(OPEN_TITLE);
    for (label, extensions) in OPEN_FILTERS {
        dialog = dialog.add_filter(*label, extensions);
    }
    if let Some(d) = nearest_dir(dir) {
        dialog = dialog.set_directory(d);
    }
    applog::take_picker_errors();
    let shown = std::time::Instant::now();
    let r = dialog.pick_file();
    picker_outcome(r, shown.elapsed(), &applog::take_picker_errors())
}

/// A file picker: [`pick_open`], or a stand-in for it in tests.
type PickOpen<'a> = &'a dyn Fn(&str, &Path, (&str, &[&str])) -> Picked;

/// The file to attach as `kind` to `part`, asked for with the file picker `pick` opening in
/// `dir`: the file, or where no picker can open (or one perhaps never showed) the form to type
/// its path in, with why; `None` when the person cancelled.
fn attach_target(kind: panels::Attach, part: &str, dir: &Path, pick: PickOpen<'_>) -> Option<Result<PathBuf, Dialog>> {
    match pick(kind.title(), dir, kind.filter()) {
        Picked::Path(f) => Some(Ok(f)),
        Picked::Failed(e) | Picked::Unsure(e) => Some(Err(Dialog::AttachPath {
            kind,
            part: part.to_owned(),
            file: prefs::FolderField::default(),
            error: Some(format!("{e} Type the file's path instead.")),
        })),
        Picked::Cancelled => None,
    }
}

/// The file typed in a path form, when it is one.
fn typed_file(field: &prefs::FolderField) -> Result<PathBuf, String> {
    let f = field.path()?;
    match std::fs::metadata(&f) {
        Ok(m) if m.is_file() => Ok(f),
        Ok(_) => Err(format!("{} is not a file.", f.display())),
        Err(e) => Err(format!("{}: {e}", f.display())),
    }
}

/// A save dialog: [`pick_save`], or a stand-in for it in tests.
type PickSave<'a> = &'a dyn Fn(&str, &Path, &str, Option<(&str, &[&str])>) -> Picked;

/// Where an export goes: the file picked in the save dialog `pick`, or `default` with a note
/// when the dialog could not open; `Err(None)` when the person cancelled, and `Err` with what
/// to say when the dialog closed at once without a file (perhaps a quick Cancel, so nothing is
/// written).
fn export_target(
    title: &str,
    default: &Path,
    filter: (&str, &[&str]),
    pick: PickSave<'_>,
) -> Result<(PathBuf, String), Option<String>> {
    let dir = default.parent().unwrap_or(default);
    let name = default
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match pick(title, dir, &name, Some(filter)) {
        Picked::Path(p) => Ok((p, String::new())),
        Picked::Failed(e) => Ok((
            default.to_path_buf(),
            format!("{e} So it goes to the usual place, {}.\n\n", default.display()),
        )),
        Picked::Unsure(e) => Err(Some(format!("{e} Nothing was written."))),
        Picked::Cancelled => Err(None),
    }
}

/// The WAGO marker export to the file asked for with the save dialog `pick`: the message it
/// leaves, or on Cancel the options dialog again, as it was set, to try again.
fn export_markers(open: &Open, options: &wc_report::MarkingOptions, pick: PickSave<'_>) -> Dialog {
    let default = wago_marking_file(open, options);
    match export_target("Export WAGO markers", &default, ("CSV list", &["csv"]), pick) {
        Ok((path, note)) => Dialog::Message(note + &export_wago_marking_to(open, options, &path)),
        Err(Some(why)) => Dialog::Message(why),
        Err(None) => wago_marking_dialog_with(open, options),
    }
}

/// A whole-project export to the file asked for with the save dialog `pick`: what it says, or
/// `None` when the person cancelled (nothing is written then, nor when the dialog closed at
/// once without a file).
fn export_whole(open: &Open, kind: Export, pick: PickSave<'_>) -> Option<String> {
    let (title, default, filter): (&str, PathBuf, (&str, &[&str])) = match &kind {
        Export::Pdf(_) => ("Export PDF", export_file(open, "pdf"), ("PDF", &["pdf"])),
        Export::Aml => (
            "Export AutomationML",
            export_file(open, "aml"),
            ("AutomationML", &["aml"]),
        ),
        Export::CutList => (
            "Export cut list",
            open.dir.join("export").join("cut-list.csv"),
            ("CSV list", &["csv"]),
        ),
        _ => (
            "Export for the WAGO configurator",
            open.dir.join("export").join("wago-configurator.csv"),
            ("CSV list", &["csv"]),
        ),
    };
    let (path, note) = match export_target(title, &default, filter, pick) {
        Ok(target) => target,
        Err(why) => return why,
    };
    let msg = match kind {
        Export::Pdf(langs) => export_pdf_to(open, &langs, &path),
        Export::Aml => export_aml_to(open, &path),
        Export::CutList => export_cut_list_to(open, &path),
        _ => export_wago_configurator_to(open, &path),
    };
    Some(note + &msg)
}

/// A report's CSV text: plain comma CSV, or for Excel (`excel`) `;`-separated with a leading
/// UTF-8 byte order mark, as `wiringcraft-cli report --sep ";"` writes it, so Excel in a
/// comma-decimal locale splits the columns and reads æ ø å right.
fn report_csv(table: &wc_report::Table, excel: bool) -> String {
    if excel {
        format!("\u{feff}{}", table.to_csv_with(';'))
    } else {
        table.to_csv()
    }
}

/// Write a file, making its folder first.
fn write_creating(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d)?;
    }
    // A link in the project's export folder (it may come with a cloned project) would have the
    // export overwrite whatever file it points to.
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other(format!(
            "{} is a symbolic link; nothing is written through it",
            path.display()
        )));
    }
    std::fs::write(path, bytes)
}

/// What [`pick_folder`] adds to its failure: callers with a folder field can take it.
const TYPE_INSTEAD: &str = " Type the folder instead.";

/// The usual place for a whole-project export: `export/<project name>.<extension>`.
fn export_file(open: &Open, extension: &str) -> PathBuf {
    let name: String = open
        .project
        .meta
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    let stem = if name.is_empty() { "project" } else { &name };
    open.dir.join("export").join(format!("{stem}.{extension}"))
}

/// The picker reports a failure the same way as Cancel. On Linux rfd logs it when the desktop
/// portal fails and then zenity does too (`errors`, see [`applog::take_picker_errors`]); a
/// portal failure alone is not one, since zenity then showed. Otherwise an answer quicker than
/// anyone can click means it never showed.
fn picker_outcome(r: Option<PathBuf>, open_for: std::time::Duration, errors: &[String]) -> Picked {
    const NO_PORTAL: &str = "The file picker could not open. On Linux it needs a desktop portal \
                             (xdg-desktop-portal) or zenity in a desktop session.";
    match r {
        Some(d) => Picked::Path(d),
        None if errors.iter().any(|e| e.contains("with zenity")) => {
            applog::warn(&format!(
                "folder picker: could not open after {open_for:?}: {}",
                errors.join("; ")
            ));
            Picked::Failed(NO_PORTAL.to_owned())
        }
        // Only when rfd logged nothing: a portal failure alone means zenity showed instead.
        // A very quick Cancel looks the same, so this is not taken for a failure to write on.
        None if errors.is_empty() && open_for < std::time::Duration::from_millis(150) => {
            applog::warn(&format!(
                "folder picker: no answer after {open_for:?}; maybe not opened"
            ));
            Picked::Unsure(
                "The file picker closed at once without a choice. If it did not show, it could not open: \
                 on Linux it needs a desktop portal (xdg-desktop-portal) or zenity in a desktop session."
                    .to_owned(),
            )
        }
        None => Picked::Cancelled,
    }
}

/// Where the folder picker opens for what is typed in a dialog: the projects folder for a blank
/// field, otherwise the same rule as the dialogs (a bare name is inside the projects folder),
/// then the nearest folder of that path that exists.
fn picker_start(typed: &str) -> Option<PathBuf> {
    // Text that cannot be used yet (a drive-relative path) opens the projects folder.
    let start = if typed.trim().is_empty() {
        prefs::projects_dir()
    } else {
        prefs::project_path(typed).unwrap_or_else(|_| prefs::projects_dir())
    };
    nearest_dir(&start)
}

/// The folder a picker opens in for `p`: `p` or its nearest folder that exists.
fn nearest_dir(p: &Path) -> Option<PathBuf> {
    p.ancestors()
        .find(|d| !d.as_os_str().is_empty() && d.is_dir())
        .map(Path::to_path_buf)
}

/// The window and taskbar icon (assets/icon, made by tools/gen_icon.py), built into the
/// program. An unreadable picture gives an empty icon, so the system default shows.
fn window_icon() -> egui::IconData {
    const PNG: &[u8] = include_bytes!("../../../assets/icon/wiringcraft-256.png");
    image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .map(|img| {
            let img = img.into_rgba8();
            let (width, height) = img.dimensions();
            egui::IconData {
                rgba: img.into_raw(),
                width,
                height,
            }
        })
        .unwrap_or_else(|e| {
            eprintln!("wiringcraft-app: the built-in icon could not be read ({e}); using the system default");
            egui::IconData::default()
        })
}

/// The main window: size (as it was last closed), title and icon.
fn main_viewport(window: &prefs::Window) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_inner_size(window.open_size())
        .with_min_inner_size(prefs::Window::MIN)
        .with_maximized(window.maximized)
        .with_title("WiringCraft")
        .with_icon(window_icon())
}

/// The library folder typed into the import form, when the form asks for one: a blank field is
/// refused rather than taken as the projects folder.
fn typed_library(ask: bool, field: &prefs::FolderField) -> Result<Option<PathBuf>, String> {
    if !ask {
        Ok(None)
    } else if field.is_empty() {
        Err("Type the library folder for the parts.".to_owned())
    } else {
        field.path().map(Some)
    }
}

/// The source to add to the project for a parts folder chosen outside its library list (with
/// "Another folder…" or the folder picker): None when `folder` is already one of `declared`
/// (compared as given and as canonical paths). Its name is the folder's name, made unique
/// among `declared`, since library proposals find their destination by name.
fn new_folder_source(
    project_dir: &Path,
    folder: &Path,
    declared: &[wc_core::project::LibrarySource],
) -> Option<wc_core::project::LibrarySource> {
    let same = |a: &Path, b: &Path| {
        a == b
            || matches!(
                (a.canonicalize(), b.canonicalize()),
                (Ok(x), Ok(y)) if x == y
            )
    };
    let listed = declared.iter().any(|d| {
        d.kind == "folder" && {
            let at = Path::new(&d.location);
            let at = if at.is_absolute() {
                at.to_path_buf()
            } else {
                project_dir.join(at)
            };
            same(&at, folder)
        }
    });
    if listed {
        return None;
    }
    let base = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "parts".to_owned());
    let taken = |n: &str| declared.iter().any(|d| d.name == n);
    let name = std::iter::once(base.clone())
        .chain((2..).map(|k| format!("{base}-{k}")))
        .find(|n| !taken(n))
        .unwrap_or(base);
    Some(wc_core::project::LibrarySource {
        name,
        kind: "folder".into(),
        location: folder.display().to_string(),
        reference: None,
    })
}

/// Where imported symbols or parts can go: the project's own library folder first, then its
/// other library folders ([`import_symbols::targets`]).
fn library_targets(lib: &wc_library::Library, open: &Open) -> Vec<import_symbols::ImportTarget> {
    let taken: Vec<String> = open.project.meta.libraries.iter().map(|l| l.name.clone()).collect();
    import_symbols::targets(&open.dir, folder_targets(lib, open), &taken)
}

/// The project's library folders that symbols can be written into, in the project's order (the
/// first is its own). Only folders: a git source is a cache that the next sync overwrites. Each
/// source is paired with its declaration by position (`Library::open` keeps the order), so a git
/// source sharing a folder's name is never offered.
fn folder_targets(lib: &wc_library::Library, open: &Open) -> Vec<symbol_editor::Target> {
    lib.sources
        .iter()
        .zip(&open.project.meta.libraries)
        .filter(|(_, decl)| decl.kind == "folder")
        .map(|(s, _)| (s.name.clone(), s.root.clone()))
        .collect()
}

/// The starter symbol library: `library/` beside the executable or in the source tree.
fn starter_library() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../library");
    find_library(exe.as_deref().and_then(Path::parent), &source)
}

/// The first `library/` with a `symbols` folder: next to the program (Windows install, download
/// folder), the Linux package layout (/usr/bin -> /usr/share/wiringcraft), the macOS app bundle
/// (Contents/MacOS -> Contents/Resources), then the source checkout this was built from.
fn find_library(exe_dir: Option<&Path>, source: &Path) -> Option<PathBuf> {
    let candidates = [
        exe_dir.map(|d| d.join("library")),
        exe_dir.map(|d| d.join("../share/wiringcraft/library")),
        exe_dir.map(|d| d.join("../Resources/library")),
        Some(source.to_path_buf()),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|d| d.join("symbols").is_dir())
        .and_then(|d| d.canonicalize().ok())
}

/// The text colour for a Check finding. Interface tokens only: the sheet colours are tuned
/// for the white paper and fade on the dark window.
fn severity_colour(t: &theme::Theme, severity: wc_report::Severity) -> egui::Color32 {
    match severity {
        wc_report::Severity::Error => t.error,
        wc_report::Severity::Warning => t.warning,
        wc_report::Severity::Note => t.muted,
    }
}

/// The dot colour and words for a pinned library item in the Library status dialog.
fn library_state_look(t: &theme::Theme, state: wc_library::State) -> (egui::Color32, &'static str) {
    match state {
        wc_library::State::UpToDate => (t.success, "up to date"),
        wc_library::State::Changed => (t.warning, "newer in library"),
        wc_library::State::NotLocked => (t.accent, "not pinned"),
        wc_library::State::GoneFromLibrary => (t.error, "gone from library"),
        wc_library::State::WrongId => (t.error, "library file has another id"),
    }
}

#[cfg(test)]
mod status_colour_tests {
    use super::{library_state_look, severity_colour, theme};

    fn luminance(c: eframe::egui::Color32) -> f32 {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn contrast(a: eframe::egui::Color32, b: eframe::egui::Color32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn status_colours_stay_readable_on_the_window_in_both_modes() {
        use wc_library::State;
        use wc_report::Severity;
        for dark in [false, true] {
            let t = theme::Theme::new(dark);
            let states = [
                State::UpToDate,
                State::Changed,
                State::NotLocked,
                State::GoneFromLibrary,
                State::WrongId,
            ];
            for s in states {
                let (c, _) = library_state_look(&t, s);
                assert!(contrast(c, t.surface) >= 3.0, "{s:?} dot in dark={dark}");
            }
            for s in [Severity::Error, Severity::Warning, Severity::Note] {
                let c = severity_colour(&t, s);
                assert!(contrast(c, t.surface) >= 3.0, "{s:?} text in dark={dark}");
            }
            // The interface tokens, not the sheet colours they replaced.
            assert_eq!(severity_colour(&t, Severity::Warning), t.warning);
            assert_eq!(severity_colour(&t, Severity::Note), t.muted);
            assert_eq!(library_state_look(&t, State::UpToDate).0, t.success);
            assert_eq!(library_state_look(&t, State::NotLocked).0, t.accent);
            assert_eq!(library_state_look(&t, State::Changed).0, t.warning);
        }
    }
}

/// The version history drawn as a subway map: one coloured line per branch lane.
fn subway(ui: &mut egui::Ui, rows: &[wc_vcs::subway::Row]) {
    const LINES: [egui::Color32; 6] = [
        egui::Color32::from_rgb(0xd3, 0x3f, 0x2f),
        egui::Color32::from_rgb(0x1f, 0x6f, 0xc5),
        egui::Color32::from_rgb(0x2a, 0x9d, 0x4b),
        egui::Color32::from_rgb(0xe0, 0x9a, 0x00),
        egui::Color32::from_rgb(0x8a, 0x3f, 0xc2),
        egui::Color32::from_rgb(0x12, 0x9a, 0xa0),
    ];
    let lane_w = 18.0;
    let row_h = 26.0;
    let lanes = rows
        .iter()
        .flat_map(|r| std::iter::once(r.lane).chain(r.edges.iter().map(|e| e.lane)))
        .max()
        .unwrap_or(0)
        + 1;
    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        let width = lanes as f32 * lane_w + 420.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rows.len() as f32 * row_h), egui::Sense::hover());
        let p = ui.painter();
        let at = |lane: usize, row: usize| {
            Pos2::new(
                rect.min.x + 10.0 + lane as f32 * lane_w,
                rect.min.y + row_h / 2.0 + row as f32 * row_h,
            )
        };
        let colour = |lane: usize| LINES.get(lane % LINES.len()).copied().unwrap_or(egui::Color32::GRAY);
        for (i, r) in rows.iter().enumerate() {
            for e in &r.edges {
                let a = at(r.lane, i);
                let b = at(e.lane, i + 1);
                let c = at(e.lane, e.to_row.saturating_sub(1).max(i + 1));
                let d = at(rows.get(e.to_row).map(|t| t.lane).unwrap_or(e.lane), e.to_row);
                p.add(egui::Shape::line(
                    vec![a, b, c, d],
                    Stroke::new(4.0_f32, colour(e.lane)),
                ));
            }
        }
        for (i, r) in rows.iter().enumerate() {
            let c = at(r.lane, i);
            p.circle_filled(c, 6.0, egui::Color32::WHITE);
            p.circle_stroke(c, 6.0, Stroke::new(3.0_f32, colour(r.lane)));
            let mut label = String::new();
            for name in &r.commit.refs {
                label.push_str(&format!("[{name}] "));
            }
            label.push_str(&r.commit.subject);
            let x = rect.min.x + 10.0 + lanes as f32 * lane_w + 8.0;
            let font = egui::FontId::proportional(13.0);
            let tc = if r.commit.head {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().text_color()
            };
            p.text(Pos2::new(x, c.y), egui::Align2::LEFT_CENTER, label, font, tc);
        }
    });
}

/// The project check, with the check rules of the project's library sources as they are now.
/// A used part whose library copy is there but cannot be read is reported with the reason.
fn run_check(open: &Open) -> Vec<wc_report::Finding> {
    wc_report::check_with_unreadable(
        &wc_report::Inputs {
            project: &open.project,
            symbols: &open.symbols,
            parts: &open.parts,
        },
        &wc_library::library_rules(&open.dir, &open.project),
        &state::unreadable_parts(&open.dir, &open.project, &open.parts),
    )
}

/// The reports Export PDF prints: the project's choice (Project properties, or
/// `wiringcraft-cli pdf-reports`) in its order, else every report. A name the app does not know is
/// passed over. Only reports with rows are printed.
fn pdf_report_kinds(meta: &wc_core::project::ProjectMeta) -> Vec<wc_report::Kind> {
    pdf_report_choice(meta).0
}

/// The Wire values by potential dialog, opened with `specs`.
fn potential_specs_dialog(specs: &[wc_core::potential_spec::PotentialSpec]) -> Dialog {
    Dialog::PotentialSpecs {
        rows: potential_rows(specs),
        overwrite: false,
        loaded: specs.to_vec(),
    }
}

/// The potential table as the Wire values by potential dialog edits it.
fn potential_rows(specs: &[wc_core::potential_spec::PotentialSpec]) -> Vec<[String; 6]> {
    specs
        .iter()
        .map(|s| {
            let mut row: [String; 6] = Default::default();
            let [name, values @ ..] = &mut row;
            *name = s.potential.clone();
            for (cell, v) in values.iter_mut().zip(s.spec.parts()) {
                *cell = v.clone().unwrap_or_default();
            }
            row
        })
        .collect()
}

/// The dialog's rows as the table: values trimmed, empty ones none, and rows left wholly empty
/// dropped.
fn potential_specs_of(rows: &[[String; 6]]) -> Vec<wc_core::potential_spec::PotentialSpec> {
    rows.iter()
        .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
        .map(|[name, values @ ..]| {
            let mut spec = wc_core::WireSpec::default();
            for (part, cell) in spec.parts_mut().into_iter().zip(values) {
                *part = wc_core::WireSpec::value(cell);
            }
            wc_core::potential_spec::PotentialSpec {
                potential: name.trim().to_owned(),
                spec,
            }
        })
        .collect()
}

/// The project's cut list reserve as the Project properties field shows it: empty for none.
fn reserve_text(reserve: Option<f64>) -> String {
    reserve.map(|r| r.to_string()).unwrap_or_default()
}

/// The Project properties reserve field as typed: empty for none, else a length of 0 mm or
/// more (a decimal comma is read as a point).
fn parse_reserve(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.replace(',', ".").parse::<f64>() {
        Ok(mm) if mm.is_finite() && mm >= 0.0 => Ok(Some(mm)),
        _ => Err(format!(
            "Cut list reserve {text:?}: give a length in mm, 0 or more, or leave it empty."
        )),
    }
}

/// The Project properties duct depth field as typed: empty for none (60 mm), else a depth above
/// 0 mm (a decimal comma is read as a point).
fn parse_depth(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.replace(',', ".").parse::<f64>() {
        Ok(mm) if mm.is_finite() && mm > 0.0 => Ok(Some(mm)),
        Ok(_) => Err(format!(
            "Wire duct depth {text:?}: give a depth in mm above 0, or leave it empty for 60 mm."
        )),
        Err(e) => Err(format!(
            "Wire duct depth {text:?} is no number ({e}): give a depth in mm above 0, or leave it empty for 60 mm."
        )),
    }
}

/// The Project properties rail reserve field as typed: empty for none, else a percentage of at
/// least 0 and below 100 (a decimal comma is read as a point).
fn parse_rail_reserve(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.replace(',', ".").parse::<f64>() {
        Ok(pct) if pct.is_finite() && (0.0..100.0).contains(&pct) => Ok(Some(pct)),
        Ok(_) => Err(format!(
            "Rail reserve {text:?}: give a percentage of at least 0 and below 100, or leave it empty."
        )),
        Err(e) => Err(format!(
            "Rail reserve {text:?} is no number ({e}): give a percentage of at least 0 and below 100, or leave it empty."
        )),
    }
}

/// The reports `meta.pdf_reports` names, as [`pdf_report_kinds`] takes them, and the names
/// that are no report (a hand-edited `project.toml`), which Export PDF refuses.
fn pdf_report_choice(meta: &wc_core::project::ProjectMeta) -> (Vec<wc_report::Kind>, Vec<String>) {
    // The cut list, the duct fill and the power loss print only when they are named.
    let unnamed = || wc_report::Kind::ALL.into_iter().filter(|k| k.printed_unnamed());
    let Some(names) = &meta.pdf_reports else {
        return (unnamed().collect(), Vec::new());
    };
    let mut out = Vec::new();
    let mut unknown = Vec::new();
    for n in names {
        let kinds = match n.trim() {
            "all" => unnamed().collect(),
            n => match wc_report::Kind::parse(n) {
                Some(k) => vec![k],
                None => {
                    unknown.push(format!("{n:?}"));
                    Vec::new()
                }
            },
        };
        for k in kinds {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    (out, unknown)
}

/// What Project properties' OK passes for the PDF report choice
/// ([`state::Open::set_project_props_with`]): `None` leaves the stored choice alone, which it
/// does while the choice shown is the one loaded, unless the stored one names no report
/// (`unknown`): that is replaced by the choice shown.
fn pdf_choice_change(
    shown: &Option<Vec<wc_report::Kind>>,
    loaded: &Option<Vec<wc_report::Kind>>,
    unknown: &[String],
) -> Option<Option<Vec<String>>> {
    (shown != loaded || !unknown.is_empty()).then(|| {
        shown
            .as_ref()
            .map(|ks| ks.iter().map(|k| k.name().to_owned()).collect())
    })
}

fn report_title(k: wc_report::Kind) -> &'static str {
    match k {
        wc_report::Kind::Parts => "Parts",
        wc_report::Kind::Devices => "Devices",
        wc_report::Kind::Wires => "Wires",
        wc_report::Kind::Nets => "Nets",
        wc_report::Kind::Terminals => "Terminals",
        wc_report::Kind::Cables => "Cables",
        wc_report::Kind::Plc => "PLC I/O",
        wc_report::Kind::PlcCards => "PLC cards",
        wc_report::Kind::Contents => "Contents",
        wc_report::Kind::Locations => "Locations",
        wc_report::Kind::Networks => "Networks",
        wc_report::Kind::CutList => "Cut list",
        wc_report::Kind::DuctFill => "Duct fill",
        wc_report::Kind::RailFill => "Rail fill",
        wc_report::Kind::PanelDevices => "Panel devices",
        wc_report::Kind::PowerLoss => "Power loss",
        wc_report::Kind::Mounting => "Mounting material",
    }
}

/// A report as a striped grid that scrolls both ways.
fn report_table(ui: &mut egui::Ui, t: &wc_report::Table) {
    let theme = theme::Theme::of(ui.ctx());
    egui::ScrollArea::both()
        .max_height(ui.ctx().screen_rect().height() * 0.6)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if t.rows.is_empty() {
                ui.label(RichText::new("Nothing to list yet.").color(theme.muted));
                return;
            }
            egui::Grid::new(("report", t.title.as_str()))
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    for c in &t.columns {
                        ui.label(RichText::new(c).strong());
                    }
                    ui.end_row();
                    for r in &t.rows {
                        for c in r {
                            ui.label(c);
                        }
                        ui.end_row();
                    }
                });
        });
}

/// The moves of the arrow keys pressed this frame without modifiers, in order: `step`
/// millimetres a press, y pointing down the page. Each press (or key repeat) is one move, and
/// each key event's own modifiers decide whether it is a nudge.
fn arrow_steps(i: &egui::InputState, step: f64) -> Vec<wc_core::geom::Point> {
    i.events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if modifiers.is_none() => match key {
                Key::ArrowLeft => Some((-step, 0.0)),
                Key::ArrowRight => Some((step, 0.0)),
                Key::ArrowUp => Some((0.0, -step)),
                Key::ArrowDown => Some((0.0, step)),
                _ => None,
            },
            _ => None,
        })
        .map(|(x, y)| wc_core::geom::Point::new(x, y))
        .collect()
}

/// Puts the cursor in `field` in the first frame a dialog shows it, as a person opening the
/// dialog expects to type straight away. Remembered per field: a field seen in the previous
/// frame keeps whatever focus the person gave it; one not seen then is a dialog just opened.
fn focus_on_open(ui: &egui::Ui, field: &egui::Response) {
    let key = field.id.with("seen in pass");
    let pass = ui.ctx().cumulative_pass_nr();
    let seen: Option<u64> = ui.data(|d| d.get_temp(key));
    if seen.is_none_or(|s| s + 1 < pass) {
        field.request_focus();
    }
    ui.data_mut(|d| d.insert_temp(key, pass));
}

/// A project's title-block fields as form rows: the standard fields first (empty when not
/// set), then any others the project has.
/// Whether `a` saves the open project: what was typed in a field and not entered yet is
/// entered first.
fn saves_project(a: Action) -> bool {
    matches!(a, Action::Save | Action::SaveAs | Action::NewProject)
}

/// Add the panel layout `make` builds from a free id (`panel<n>`) and its `n`, as one undo
/// step, and show it: New panel layout and Copy panel layout.
fn add_panel(open: &mut Open, ed: &mut Editor, make: impl FnOnce(String, usize) -> wc_core::panel::Panel) {
    open.checkpoint();
    let n = (1..)
        .find(|n| !open.project.panels.iter().any(|p| p.id == format!("panel{n}")))
        .unwrap_or(1);
    let id = format!("panel{n}");
    open.project.panels.push(make(id.clone(), n));
    open.project.panels.sort_by(|a, b| a.id.cmp(&b.id));
    ed.panel = open.project.panels.iter().position(|p| p.id == id);
    ed.panel_pick = None;
    ed.view.fit = true;
}

/// A value typed in a field (a Properties field, say) is entered when the field is left or on
/// Enter. When this frame's actions save the project, open another one (which asks about
/// unsaved changes, #1019), close it or the window, or copy the panel layout shown, while a field still has the keyboard (Ctrl+S typed in it), that
/// action and those after it are taken out of `actions` and returned, to wait one frame: the
/// field keeps the keyboard for this frame, so text typed in the same frame as Ctrl+S still
/// reaches it. `App::update` takes them up in the next frame
/// with [`enter_typed_value`] (#932).
fn wait_for_typed_value(ctx: &egui::Context, actions: &mut Vec<Action>, float_typing: bool) -> Vec<Action> {
    // Copy panel layout copies the layout as the project has it, so a value typed in its
    // fields is entered first.
    let Some(at) = actions.iter().position(|a| {
        saves_project(*a)
            || matches!(
                *a,
                Action::Open | Action::CopyPanel | Action::CloseProject | Action::Exit
            )
    }) else {
        return Vec::new();
    };
    // `float_typing`: a field in a floating panel's own window has the keyboard.
    if ctx.memory(|m| m.focused()).is_none() && !float_typing {
        return Vec::new();
    }
    ctx.request_repaint();
    actions.split_off(at)
}

/// The frame after [`wait_for_typed_value`]: the field with the keyboard gives it up before
/// the panels are drawn, so they see it left and enter its value as one undo step; a refused
/// value shows its reason there. The waiting actions run once the panels are drawn.
fn enter_typed_value(ctx: &egui::Context) {
    if let Some(field) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(field));
    }
}

/// The Ctrl shortcuts pressed this frame, none while a dialog is open. While a text field has
/// the keyboard (`typing`), Ctrl+A, Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y are left to the field: they
/// select its text and undo or redo the typing, not select the page or undo the schematic.
fn ctrl_shortcuts(ctx: &egui::Context, dialog_open: bool, typing: bool) -> Vec<Action> {
    let mut out = Vec::new();
    if dialog_open {
        return out;
    }
    let ctrl = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
    ctx.input_mut(|i| {
        for (k, a) in [
            (Key::S, Action::Save),
            (Key::Z, Action::Undo),
            (Key::Y, Action::Redo),
            (Key::O, Action::Open),
            (Key::N, Action::NewProject),
            (Key::W, Action::CloseProject),
            (Key::Q, Action::Exit),
            (Key::P, Action::Print),
            (Key::K, Action::Commit),
            (Key::R, Action::Reports),
            (Key::E, Action::Check),
            (Key::A, Action::SelectAll),
            (Key::F, Action::Find),
            (Key::J, Action::Assistant),
            (Key::D, Action::Duplicate),
            (Key::G, Action::GoToPage),
        ] {
            if typing && is_text_edit_key(k) {
                continue;
            }
            // With Shift first: Ctrl+Shift+N is a new page, Ctrl+Shift+Z redoes (a plain Ctrl
            // shortcut would also take them, as it lets Shift through).
            let shifted = match k {
                Key::N => Some(Action::AddPage),
                Key::Z => Some(Action::Redo),
                Key::S => Some(Action::SaveAs),
                Key::P => Some(Action::ExportPdf),
                _ => None,
            };
            if let Some(sa) = shifted
                && i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k))
            {
                out.push(sa);
            } else if i.consume_shortcut(&ctrl(k)) {
                out.push(a);
            }
        }
    });
    out
}

/// The app's shortcuts without Ctrl (tools, Delete, zoom, page keys) and the clipboard's Copy,
/// Cut and Paste, pressed this frame. Only read while no widget has the keyboard.
fn plain_shortcuts(i: &egui::InputState) -> Vec<Action> {
    let mut out = Vec::new();
    // The window turns Ctrl+C, Ctrl+X and Ctrl+V into clipboard events, not key presses.
    for e in &i.events {
        match e {
            egui::Event::Copy => out.push(Action::Copy),
            egui::Event::Cut => out.push(Action::Cut),
            egui::Event::Paste(_) => out.push(Action::Paste),
            _ => {}
        }
    }
    for (k, a) in [
        (Key::S, Action::PlaceSymbol),
        (Key::W, Action::DrawWire),
        (Key::R, Action::Rotate),
        (Key::M, Action::Mirror),
        (Key::T, Action::TextTool),
        (Key::C, Action::CommentTool),
        (Key::L, Action::LineTool),
        (Key::Delete, Action::Delete),
        // Mac laptop keyboards have no Delete key: their "delete" sends Backspace.
        (Key::Backspace, Action::Delete),
        (Key::G, Action::ToggleGrid),
        (Key::F, Action::ZoomFit),
        (Key::Plus, Action::ZoomIn),
        // The unshifted key that has + on it on many keyboards (US: = and +).
        (Key::Equals, Action::ZoomIn),
        (Key::Minus, Action::ZoomOut),
        (Key::PageUp, Action::PrevPage),
        (Key::PageDown, Action::NextPage),
        // The View tab's tools and drawing options, on the keys other CAD tools use.
        (Key::Z, Action::ZoomArea),
        (Key::P, Action::PanTool),
        (Key::F3, Action::ToggleObjectSnap),
        (Key::F7, Action::ToggleGrid),
        (Key::F8, Action::ToggleOrtho),
        (Key::F9, Action::ToggleSnap),
    ] {
        // + often needs Shift, so the zoom-in keys also count with Shift held.
        // Shift and nothing else: `shift_only` does not look at the Mac's Ctrl key.
        let zoom_in = matches!(k, Key::Plus | Key::Equals);
        let ok = |m: &Modifiers| m.is_none() || (zoom_in && m.shift && !(m.ctrl || m.alt || m.command || m.mac_cmd));
        if pressed_with(i, k, ok) {
            out.push(a);
        }
    }
    out
}

/// The app's shortcuts pressed in a floating panel's own window (#2156). That window has its own
/// keyboard input, which the main window's [`App::shortcuts`] does not see. As there, a dialog
/// takes every key, a text field keeps its own Ctrl+A, Ctrl+Z and Ctrl+Y, and the keys without
/// Ctrl wait while any widget there has the keyboard. Enter and Escape stay the main window's:
/// they end or drop a shape being drawn on the sheet.
fn float_window_shortcuts(vctx: &egui::Context, dialog_open: bool) -> Vec<Action> {
    let mut out = ctrl_shortcuts(vctx, dialog_open, text_field_focused(vctx));
    if dialog_open || vctx.wants_keyboard_input() {
        return out;
    }
    vctx.input(|i| out.extend(plain_shortcuts(i)));
    out
}

/// A floating panel's own window's shortcuts ([`float_window_shortcuts`]), then, when `enter`, its
/// typed value entered. In that order: entering takes the keyboard from the field, and a Delete
/// pressed in it would then read as the app's Delete (#2157 review).
fn float_window_keys(vctx: &egui::Context, dialog_open: bool, enter: bool) -> Vec<Action> {
    let keys = float_window_shortcuts(vctx, dialog_open);
    if enter {
        enter_typed_value(vctx);
    }
    keys
}

/// Whether a text field has the keyboard. `wants_keyboard_input` is not enough: it is true for
/// any focused widget, such as a button reached with Tab, and that must not take Ctrl+A or undo
/// from the app. Only a text field keeps an edit state under its id.
fn text_field_focused(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

/// The Ctrl keys a text field handles itself: select all, undo and redo.
fn is_text_edit_key(k: Key) -> bool {
    matches!(k, Key::A | Key::Z | Key::Y)
}

/// Whether `key` was pressed this frame with modifiers that `ok` accepts. It looks at the
/// modifiers held at the press itself: the frame's modifiers can differ, as when Ctrl is let go
/// before the frame runs, and Ctrl+R must not then rotate.
fn pressed_with(i: &egui::InputState, key: Key, ok: impl Fn(&Modifiers) -> bool) -> bool {
    i.events
        .iter()
        .any(|e| matches!(e, egui::Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && ok(modifiers)))
}

/// Whether Escape, pressed this frame, cancels the open form dialog (rules, translations, macro
/// placeholders, page template, PLC racks, report layout). An Escape that closes a drop-down
/// list open since last frame only closes that list, so the form and its edits stay. A key
/// repeat of a held Escape does not count: holding it to close a list would cancel the form.
fn escape_cancels(ctx: &egui::Context) -> bool {
    let pressed = ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        })
    });
    pressed && !ctx.memory(|m| m.any_popup_open())
}

fn form_fields(block: &std::collections::BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = TITLE_FIELDS
        .iter()
        .map(|(k, _)| ((*k).to_owned(), block.get(*k).cloned().unwrap_or_default()))
        .collect();
    for (k, v) in block {
        if !TITLE_FIELDS.iter().any(|(f, _)| f == k) {
            fields.push((k.clone(), v.clone()));
        }
    }
    fields
}

/// What is wrong with the project's PLC racks, as the PLC cards report would say.
fn rack_warnings(open: &Open) -> Vec<String> {
    wc_report::plc_rack_warnings(&wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    })
}

fn export_pdf(open: &Open) -> String {
    export_pdf_in(open, &[])
}

/// [`export_pdf`] with the project's texts in `langs` (one language, or two shown together)
/// from its `translations.toml`; empty prints them as drawn. Texts without a translation are
/// listed as warnings.
fn export_pdf_in(open: &Open, langs: &[String]) -> String {
    export_pdf_to(open, langs, &export_file(open, "pdf"))
}

/// [`export_pdf_in`] to the file `path`.
fn export_pdf_to(open: &Open, langs: &[String], path: &Path) -> String {
    let (bytes, pages, warnings) = match pdf_document(open, langs, Vec::new(), None) {
        Ok(made) => made,
        Err(why) => return format!("Export failed: {why}"),
    };
    match write_creating(path, bytes) {
        Ok(()) => {
            let mut m = format!("Exported {pages} pages to\n{}", path.display());
            if !warnings.is_empty() {
                m.push_str("\n\nWarnings:\n");
                m.push_str(&warnings.join("\n"));
            }
            m
        }
        Err(e) => format!("Export failed: {e}"),
    }
}

/// The project's PDF as an export makes it: its texts in `langs` (empty: as drawn), only the
/// pages with the ids in `pages` (empty: all, with the reports), each on `paper` when one is
/// given (a print, #2075). Returns the file, how many pages it has, and the warnings.
fn pdf_document(
    open: &Open,
    langs: &[String],
    pages: Vec<String>,
    paper: Option<wc_pdf::Paper>,
) -> Result<(Vec<u8>, usize, Vec<String>), String> {
    let (translated, missing) = if langs.is_empty() {
        (std::borrow::Cow::Borrowed(&open.project), Vec::new())
    } else {
        let dict = match wc_core::translate::Dictionary::load(&open.dir) {
            Ok(d) => d,
            Err(e) => return Err(e.to_string()),
        };
        let (p, m) = wc_core::translate::translate(&open.project, &dict, langs);
        (std::borrow::Cow::Owned(p), m)
    };
    let project: &wc_core::Project = &translated;
    // The table of contents goes before the schematic pages and the other reports after them,
    // as in a finished drawing set.
    let inputs = wc_report::Inputs {
        project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    let (kinds, unknown) = pdf_report_choice(&project.meta);
    if !unknown.is_empty() {
        return Err(format!(
            "project.toml: pdf_reports names no report {} (choose the reports again in Project properties)",
            unknown.join(", ")
        ));
    }
    // Report pages print their reports in their place among the pages (an empty one too, as
    // the page is there), and those reports are not printed again after the pages.
    let on_pages = wc_report::report_page_kinds(project);
    let (mut reports, unknown) = wc_report::report_page_tables(&inputs);
    reports.extend(
        kinds
            .iter()
            .filter(|k| !on_pages.contains(k))
            .map(|k| wc_report::build(*k, &inputs))
            .filter(|t| !t.rows.is_empty()),
    );
    // Topology pages follow the network list, as `wiringcraft-cli pdf` prints them.
    let networks = if kinds.contains(&wc_report::Kind::Networks) || on_pages.contains(&wc_report::Kind::Networks) {
        project.meta.networks.clone()
    } else {
        Vec::new()
    };
    let pictures = wc_pdf::read_pictures(&open.dir, project);
    // Chosen pages print alone: no reports, panel layouts or topology sheets after them. A
    // chosen report page keeps its own report table.
    let whole = pages.is_empty();
    let reports = if whole {
        reports
    } else {
        reports
            .into_iter()
            .filter(|t| t.at_page.as_ref().is_some_and(|at| pages.contains(at)))
            .collect()
    };
    let options = wc_pdf::Options {
        pages,
        reports,
        underlays: pictures.files,
        unreadable: pictures.unreadable,
        panels: if whole { project.panels.clone() } else { Vec::new() },
        networks: if whole { networks } else { Vec::new() },
        footprints: wc_pdf::footprints(open.parts.values()),
        cables: wc_core::wire_length::cable_diameters(project, &open.parts),
        heat: wc_report::heat_notes(&inputs),
        paper,
        ..Default::default()
    };
    let (bytes, report) = wc_pdf::export(project, &open.symbols, &options);
    if report.pages == 0 {
        return Err(wc_pdf::NOTHING_TO_EXPORT.into());
    }
    let mut warnings = report.warnings;
    warnings.extend(
        unknown
            .into_iter()
            .map(|u| format!("{u} names no report; it prints as a normal page")),
    );
    // The text itself stays out: this message goes to the diagnostic log, which never holds
    // drawing content. File, Translations, "Only missing" lists the texts.
    warnings.extend(missing.iter().map(|m| {
        format!(
            "no translation for a text ({}); see File, Translations, Only missing",
            m.used.join(", ")
        )
    }));
    Ok((bytes, report.pages, warnings))
}

/// File > Print (#2075): the PDF of all pages and the reports (`current`: only the page with
/// that id), on the sheet of `setup`, written to a spool file and handed to `send` (a stand-in
/// in tests; the app sends it on a worker thread, [`App::print_with`]). Returns what to tell
/// the person.
#[cfg(test)]
fn print_pdf(
    open: &Open,
    current: Option<String>,
    setup: &print::PageSetup,
    printer: &print::PrintSetup,
    send: impl FnOnce(std::process::Command) -> Result<(), String>,
) -> String {
    match print_job(open, current, setup, printer) {
        Ok(job) => job.send(send),
        Err(m) => m,
    }
}

/// A print made ready on the window thread: its PDF written to the spool file, the command
/// that prints it, and what to say once the command took it. Sending it may wait on the
/// system, so the app does that on a worker thread (#2128).
struct PrintJob {
    command: std::process::Command,
    file: PathBuf,
    sent: String,
}

impl PrintJob {
    /// Hand the command to `send` and say how it went: the PDF is kept when it was refused.
    fn send(self, send: impl FnOnce(std::process::Command) -> Result<(), String>) -> String {
        match send(self.command) {
            Ok(()) => self.sent,
            Err(why) => format!("Print failed: {why}\nThe PDF is kept at {}.", self.file.display()),
        }
    }
}

/// File > Print made ready: the PDF of all pages and the reports (`current`: only the page
/// with that id) on the sheet of `setup`, written to a spool file, and its print command made
/// for `printer`; or what to tell the person when that failed.
fn print_job(
    open: &Open,
    current: Option<String>,
    setup: &print::PageSetup,
    printer: &print::PrintSetup,
) -> Result<PrintJob, String> {
    let pages: Vec<String> = current.into_iter().collect();
    let (bytes, n, warnings) =
        pdf_document(open, &[], pages, setup.paper()).map_err(|why| format!("Print failed: {why}"))?;
    let file = print::spool_file(&open.project.meta.name);
    print::write_spool(&file, &bytes).map_err(|e| format!("Print failed: cannot write {}: {e}", file.display()))?;
    let mut sent = format!("Sent {n} pages to {} ({}).", printer.shown(), setup.summary());
    if !warnings.is_empty() {
        sent.push_str("\n\nWarnings:\n");
        sent.push_str(&warnings.join("\n"));
    }
    Ok(PrintJob {
        command: print::command(&file, &printer.printer, setup.sheet),
        file,
        sent,
    })
}

/// Devices and connections as AutomationML in `export/<project>.aml`.
fn export_aml(open: &Open) -> String {
    export_aml_to(open, &export_file(open, "aml"))
}

/// [`export_aml`] to the file `path`.
fn export_aml_to(open: &Open, path: &Path) -> String {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    // A fixed time stamp keeps repeated exports of the same project identical, so they diff
    // cleanly in git.
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (text, counts) = wc_report::automationml(&inputs, "", &file_name);
    match write_creating(path, text) {
        Ok(()) => {
            let mut m = format!(
                "Exported {} devices and {} connections to\n{}",
                counts.devices,
                counts.links,
                path.display()
            );
            if counts.untagged_pins > 0 {
                m.push_str(&format!(
                    "\n\n{} connected pin(s) on symbols without a tag were left out.",
                    counts.untagged_pins
                ));
            }
            m
        }
        Err(e) => format!("Export failed: {e}"),
    }
}

/// The marker lines chosen in the dialog, up to the first one left at (none): a later line never
/// moves up into an empty one's column.
fn chosen_lines(lines: &[Option<wc_report::LineField>]) -> Vec<wc_report::LineField> {
    lines.iter().map_while(|l| *l).collect()
}

/// The WAGO marking dialog set as `options` were, to try again after the save dialog was
/// cancelled.
fn wago_marking_dialog_with(open: &Open, options: &wc_report::MarkingOptions) -> Dialog {
    let mut d = wago_marking_dialog(open, options.strip.clone());
    if let Dialog::WagoMarking {
        kinds,
        lines,
        language,
        level_separator,
        ..
    } = &mut d
    {
        for (on, k) in kinds.iter_mut().zip(wc_report::MarkerKind::ALL) {
            *on = options.kinds.contains(&k);
        }
        let mut chosen = options.lines.iter().copied();
        for l in lines.iter_mut() {
            *l = chosen.next();
        }
        *language = options.language;
        level_separator.clone_from(&options.level_separator);
    }
    d
}

/// The WAGO marking dialog: every kind (only terminals when a strip is given), one marker line.
fn wago_marking_dialog(open: &Open, strip: Option<String>) -> Dialog {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    Dialog::WagoMarking {
        kinds: if strip.is_some() {
            [true, false, false, false]
        } else {
            [true; 4]
        },
        lines: [Some(wc_report::LineField::Marker), None, None],
        language: wc_report::Language::En,
        strip,
        strips: wc_report::terminal_strips(&inputs),
        level_separator: wc_report::LEVEL_SEPARATOR.to_owned(),
    }
}

/// The project's terminal strips for the WAGO configurator, written to
/// `export/wago-configurator.csv`.
fn export_wago_configurator(open: &Open) -> String {
    export_wago_configurator_to(open, &open.dir.join("export").join("wago-configurator.csv"))
}

/// The cut list into the project's export folder, as `wiringcraft-cli export cut-list` writes it.
fn export_cut_list(open: &Open) -> String {
    export_cut_list_to(open, &open.dir.join("export").join("cut-list.csv"))
}

/// Whether no wire can be measured for the cut list (the export then says so without asking
/// where to save).
fn nothing_for_cut_list(open: &Open) -> bool {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    wc_report::cut_list(&inputs, 0.0).0.rows.is_empty()
}

/// The cut list (as `export_cut_list` writes it) to the file `path`: `;`-separated with a
/// leading byte order mark, for Excel and wire processing machines alike.
fn export_cut_list_to(open: &Open, path: &Path) -> String {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    let reserve = open.project.meta.reserve();
    let (t, unmeasured) = wc_report::cut_list(&inputs, reserve);
    if t.rows.is_empty() {
        return format!(
            "Nothing exported: no wire could be measured ({unmeasured} wires). A wire is measured when \
             both its ends are devices placed on the same panel layout."
        );
    }
    match write_creating(path, format!("\u{feff}{}", t.to_csv_with(';'))) {
        Ok(()) => {
            let mut msg = format!("Exported {} wires to\n{}", t.rows.len(), path.display());
            if unmeasured > 0 {
                msg.push_str(&format!(
                    "\n\n{unmeasured} wires are not in it: an end is on no device, or its devices are not \
                     on one panel layout."
                ));
            }
            if reserve > 0.0 {
                msg.push_str(&format!(
                    "\n\nEach length has the project's reserve of {reserve} mm added."
                ));
            } else {
                msg.push_str(
                    "\n\nThe lengths have no reserve added; Project properties (or `wiringcraft-cli panel reserve MM`) sets one for the project.",
                );
            }
            msg
        }
        Err(e) => format!("Export failed: {e}"),
    }
}

/// Whether the project has no terminal strip for the configurator list (the export then says
/// so without asking where to save).
fn nothing_for_configurator(open: &Open) -> bool {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    wc_report::configurator_list(&inputs).table.rows.is_empty()
}

/// Whether the strip a marker list is limited to (if any) has terminals to list.
fn marking_strip_listed(open: &Open, options: &wc_report::MarkingOptions) -> bool {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    options
        .strip
        .as_ref()
        .is_none_or(|s| wc_report::terminal_strips(&inputs).contains(s))
}

/// The configurator list (as `export_wago_configurator` writes it) to the file `path`.
fn export_wago_configurator_to(open: &Open, path: &Path) -> String {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    let wc_report::Configurator { table: t, warnings, .. } = wc_report::configurator_list(&inputs);
    if t.rows.is_empty() {
        return "Nothing exported: the project has no numbered terminals on its schematic pages (terminals drawn \
                only on an overview page are not listed)."
            .to_owned();
    }
    match write_creating(path, wc_report::to_smartscript_csv(&t)) {
        Ok(()) => {
            let strips: std::collections::BTreeSet<&str> =
                t.rows.iter().filter_map(|r| r.get(2)).map(String::as_str).collect();
            let mut msg = format!(
                "Exported {} terminal strips ({} rows) to\n{}\n\nIn the WAGO configurator, import it as an \
                 Excel/CSV article list and map the Article and Quantity columns.",
                strips.len(),
                t.rows.len(),
                path.display()
            );
            for w in warnings.into_iter().chain(wc_report::level_warnings(inputs.project)) {
                msg.push_str("\n\nWarning: ");
                msg.push_str(&w);
            }
            msg
        }
        Err(e) => format!("Export failed: {e}"),
    }
}

/// The markers `options` asks for as a smartScript CSV in `export`: `wago-marking.csv`, or
/// `wago-marking-<strip>.csv` for one strip.
fn export_wago_marking(open: &Open, options: &wc_report::MarkingOptions) -> String {
    export_wago_marking_to(open, options, &wago_marking_file(open, options))
}

/// The usual file for a marker list: `export/wago-marking.csv`, or
/// `export/wago-marking-<strip>.csv` for one strip.
fn wago_marking_file(open: &Open, options: &wc_report::MarkingOptions) -> PathBuf {
    let name = match &options.strip {
        Some(s) => format!("wago-marking-{}.csv", file_stem(s)),
        None => "wago-marking.csv".to_owned(),
    };
    open.dir.join("export").join(name)
}

/// The marker list (as `export_wago_marking` writes it) to the file `path`.
fn export_wago_marking_to(open: &Open, options: &wc_report::MarkingOptions, path: &Path) -> String {
    let inputs = wc_report::Inputs {
        project: &open.project,
        symbols: &open.symbols,
        parts: &open.parts,
    };
    // The strip may have no numbered terminal on a schematic page (only on an overview), or be
    // gone since the dialog opened: say so instead of writing an empty list.
    if let Some(s) = &options.strip
        && !wc_report::terminal_strips(&inputs).contains(s)
    {
        return format!(
            "Nothing exported: terminal strip {s} has no terminals on the schematic pages (terminals drawn \
             only on an overview page are not listed)."
        );
    }
    let t = wc_report::marking_list_with(&inputs, options);
    let csv = wc_report::to_smartscript_csv(&t);
    match write_creating(path, csv) {
        Ok(()) => {
            let columns = if t.columns.len() > 4 {
                "Line columns"
            } else {
                "marker column"
            };
            let mut msg = format!(
                "Exported {} markers to\n{}\n\nIn WAGO smartScript, import it as Excel/CSV data and map the {columns}.",
                t.rows.len(),
                path.display()
            );
            for w in wc_report::formula_warnings(&t)
                .into_iter()
                .chain(wc_report::level_warnings(inputs.project))
            {
                msg.push_str("\n\nWarning: ");
                msg.push_str(&w);
            }
            msg
        }
        Err(e) => format!("Export failed: {e}"),
    }
}

/// A strip tag as part of a file name: characters a file name cannot hold become `_`
/// (`-X1` stays, `a/b` becomes `a_b`).
fn file_stem(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || "-+=._".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Whether two paths name the same folder: compared as the file system resolves them (links,
/// `..`, letter case), or as written when either cannot be resolved (not there yet).
fn same_dir(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Every page as SVG and DXF in `export/drawings`, named by page number, and every panel
/// layout, named `panel-<name>`.
fn export_drawings(open: &Open) -> String {
    export_drawings_to(open, &open.dir.join("export").join("drawings"))
}

/// [`export_drawings`] into the folder `dir`.
fn export_drawings_to(open: &Open, dir: &Path) -> String {
    export_drawings_logged(open, dir).0
}

/// [`export_drawings_to`], and the same message for the log: a DXF warning there names the page
/// but not the drawing text (drawings are never logged).
fn export_drawings_logged(open: &Open, dir: &Path) -> (String, String) {
    let pictures = wc_pdf::read_pictures(&open.dir, &open.project);
    let options = wc_pdf::Options {
        underlays: pictures.files,
        unreadable: pictures.unreadable,
        panels: open.project.panels.clone(),
        footprints: wc_pdf::footprints(open.parts.values()),
        cables: wc_core::wire_length::cable_diameters(&open.project, &open.parts),
        heat: wc_report::heat_notes(&wc_report::Inputs {
            project: &open.project,
            symbols: &open.symbols,
            parts: &open.parts,
        }),
        ..Default::default()
    };
    let (pages, report) = wc_pdf::page_drawings(&open.project, &open.symbols, &options);
    // The DXF files write a character beyond U+FFFF as `?`; the warning names each such text,
    // but not in the log.
    let warnings = |name_texts: bool| -> Vec<String> {
        let dxf = pages.iter().flat_map(|p| wc_pdf::dxf_warnings(p, name_texts));
        report.warnings.iter().cloned().chain(dxf).collect()
    };
    let mut used = std::collections::BTreeSet::new();
    let files: Vec<(String, &wc_pdf::PageDrawing)> = pages
        .iter()
        .map(|page| {
            // A panel layout is named after itself (`panel-Main_cabinet`), a page by its number.
            let mut stem = if page.panel {
                wc_pdf::panel_file_stem(page)
            } else {
                wc_pdf::page_file_stem(page)
            };
            // Compared without case: `A1` and `a1` are one file name on Windows and macOS.
            while !used.insert(stem.to_lowercase()) {
                stem.push('_');
            }
            (stem, page)
        })
        .collect();
    // The project's own drawings folder is the export's: a new export replaces the last one.
    // Another folder may hold other files with the same names, which are never replaced.
    let own = same_dir(dir, &open.dir.join("export").join("drawings"));
    if !own {
        let taken: Vec<String> = files
            .iter()
            .flat_map(|(stem, _)| [format!("{stem}.svg"), format!("{stem}.dxf")])
            .filter(|name| dir.join(name).exists())
            .collect();
        if let Some(first) = taken.first() {
            let m = format!(
                "Nothing exported: {} already has {} of the files this export writes ({first} and \
                 others), and they are not replaced. Pick an empty folder.",
                dir.display(),
                taken.len()
            );
            return (m.clone(), m);
        }
    }
    // In another folder, what a failed export made is taken away again, so it can be retried;
    // a file that was there before is never touched (it was refused above or by create_new).
    // A file counts as made the moment create_new made it, before anything is written to it.
    let mut made: Vec<PathBuf> = Vec::new();
    let mut write = |path: PathBuf, bytes: String| {
        if own {
            return std::fs::write(path, bytes);
        }
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        made.push(path);
        f.write_all(bytes.as_bytes())
    };
    let written = std::fs::create_dir_all(dir).and_then(|()| {
        for (stem, page) in &files {
            for (path, bytes) in [
                (dir.join(format!("{stem}.svg")), wc_pdf::svg(page)),
                (dir.join(format!("{stem}.dxf")), wc_pdf::dxf(page)),
            ] {
                write(path, bytes)?;
            }
        }
        Ok(())
    });
    if written.is_err() {
        for path in &made {
            if let Err(e) = std::fs::remove_file(path) {
                applog::warn(&format!(
                    "could not remove {} after the failed export: {e}",
                    path.display()
                ));
            }
        }
    }
    match written {
        Ok(()) => {
            let panels = pages.iter().filter(|p| p.panel).count();
            let mut m = format!("Exported {} pages", pages.len() - panels);
            if panels > 0 {
                m.push_str(&format!(" and {panels} panel layout(s)"));
            }
            m.push_str(&format!(" as SVG and DXF to\n{}", dir.display()));
            let with = |w: Vec<String>| {
                if w.is_empty() {
                    m.clone()
                } else {
                    format!("{m}\n\nWarnings:\n{}", w.join("\n"))
                }
            };
            (with(warnings(true)), with(warnings(false)))
        }
        Err(e) => {
            let m = format!("Export failed: {e}");
            (m.clone(), m)
        }
    }
}

/// Note the main window from one frame's viewport. Its size is kept in points at GUI zoom 1,
/// the unit the window opens with, so a window closed while zoomed in opens at the same size.
/// A minimized window reports no usable size and changes nothing.
fn remember_window(window: &mut prefs::Window, v: &egui::ViewportInfo, zoom: f32) {
    if v.minimized == Some(true) {
        return;
    }
    let size = v.inner_rect.map(|r| [r.width() * zoom, r.height() * zoom]);
    window.remember(size, v.maximized);
}

impl eframe::App for App {
    /// The window's size and maximized state are kept for the next start.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        prefs::Prefs::save_window(self.prefs.window);
        // A floating window moved or sized in the last second before closing.
        if self.float_unsaved.take().is_some() {
            prefs::Prefs::save_float_windows(&self.prefs.dock, &self.float_moved);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // A close that waited a frame for a typed value: the field gives up the keyboard, so
        // the panels enter its value before the close asks about unsaved changes.
        let close_waited = self.closing == Closing::WaitsForTyped;
        // An assistant's open waited for a typed value the same way (#1091).
        // It stays set until the panels have entered the value: a session join waits for it.
        let assistant_waited = self.assistant.enter_typed;
        if close_waited || assistant_waited {
            enter_typed_value(ctx);
        }
        self.hold_close_while_importing(ctx);
        self.ask_before_closing(ctx);
        let zoom = ctx.zoom_factor();
        ctx.input(|i| remember_window(&mut self.prefs.window, i.viewport(), zoom));
        // The last edit is done: jumpers follow their terminals before anything shows or copies them.
        if let Some(o) = self.open.as_mut() {
            o.follow_terminals();
        }
        let status = StatusView {
            open: self.open.as_ref(),
            ed: &self.ed,
            prefs: &self.prefs,
            clipboard: &self.clipboard,
            sharing: self.share.active(),
            share_undo: self.share.can_undo(),
            share_redo: self.share.can_redo(),
            show_layers: self.show_layers,
            symbol_editor: self.symbol_editor.as_ref(),
        };
        for url in std::mem::take(&mut self.open_url) {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
        let mut actions = chrome::show(ctx, self.prefs.chrome, &mut self.chrome, &status);
        // A ribbon tab the user opened is the one the ribbon opens on next time.
        if self.chrome.ribbon_tab != self.prefs.ribbon_tab {
            self.prefs.ribbon_tab = self.chrome.ribbon_tab;
            self.prefs.save();
        }
        if self.importing.is_none() {
            actions = self.route_menu_to_symbol_editor(actions);
        }
        // Before the shortcuts: the panel view's arrow presses take the Undo and Redo among them,
        // so they apply in the order they came (#975).
        let panel_keys = self.panel_keys(ctx);
        // A floating panel's own window read its keys last frame, after this window's ran.
        let mut keys = std::mem::take(&mut self.float_keys);
        // A dialog opened since (the unsaved-changes question of a close, say) takes the keys, as
        // it takes the main window's: a queued Save must not save under it (#2157 review).
        if self.dialog.is_some() {
            keys.clear();
        }
        keys.extend(self.shortcuts(ctx));
        self.nudge_by_arrows(ctx);
        // While an import runs no key edits the symbol being drawn either: the keys go to the
        // actions, which wait for the import.
        if self.importing.is_some() {
            actions.extend(keys);
        } else {
            actions.extend(self.route_to_symbol_editor(keys));
        }
        // The waiting actions stay in `after_typed` until they run after the panels, so
        // whatever checks it meanwhile (a session join, say, also one an assistant's Undo
        // brings about) still sees the save waiting.
        let typed_waits = !self.after_typed.is_empty();
        if typed_waits {
            // A save waiting for a typed value runs first: this frame's actions (an Open that
            // would replace the project, say) wait behind it.
            enter_typed_value(ctx);
            self.after_typed.append(&mut actions);
        } else {
            self.after_typed = wait_for_typed_value(ctx, &mut actions, self.float_typing);
        }
        for a in actions {
            self.run(a);
        }
        self.run_panel_keys(panel_keys);
        // So did any the actions made (a move by arrow key, say): the panels show jumpers that
        // match the terminals.
        if let Some(o) = self.open.as_mut() {
            o.follow_terminals();
        }
        self.live_check(ctx);
        if self.fetch_may_open() {
            self.poll_fetch(ctx);
            self.poll_unarchived(ctx);
        } else {
            ctx.request_repaint();
        }
        self.poll_import(ctx);
        self.poll_zip(ctx);
        self.poll_print(ctx);
        self.poll_printer_lookup(ctx);
        self.log_messages();
        // In the frame the field gives up the keyboard (for the assistant's open, a close or a
        // save) its value is entered only by the panels, after the assistant's tools ran: an
        // open asked in this frame still waits.
        self.assistant.typed_field = assistant_waited
            || close_waited
            || typed_waits
            || ctx
                .memory(egui::Memory::focused)
                .is_some_and(|f| Some(f) != self.assistant.input_id);
        self.assistant_poll(ctx);
        self.ask_pending();
        if self.applied_theme != self.prefs.theme {
            theme::apply(ctx, self.prefs.theme);
            self.applied_theme = self.prefs.theme;
        }
        if let Some(text) = self.copied_text.take() {
            ctx.copy_text(text);
        }

        let t = theme::Theme::of(ctx);
        let side = |fill| {
            egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, t.border))
                .inner_margin(egui::Margin::symmetric(10, 8))
        };
        egui::TopBottomPanel::bottom("status")
            .frame(side(t.toolbar_bg).inner_margin(egui::Margin::symmetric(10, 4)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                let live = self.prefs.live_check.then(|| {
                    (
                        self.live.status(&self.ed.live),
                        self.live.busy(),
                        self.live.failed.is_some(),
                    )
                });
                let zipping = self.zipping.as_ref().map(Zipping::status);
                let busy = zipping.as_ref().map(|(text, can)| (text.as_str(), *can));
                let clicked = panels::status_bar(ui, self.open.as_ref(), &self.ed, live, busy);
                if clicked.check {
                    self.show_live_check_list();
                }
                if clicked.cancel {
                    self.cancel_zip();
                }
            });
        self.show_hidden_editor();
        let plan = self.dock_plan(ctx);
        self.assistant_panel(ctx, plan.widths[0], plan.squeezed[0]);

        let mut page_actions = Vec::new();
        self.dock_columns(ctx, &plan, &mut page_actions);
        self.float_windows(ctx, &mut page_actions);
        if let Some(open) = self.open.as_mut() {
            // Keyboard edits wait while a dialog, an import or the symbol editor has the keyboard,
            // as the schematic's arrow keys do.
            let keyboard_edits = self.dialog.is_none() && self.importing.is_none() && self.symbol_editor.is_none();
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
                self.ed.auto_wire = self.prefs.auto_wire;
                self.ed.layers = self.prefs.layers.clone();
                self.ed.grid_step = self.prefs.grid;
                self.ed.ortho = self.prefs.ortho;
                self.ed.object_snap = self.prefs.object_snap();
                self.ed.line_weights = self.prefs.line_weights;
                self.ed.nudge_step = self.prefs.snap;
                canvas::show(
                    ui,
                    open,
                    &mut self.ed,
                    self.prefs.show_grid,
                    self.prefs.snap_step(),
                    keyboard_edits,
                );
                let held = open
                    .project
                    .pages
                    .get(self.ed.page)
                    .and_then(|p| self.ed.held_by.get(&p.id));
                if let Some(name) = held
                    && self.ed.panel.is_none()
                {
                    read_only_banner(ui, &t, name);
                }
            });
        } else {
            let mut start = None;
            let mut recent = None;
            let mut forget = None;
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(t.backdrop))
                .show(ctx, |ui| {
                    welcome(ui, &t, &self.prefs.recent, &mut start, &mut recent, &mut forget);
                });
            if let Some(d) = forget {
                self.prefs.forget(&d);
                self.prefs.save();
            }
            if let Some(d) = recent {
                let mut prefs = std::mem::take(&mut self.prefs);
                self.open_dir(&d, &mut prefs);
                self.prefs = prefs;
            }
            if let Some(a) = start {
                self.run(a);
            }
        }
        // A project taken off File > Recent projects or the ribbon's list is forgotten as one
        // removed on the start screen is (#2050).
        if let Some(d) = self.chrome.forget_recent.take() {
            self.prefs.forget(&d);
            self.prefs.save();
        }
        self.apply_page_drop();
        if let Some(cmd) = dock::take_cmd(ctx) {
            self.apply_dock_cmd(cmd);
        }
        // A project picked from File > Recent projects or the ribbon's list opens as one picked
        // on the start screen does, after the panels entered a value typed in a field.
        // An Exit waiting for the typed value wins: opening the project would drop it.
        if self.chrome.open_recent.is_some()
            && (self.after_typed.contains(&Action::Exit) || self.closing != Closing::No)
        {
            self.chrome.open_recent = None;
            self.ed.message = "The project was not opened: WiringCraft is closing.".into();
        }
        if let Some(d) = self.chrome.open_recent.take() {
            let mut prefs = std::mem::take(&mut self.prefs);
            self.open_dir(&d, &mut prefs);
            self.prefs = prefs;
        }
        for a in page_actions {
            self.run(a);
        }
        // The panels have entered the value typed in the field that gave up the keyboard.
        let after_panels = if typed_waits {
            std::mem::take(&mut self.after_typed)
        } else {
            Vec::new()
        };
        for a in after_panels {
            self.run(a);
        }
        if assistant_waited {
            self.assistant.enter_typed = false;
        }
        if close_waited && self.closing == Closing::WaitsForTyped {
            self.close_or_ask();
        }
        self.run_menu_action();
        // The picker opens on the next frame, outside the panel that asked for it.
        if let Some((kind, part)) = self.ed.ask_attach.take() {
            self.queue(Pending::Attach(kind, part));
            ctx.request_repaint();
        }
        if let Some(at) = self.ed.ask_text.take() {
            self.dialog = Some(Dialog::Text(at, String::new(), false));
        }
        if let Some(at) = self.ed.ask_comment.take() {
            self.dialog = Some(Dialog::Comment(at, String::new(), false));
        }
        // A click on the box while one of its dialogs is open does not replace that dialog.
        if let Some((side, offset)) = self.ed.ask_box_pin.take()
            && self.dialog.is_none()
            && let Some(d) = self.ed.black_box.as_ref()
        {
            self.dialog = Some(Dialog::BoxPin {
                side,
                offset,
                name: d.next_pin_name(),
                focused: false,
                error: None,
            });
        }
        if std::mem::take(&mut self.ed.ask_box_tag) && self.dialog.is_none() && self.ed.black_box.is_some() {
            let tag = self
                .open
                .as_ref()
                .and_then(|o| o.next_tag(self.ed.page, "A"))
                .map(|t| t.to_string())
                .unwrap_or_default();
            self.dialog = Some(Dialog::BoxTag {
                tag,
                focused: false,
                error: None,
            });
        }
        self.dialogs(ctx);
        if self.closing == Closing::Go {
            self.closing = Closing::Going;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // While an import runs, the windows that edit the project, a library or the session
        // wait (they show again when it is done), not only behind the import window.
        if self.importing.is_none() {
            self.share
                .windows(ctx, self.open.as_mut(), self.assistant.command_running());
            self.symbol_editor_window(ctx);
            self.find_window(ctx);
            self.project_manager_window(ctx);
            self.strip_editor_window(ctx);
            self.library_manager_window(ctx);
            self.layers_window(ctx);
        }
        // The import window shows the layer list itself: it takes the clicks for any other.
        self.import_window(ctx);
        self.poll_library_syncs(ctx);
        self.sync_session(ctx);

        let title = match &self.open {
            Some(o) => format!(
                "{}{} – WiringCraft",
                if o.dirty { "• " } else { "" },
                o.project.meta.name
            ),
            None => "WiringCraft".into(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl App {
    /// Check while drawing: start a check once the last edit has settled, and show the
    /// findings of one that finished.
    fn live_check(&mut self, ctx: &egui::Context) {
        let Some(o) = self.open.as_ref().filter(|_| self.prefs.live_check) else {
            self.live.clear();
            self.ed.live.clear();
            // The list keeps the findings it shows once there is no live check to follow.
            self.check_follows_live = false;
            return;
        };
        // A keystroke, a click or a drag may edit (even one that does not report itself in the
        // revision): each one starts the wait again.
        let editing = ctx.input(|i| {
            i.pointer.any_down()
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { .. }
                            | egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Cut
                            | egui::Event::PointerButton { .. }
                    )
                })
        });
        let poll = self.live.poll(o, editing, std::time::Instant::now());
        // Show findings only once they are of exactly these inputs: a finished check, or the
        // checker's findings after the editor was replaced (the same project opened again, a
        // session joined). While a check is pending they may be of other inputs (another
        // project), so the editor keeps what it shows.
        if let Some(found) = self.live.settled()
            && self.ed.live != found
        {
            self.ed.live = found.to_vec();
        }
        if let Some(after) = poll.again {
            ctx.request_repaint_after(after);
        }
        self.follow_live_check();
    }

    /// Show the Project check list from the live-check count: it follows the live check's
    /// findings while it is open, so it does not go stale as the check finds more.
    fn show_live_check_list(&mut self) {
        self.dialog = Some(Dialog::Check(self.ed.live.clone()));
        self.check_follows_live = true;
    }

    /// Bring the check list opened from the live-check count up to the latest live findings;
    /// any other dialog (or none) ends the following.
    fn follow_live_check(&mut self) {
        match &mut self.dialog {
            Some(Dialog::Check(found)) if self.check_follows_live => {
                if *found != self.ed.live {
                    found.clone_from(&self.ed.live);
                }
            }
            _ => self.check_follows_live = false,
        }
    }

    /// The symbol editor, while open. A saved symbol shows up in the place list at once; when
    /// the project already uses it, its copy in the project is updated too (one undo step).
    /// While the symbol editor is open, Undo and Delete work on the symbol being drawn, and
    /// the shortcuts that change the schematic are held back.
    fn route_to_symbol_editor(&mut self, keys: Vec<Action>) -> Vec<Action> {
        let Some(ed) = self.symbol_editor.as_mut() else {
            return keys;
        };
        keys.into_iter()
            .filter(|a| match a {
                Action::Undo | Action::Redo | Action::Delete => {
                    symbol_editor_edit(ed, *a);
                    false
                }
                a if held_by_symbol_editor(*a) => {
                    // Held back, and said so, as from the menu.
                    self.ed.message = symbol_editor_refusal(a.info().label);
                    false
                }
                // The page behind the symbol editor stays as it is, and so does its tool: the
                // tool keys would switch it out of sight (the menu and toolbar still can).
                Action::PrevPage
                | Action::NextPage
                | Action::PlaceSymbol
                | Action::DrawWire
                | Action::TextTool
                | Action::CommentTool
                | Action::LineTool
                // Z and P too: Pan or Zoom to area would stay on, unseen, after the editor.
                | Action::ZoomArea
                | Action::PanTool => false,
                _ => true,
            })
            .collect()
    }

    /// The menu's and toolbar's actions: while the symbol editor is open, Undo, Redo and Delete
    /// work on the symbol being drawn, as their keys do, not on the schematic behind it (#1246).
    fn route_menu_to_symbol_editor(&mut self, actions: Vec<Action>) -> Vec<Action> {
        let Some(ed) = self.symbol_editor.as_mut() else {
            return actions;
        };
        actions.into_iter().filter(|a| !symbol_editor_edit(ed, *a)).collect()
    }

    /// The project manager: opens, forgets and adds folders as its window asks.
    fn project_manager_window(&mut self, ctx: &egui::Context) {
        let Some(pm) = self.project_manager.as_mut() else {
            return;
        };
        let folders = self.prefs.projects_folders();
        match pm.show(ctx, &self.prefs.recent, &folders) {
            project_manager::Outcome::None => {}
            project_manager::Outcome::Close => self.project_manager = None,
            project_manager::Outcome::Open(d) => {
                // As a project picked from File > Recent projects, after the panels.
                self.chrome.open_recent = Some(d);
                self.project_manager = None;
                ctx.request_repaint();
            }
            project_manager::Outcome::Forget(d) => {
                self.prefs.forget(&d);
                self.prefs.save();
            }
            project_manager::Outcome::AddFolder(d) => match self.prefs.add_projects_folder(&d) {
                Ok(()) => self.prefs.save(),
                Err(e) => self.ed.message = e,
            },
            project_manager::Outcome::RemoveFolder(d) => {
                self.prefs.remove_projects_folder(&d);
                self.prefs.save();
            }
            project_manager::Outcome::PickFolder => {
                let start = folders.first().map(|d| d.display().to_string()).unwrap_or_default();
                match pick_folder("Add a projects folder", &start) {
                    Picked::Path(d) => match self.prefs.add_projects_folder(&d) {
                        Ok(()) => self.prefs.save(),
                        Err(e) => self.ed.message = e,
                    },
                    Picked::Failed(e) | Picked::Unsure(e) => self.ed.message = e,
                    Picked::Cancelled => {}
                }
            }
            project_manager::Outcome::Run(a) => {
                self.project_manager = None;
                self.run(a);
            }
            project_manager::Outcome::Duplicate(d, name) => self.duplicate_project(&d, &name),
            project_manager::Outcome::Properties(d) => self.project_props_of(&d),
            project_manager::Outcome::Preview(d) => self.preview_project(&d),
            project_manager::Outcome::Delete(d) => {
                self.delete_project(&d, |p| trash::delete(p).map_err(|e| e.to_string()));
            }
        }
    }

    /// The project manager's Properties of the project in `d`: the open project's own form when
    /// it is the open one, otherwise the form for that project, loaded on its own (OK saves it,
    /// see [`Dialog::with_other`]).
    fn project_props_of(&mut self, d: &Path) {
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        if let Some(open) = self.open.as_ref()
            && same(&open.dir, d)
        {
            self.dialog = Some(project_props_dialog(open));
            return;
        }
        match state::Open::load(d) {
            Ok(other) => {
                self.dialog = Some(project_props_dialog(&other).with_other(Some(Box::new(other))));
            }
            Err(e) => {
                if let Some(pm) = self.project_manager.as_mut() {
                    pm.note = Some(format!("{} cannot be read: {e}", d.display()));
                }
            }
        }
    }

    /// The project manager's Preview of the project in `d`: loaded from its folder as last
    /// saved (also the open project's own), and shown read-only. The open project, the recent
    /// list and the project's files are left as they are.
    fn preview_project(&mut self, d: &Path) {
        // A dialog with input not applied yet (Project properties with a name typed, say) is
        // kept: the preview would drop it unasked.
        if self.dialog_holds_work() {
            if let Some(pm) = self.project_manager.as_mut() {
                pm.note = Some("Preview: finish or close the open dialog first.".into());
            }
            return;
        }
        match state::Open::load(d) {
            Ok(other) => {
                self.preview_behind = None;
                self.dialog = Some(project_preview_dialog(other));
            }
            Err(e) => {
                if let Some(pm) = self.project_manager.as_mut() {
                    pm.note = Some(format!("{} cannot be read: {e}", d.display()));
                }
            }
        }
    }

    /// The project manager's Duplicate of `d` as `name`: the copy is remembered on the Recent
    /// tab, so it is found where it was asked for, and the manager lists and selects it.
    fn duplicate_project(&mut self, d: &Path, name: &str) {
        let done = project_manager::duplicate(d, name);
        let Some(pm) = self.project_manager.as_mut() else {
            return;
        };
        match done {
            Ok((copy, links)) => {
                self.prefs.remember(copy.clone());
                self.prefs.save();
                pm.duplicated(copy, &links);
            }
            Err(e) => pm.note = Some(e),
        }
    }

    /// The project manager's Delete of `d`, moved to the bin with `bin`: what Recent lists
    /// in that folder is forgotten (a project folder may hold other projects, which went to
    /// the bin too).
    fn delete_project(&mut self, d: &Path, bin: impl FnOnce(&Path) -> Result<(), String>) {
        let open = self.open.as_ref().map(|o| o.dir.clone());
        let done = project_manager::delete(d, open.as_deref(), bin);
        let Some(pm) = self.project_manager.as_mut() else {
            return;
        };
        match done {
            Ok(()) => {
                self.prefs.forget_within(d);
                self.prefs.save();
                pm.deleted(d);
            }
            Err(e) => pm.note = Some(e),
        }
    }

    fn find_window(&mut self, ctx: &egui::Context) {
        let (Some(find), Some(open)) = (self.find.as_mut(), self.open.as_ref()) else {
            self.find = None;
            return;
        };
        match find.show(ctx, &open.project) {
            find_window::FindOutcome::None => {}
            find_window::FindOutcome::Close => self.find = None,
            find_window::FindOutcome::Go { page, select } => self.show_found(&page, select),
            find_window::FindOutcome::Replace => self.replace_found(),
        }
    }

    /// The Text dialog's OK: a free text at `at` on the page shown. Not on a page someone else
    /// holds, nor while the drawings layer is hidden or locked (it may have changed while the
    /// dialog was open).
    fn add_text(&mut self, at: wc_core::geom::Point, text: &str) {
        let Some(o) = self.open.as_mut() else { return };
        if let Some(why) = o.held_reason(self.ed.page) {
            self.ed.message = why;
            return;
        }
        if let Some(why) = self.prefs.layers.refusal(layers::Layer::Drawings) {
            self.ed.message = why;
            return;
        }
        let shape = wc_core::geom::Shape::Text {
            at,
            text: text.trim().to_owned(),
            height: 3.5,
            align: wc_core::geom::Align::Left,
            angle: 0.0,
        };
        if let Some(sel) = o.add_graphic(self.ed.page, shape) {
            self.ed.select_only(sel);
        }
    }

    /// The black box dialog's button: the box drawn with the black box tool goes on its page,
    /// tagged `tag` (none when empty), and is selected.
    fn add_black_box(&mut self, tag: &str) -> Result<(), String> {
        let o = self.open.as_mut().ok_or("no project is open")?;
        let d = self.ed.black_box.clone().ok_or("no black box is being drawn")?;
        let (a, b) = d.rect().ok_or("the black box has no rectangle yet")?;
        let page = o
            .project
            .pages
            .iter()
            .position(|p| p.id == d.page_id)
            .ok_or("the page the box was drawn on is gone")?;
        if let Some(why) = o.held_reason(page) {
            return Err(why);
        }
        let tag = match tag.trim() {
            "" => None,
            t => Some(wc_core::DeviceTag::parse(t).map_err(|e| e.to_string())?),
        };
        let id = o.add_black_box(page, a, b, &d.pins, tag)?;
        self.ed.black_box = None;
        // The page the box went on is shown (the view may have moved meanwhile), so the
        // selection names the new box and not an item of the same id elsewhere.
        self.ed.page = page;
        self.ed.panel = None;
        self.ed.select_only(Selection::Symbol(id));
        self.ed.message = format!(
            "Black box with {} connection point{} put on the page.",
            d.pins.len(),
            if d.pins.len() == 1 { "" } else { "s" }
        );
        Ok(())
    }

    /// The Comment dialog's button: a review comment at `at` on the page shown, unless the
    /// comments layer is hidden or locked by now.
    fn add_comment_at(&mut self, at: wc_core::geom::Point, text: &str) {
        if let Some(why) = self.prefs.layers.refusal(layers::Layer::Comments) {
            self.ed.message = why;
            return;
        }
        let Some(o) = self.open.as_mut() else { return };
        let Some(page) = o.project.pages.get(self.ed.page).map(|p| p.id.clone()) else {
            return;
        };
        let mut next = o.project.clone();
        match next.add_comment(&page, Some(at), &state::author_name(), state::now_secs(), text) {
            Ok(id) => {
                o.checkpoint();
                o.project = next;
                self.ed.selection.clear();
                self.ed.message = format!("Comment {id} added.");
                self.ed.comment = Some(id);
                self.ed.set_tool(Tool::Select);
            }
            Err(err) => self.ed.message = err.to_string(),
        }
    }

    /// The layer list: show, hide and lock what the canvas shows. Kept in the preferences.
    fn layers_window(&mut self, ctx: &egui::Context) {
        if !self.show_layers {
            return;
        }
        let mut open = true;
        let mut changed = false;
        egui::Window::new("Layers")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| changed = self.prefs.layers.ui(ui));
        if changed {
            self.layers_changed();
        }
        self.set_layers_open(open);
    }

    /// Open or close the Layers window, and keep that in the preferences for the next start.
    fn set_layers_open(&mut self, open: bool) {
        self.show_layers = open;
        if self.prefs.show_layers != open {
            self.prefs.show_layers = open;
            self.prefs.save();
        }
    }

    /// What the assistant and the docked columns draw this frame: the window's width less a
    /// canvas of at least [`dock::MIN_CANVAS`], shared out by [`dock::fit`] (#2034).
    fn dock_plan(&self, ctx: &egui::Context) -> DockPlan {
        let drawn = |id: egui::Id, kept: f32| {
            egui::containers::panel::PanelState::load(ctx, id).map_or(kept, |s| s.rect.width())
        };
        let mut columns: [Vec<dock::Pane>; 2] = Default::default();
        let mut wants = [None; 3];
        if self.prefs.show_assistant {
            let id = dock_panel_id("assistant", self.prefs.dock.assistant_side, self.dock_gen, false);
            let kept = self
                .prefs
                .dock
                .assistant_width
                .clamp(dock::ASSISTANT_MIN_WIDTH, dock::MAX_WIDTH);
            wants[0] = Some(drawn(id, kept));
        }
        if let Some(open) = self.open.as_ref() {
            for (k, dock_side) in [dock::Side::Left, dock::Side::Right].into_iter().enumerate() {
                // A column with nothing to show is left out, so the canvas takes its place.
                columns[k] = self
                    .prefs
                    .dock
                    .column(dock_side)
                    .into_iter()
                    .filter(|p| pane_has_content(*p, open, &self.ed))
                    .collect();
                if let (Some(width), false) = (self.prefs.dock.column_width(dock_side), columns[k].is_empty()) {
                    wants[k + 1] = Some(drawn(dock_panel_id("dock", dock_side, self.dock_gen, false), width));
                }
            }
        }
        // A few points spare for the panels' borders and rounding to whole pixels.
        let mins = [dock::ASSISTANT_MIN_WIDTH, dock::MIN_WIDTH, dock::MIN_WIDTH];
        let asked: Vec<(Option<f32>, f32)> = wants.iter().copied().zip(mins).collect();
        let fitted = dock::fit(ctx.available_rect().width() - 8.0, &asked);
        let mut widths = [None; 3];
        let mut squeezed = [false; 3];
        for k in 0..3 {
            widths[k] = fitted.get(k).copied().flatten();
            squeezed[k] = widths[k] != wants[k];
        }
        DockPlan {
            columns,
            widths,
            squeezed,
        }
    }

    /// The docked panels, one column on each side, as `plan` lays them out (#2034).
    fn dock_columns(&mut self, ctx: &egui::Context, plan: &DockPlan, page_actions: &mut Vec<Action>) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let t = theme::Theme::of(ctx);
        dock::publish(ctx, &self.prefs.dock);
        for (k, dock_side) in [dock::Side::Left, dock::Side::Right].into_iter().enumerate() {
            let Some(width) = plan.widths[k + 1] else {
                continue;
            };
            let squeezed = plan.squeezed[k + 1];
            let id = dock_panel_id("dock", dock_side, self.dock_gen, squeezed);
            let panel = match dock_side {
                dock::Side::Left => egui::SidePanel::left(id),
                dock::Side::Right => egui::SidePanel::right(id),
            }
            .frame(
                egui::Frame::new()
                    .fill(t.panel)
                    .stroke(Stroke::new(1.0_f32, t.border))
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show_separator_line(false);
            // Squeezed by a narrow window: drawn narrower this frame only, under an id of its
            // own, so the column opens at its kept width again once the window is wide enough.
            let panel = if squeezed {
                panel.exact_width(width)
            } else {
                panel
                    .default_width(width)
                    .width_range(dock::MIN_WIDTH..=dock::MAX_WIDTH)
            };
            let shown = panel.show(ctx, |ui| {
                dock_column(ui, &plan.columns[k], open, &mut self.ed, &mut self.panels, page_actions);
            });
            let dragging = ctx.input(|i| i.pointer.any_down());
            if self
                .prefs
                .dock
                .keep_drawn(Some(dock_side), shown.response.rect.width(), squeezed, dragging)
            {
                self.prefs.save();
            }
        }
    }

    /// The panels floating in windows of their own (#2135): each in a native window where the
    /// system can open more than one, else in a window inside the main one. Closing one docks
    /// the panel again on its side, so it is never lost off screen.
    fn float_windows(&mut self, ctx: &egui::Context, page_actions: &mut Vec<Action>) {
        self.float_typing = false;
        // While an import runs the project is not edited: the floating windows close until it
        // is done, as the other editor windows do (their panels stay floating).
        if self.importing.is_some() {
            return;
        }
        // A value typed in a floating panel is entered when one in the main window would be.
        let enter =
            self.closing == Closing::WaitsForTyped || !self.after_typed.is_empty() || self.assistant.enter_typed;
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let t = theme::Theme::of(ctx);
        let mut closed = Vec::new();
        let mut typing = false;
        let dialog_open = self.dialog.is_some();
        let mut keys = Vec::new();
        // A panel with nothing to show (Panels without a panel layout, Comments on a page
        // without any) stays floating but opens no window, as it opens no column.
        let floating: Vec<dock::Pane> = self
            .prefs
            .dock
            .floating()
            .into_iter()
            .filter(|p| pane_has_content(*p, open, &self.ed))
            .collect();
        self.float_opened.retain(|p, _| floating.contains(p));
        for pane in floating {
            let s = *self.prefs.dock.pane(pane);
            let builder = self
                .float_opened
                .entry(pane)
                .or_insert_with(|| {
                    let b = egui::ViewportBuilder::default()
                        .with_title(format!("{} – WiringCraft", pane.title()))
                        .with_inner_size(s.float_size)
                        .with_min_inner_size(dock::FLOAT_MIN)
                        .with_icon(window_icon());
                    match s.float_at {
                        Some(at) => b.with_position(at),
                        None => b,
                    }
                })
                .clone();
            let id = egui::ViewportId::from_hash_of(("float", pane.title()));
            let (ed, ps) = (&mut self.ed, &mut self.panels);
            let (close, at, size) = ctx.show_viewport_immediate(id, builder, |vctx, class| {
                let mut draw = |ui: &mut egui::Ui| dock_column(ui, &[pane], open, ed, ps, page_actions);
                if class == egui::ViewportClass::Embedded {
                    let mut keep = true;
                    egui::Window::new(pane.title())
                        .id(egui::Id::new(("float", pane.title())))
                        .open(&mut keep)
                        .default_size(s.float_size)
                        .show(vctx, |ui| draw(ui));
                    return (!keep, None, None);
                }
                // Before the panel is drawn, as the main window reads its keys before its panels.
                // The embedded window above shares the main window's input, read there already.
                keys.extend(float_window_keys(vctx, dialog_open, enter));
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(t.panel)
                            .inner_margin(egui::Margin::symmetric(10, 8)),
                    )
                    .show(vctx, |ui| draw(ui));
                typing |= vctx.memory(|m| m.focused()).is_some();
                // Kept as the main window's size is: in the units the window opens at.
                let zoom = vctx.zoom_factor();
                vctx.input(|i| {
                    let v = i.viewport();
                    let scaled = |p: egui::Pos2| [p.x * zoom, p.y * zoom];
                    (
                        v.close_requested(),
                        v.outer_rect
                            .filter(|_| v.minimized != Some(true))
                            .map(|r| scaled(r.min)),
                        v.inner_rect
                            .filter(|_| v.minimized != Some(true))
                            .map(|r| scaled(r.size().to_pos2())),
                    )
                })
            });
            // Sent the restored place this frame: what the window reported was from before it,
            // and is not kept over the restored values.
            let placing = self.float_place.remove(&pane);
            if placing {
                for cmd in float_place_commands(&s, ctx.zoom_factor()) {
                    ctx.send_viewport_cmd_to(id, cmd);
                }
            }
            if close {
                closed.push(pane);
            } else if !placing && self.prefs.dock.pane_mut(pane).keep_float_window(at, size) {
                self.float_unsaved = Some(ctx.input(|i| i.time));
                self.float_moved.insert(pane);
            }
        }
        self.float_typing = typing;
        // They run with the next frame's keys; that frame comes at once.
        if !keys.is_empty() {
            self.float_keys.extend(keys);
            ctx.request_repaint();
        }
        for pane in closed {
            let side = self.prefs.dock.pane(pane).side;
            self.apply_dock_cmd(dock::DockCmd::MoveTo(pane, side));
        }
        if let Some(since) = self.float_unsaved {
            let rested = ctx.input(|i| i.time) - since;
            if rested >= 1.0 {
                self.float_unsaved = None;
                self.float_moved.clear();
                self.prefs.save();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(1.0 - rested));
            }
        }
    }

    /// The user picked or added something whose editor is in the Properties panel (an item on
    /// the sheet, a comment) while that panel is hidden: show it again, on its side and at its
    /// width, as other CAD tools do. Only a new pick does it, so Properties can be hidden while
    /// something stays selected.
    fn show_hidden_editor(&mut self) {
        let now = (self.ed.selection.clone(), self.ed.comment.clone());
        if now == self.editing {
            return;
        }
        let picked = !now.0.is_empty() || now.1.is_some();
        self.editing = now;
        if picked && !self.prefs.dock.properties.shown {
            self.set_pane_shown(dock::Pane::Properties, true);
            self.ed.message = "The Properties panel is shown again to edit what was picked.".into();
        }
    }

    /// Show or hide side panel `p` (View > Dockable panels), kept in the preferences. A hidden
    /// panel keeps its side and width for when it shows again.
    fn set_pane_shown(&mut self, p: dock::Pane, shown: bool) {
        let s = self.prefs.dock.pane_mut(p);
        if s.shown == shown {
            return;
        }
        s.shown = shown;
        self.prefs.save();
        self.ed.message = format!("The {} panel is {}.", p.title(), if shown { "shown" } else { "hidden" });
    }

    /// Put panel layout `l` in place (Restore or Reset panel layout) and keep it.
    fn apply_panel_layout(&mut self, l: dock::PanelLayout) {
        self.prefs.dock = l.dock;
        // A floating window already open moves to the layout's place and size.
        self.float_opened.clear();
        self.float_place = self.prefs.dock.floating().into_iter().collect();
        self.prefs.show_assistant = l.assistant;
        // The columns open at the layout's widths, not the ones they had.
        self.dock_gen = self.dock_gen.wrapping_add(1);
        self.prefs.save();
        self.set_layers_open(l.layers);
    }

    /// Apply the move or hide picked in a panel header's menu this frame.
    fn apply_dock_cmd(&mut self, cmd: dock::DockCmd) {
        match cmd {
            dock::DockCmd::Hide(p) => self.set_pane_shown(p, false),
            dock::DockCmd::MoveTo(p, side) => {
                self.prefs.dock.move_to(p, side);
                self.dock_gen = self.dock_gen.wrapping_add(1);
                self.prefs.save();
                self.ed.message = format!("The {} panel is on the {} side now.", p.title(), side.name());
            }
            dock::DockCmd::Float(p) => {
                self.prefs.dock.float(p);
                self.dock_gen = self.dock_gen.wrapping_add(1);
                self.prefs.save();
                self.ed.message = format!(
                    "The {} panel is in a window of its own now; its ⋯ menu docks it again.",
                    p.title()
                );
            }
            dock::DockCmd::MoveAssistant(side) => {
                self.prefs.dock.assistant_side = side;
                self.prefs.save();
                self.ed.message = format!("The assistant is on the {} side now.", side.name());
            }
        }
    }

    /// The layer list changed: save it and apply it to the editor at once, so a command run
    /// before the canvas is drawn again (Delete, Cut, Rotate…) does not act on an item that
    /// was just hidden or locked.
    fn layers_changed(&mut self) {
        self.prefs.save();
        self.apply_layers();
    }

    /// Hand the layer list to the editor and drop what it no longer lets be selected.
    fn apply_layers(&mut self) {
        self.ed.layers = self.prefs.layers.clone();
        let layers = &self.ed.layers;
        self.ed.selection.retain(|s| layers.may_select(s));
    }

    /// The terminal strip editor, while open and its project is.
    fn strip_editor_window(&mut self, ctx: &egui::Context) {
        let (Some(ed), Some(open)) = (self.strip_editor.as_mut(), self.open.as_mut()) else {
            self.strip_editor = None;
            return;
        };
        // The window belongs to the project it was opened in: another project opened since
        // (or a shared session joined) closes it, so nothing typed in it lands there.
        if ed.owner.as_deref() != Some(open.dir.as_path()) {
            self.strip_editor = None;
            return;
        }
        if !ed.show(ctx, open) {
            self.strip_editor = None;
        }
    }

    /// The Library manager, while open and its project is; a symbol it opens goes to the symbol
    /// editor.
    fn library_manager_window(&mut self, ctx: &egui::Context) {
        let (Some(m), Some(open)) = (self.library_manager.as_mut(), self.open.as_mut()) else {
            self.library_manager = None;
            return;
        };
        // The window belongs to the project it was opened in, as the strip editor does.
        if m.owner.as_deref() != Some(open.dir.as_path()) {
            self.library_manager = None;
            return;
        }
        m.shared = self.share.active();
        let (keep, out) = m.show(ctx, open, &mut self.library_syncs);
        if !keep {
            self.library_manager = None;
        }
        match out {
            library_manager::Outcome::Edit { id, symbol, source } => {
                self.edit_symbol_from_manager(&id, *symbol, &source);
            }
            // The same file picker and import as the panel layout's Attach buttons.
            library_manager::Outcome::Attach(kind, part) => {
                self.queue(Pending::Attach(kind, part));
                ctx.request_repaint();
            }
            library_manager::Outcome::None => {}
        }
    }

    /// Report the library syncs that finished: in the Library manager when it is open for
    /// their project, else on the main window's message line, so a sync whose window was
    /// closed still says how it went. A sync that went through reads the library again.
    fn poll_library_syncs(&mut self, ctx: &egui::Context) {
        for done in self.library_syncs.poll() {
            let here = self.open.as_mut().filter(|o| o.dir == done.dir);
            if let Some(open) = here {
                if done.ok {
                    open.refresh_library();
                }
                if let Some(m) = self
                    .library_manager
                    .as_mut()
                    .filter(|m| m.owner.as_deref() == Some(done.dir.as_path()))
                {
                    m.message = done.message;
                    continue;
                }
            }
            self.ed.message = done.message;
        }
        if self.library_syncs.any() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// Open `symbol` (from library `source`) in the symbol editor, as Edit symbol does.
    fn edit_symbol_from_manager(&mut self, id: &str, symbol: wc_core::Symbol, source: &str) {
        let Some(open) = self.open.as_ref() else { return };
        if self.symbol_editor.is_some() {
            if let Some(m) = self.library_manager.as_mut() {
                m.message = "The symbol editor is open already: close it first.".into();
            }
            return;
        }
        let targets = wc_library::Library::open(&open.dir, &open.project)
            .map(|l| folder_targets(&l, open))
            .unwrap_or_default();
        let mut ed = symbol_editor::SymbolEditor::edit(id, symbol, source, targets);
        ed.owner = Some(open.dir.clone());
        ed.choices = open.library.iter().map(|e| (e.id.clone(), e.name.clone())).collect();
        self.symbol_editor = Some(ed);
    }

    /// Show a find hit: open its page and select the item.
    fn show_found(&mut self, page: &str, select: Option<Selection>) {
        let Some(o) = self.open.as_ref() else { return };
        let Some(i) = o.project.pages.iter().position(|p| p.id == page) else {
            self.ed.message = "That page is gone.".into();
            return;
        };
        self.ed.panel = None;
        if self.ed.page != i {
            // A wire started on the other page cannot end on this one.
            self.ed.wire = None;
        }
        self.ed.page = i;
        self.ed.set_tool(Tool::Select);
        self.ed.view.fit = true;
        // A hit on a hidden or locked layer would be dropped from the selection on the next
        // frame without a word: say why instead.
        let note = select.as_ref().and_then(|s| self.prefs.layers.unselectable_note(s));
        self.ed.selection = self.prefs.layers.keep(select.into_iter().collect());
        // Each go-to shows only its own note: a note from an earlier hit is cleared.
        let note = note.unwrap_or_default();
        if let Some(find) = self.find.as_mut() {
            find.message = note.clone();
        }
        self.ed.message = note;
    }

    /// Replace in the ticked find hits, as one undo step.
    fn replace_found(&mut self) {
        let (Some(find), Some(open)) = (self.find.as_mut(), self.open.as_mut()) else {
            return;
        };
        let hits = find.chosen_hits();
        find.message = match open.replace_found(&hits, &find.query, &find.with, find.options()) {
            Ok(n) => find.replaced_note(n, &hits),
            Err(e) => e,
        };
        // The items replaced may no longer match; what is selected may be gone.
        self.ed.selection.clear();
    }

    fn symbol_editor_window(&mut self, ctx: &egui::Context) {
        let Some(ed) = self.symbol_editor.as_mut() else { return };
        // The editor belongs to the project it was opened in: its library folders are that
        // project's. Another project opened since closes it.
        if ed.owner.as_deref() != self.open.as_ref().map(|o| o.dir.as_path()) {
            self.symbol_editor = None;
            return;
        }
        let lib = self
            .open
            .as_ref()
            .map(|o| wc_library::Library::open(&o.dir, &o.project).map_err(|e| e.to_string()));
        let mut read = |id: &str| match &lib {
            Some(Ok(l)) => l.symbol(id).map_err(|e| e.to_string()),
            Some(Err(e)) => Err(e.clone()),
            None => Err("no project is open".to_owned()),
        };
        let (saved, keep) = ed.show(ctx, &mut read);
        if !keep {
            self.symbol_editor = None;
        }
        if let Some(saved) = saved {
            self.symbol_saved(saved);
        }
    }

    /// After the symbol editor saved: tell what the project gets, and update its copy when the
    /// pages use the symbol.
    fn symbol_saved(&mut self, saved: crate::symbol_editor::Saved) {
        let Some(open) = self.open.as_mut() else { return };
        open.refresh_library();
        let lib = match wc_library::Library::open(&open.dir, &open.project) {
            Ok(l) => l,
            Err(e) => {
                self.ed.message = format!("Symbol {} saved, but the project's copy was not updated: {e}", saved.id);
                return;
            }
        };
        // The project takes a symbol from the first library that has it: when that is another
        // folder, the saved file is not what the project gets, now or when it is placed.
        if let Some(first) = lib.locate(wc_core::lock::ItemKind::Symbol, &saved.id)
            && first.source != saved.source
        {
            // A used symbol stays as the project has it, which may be an older version or a
            // copy from yet another library; an unused one would come from the first library.
            let keeps = if open.symbols.contains_key(&saved.id) {
                "the project keeps the copy it has".to_owned()
            } else {
                format!("placing it takes the one from {}", first.source)
            };
            self.ed.message = format!(
                "Symbol {} saved into {}, but library {} comes first and has a symbol with the same id; {keeps}.",
                saved.id, saved.source, first.source
            );
            return;
        }
        if !open.symbols.contains_key(&saved.id) {
            self.ed.message = format!("Symbol {} saved; it is in the place list.", saved.id);
            return;
        }
        // Wires on a pin the new version no longer has would point at nothing: say which, and
        // leave the project's copy as it is.
        let dangling = state::dangling_pins(&open.project, &saved.id, &saved.symbol);
        if !dangling.is_empty() {
            self.ed.message = format!(
                "Symbol {} saved, but the project keeps its old version: wires end on pins it no longer has ({}). Rename those pins back, or move the wires, then update the library.",
                saved.id,
                dangling.join(", ")
            );
            return;
        }
        match open.take_saved_symbol(&lib, &saved.id) {
            Ok(()) => {
                open.refresh_library();
                self.ed.message = format!("Symbol {} saved and updated on the pages that use it.", saved.id);
            }
            Err(e) => {
                self.ed.message = format!("Symbol {} saved, but the project's copy was not updated: {e}", saved.id)
            }
        }
    }
}

/// The page properties dialog's OK: refused when the page was removed, or when someone else
/// opened it while the dialog was open.
/// A page's own title-block fields as the page properties show them, key and value.
fn own_fields(p: &wc_core::Page) -> Vec<(String, String)> {
    p.title_field_keys()
        .into_iter()
        .map(|k| {
            let v = p.title_block.get(&k).cloned().unwrap_or_default();
            (k, v)
        })
        .collect()
}

/// The fields of `draft` whose value differs from when the dialog opened (`loaded`).
fn changed_fields(
    loaded: &[(String, String)],
    draft: &[(String, String)],
) -> std::collections::BTreeMap<String, String> {
    draft
        .iter()
        .filter(|(k, v)| {
            loaded
                .iter()
                .find(|(lk, _)| lk == k)
                .is_none_or(|(_, lv)| lv.trim() != v.trim())
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod report_csv_tests {
    use super::report_csv;

    fn table() -> wc_report::Table {
        wc_report::Table {
            columns: vec!["Tag".into(), "Note".into()],
            rows: vec![vec!["K1".into(), "Relé, 24 V".into()]],
            ..Default::default()
        }
    }

    #[test]
    fn excel_csv_is_semicolon_separated_with_a_utf8_bom() {
        let bytes = report_csv(&table(), true).into_bytes();
        let mut want = vec![0xEF, 0xBB, 0xBF];
        want.extend_from_slice("Tag;Note\r\nK1;Relé, 24 V\r\n".as_bytes());
        assert_eq!(bytes, want);
    }

    #[test]
    fn plain_csv_is_comma_separated_without_a_bom() {
        assert_eq!(report_csv(&table(), false), "Tag,Note\r\nK1,\"Relé, 24 V\"\r\n");
    }
}

#[cfg(test)]
mod page_field_tests {
    use super::changed_fields;

    #[test]
    fn only_fields_changed_in_the_dialog_are_saved() {
        let row = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let loaded = [row("revision", "A"), row("date", ""), row("checked_by", "OH")];
        let draft = [row("revision", "A"), row("date", "2026-11-18"), row("checked_by", " ")];
        let got = changed_fields(&loaded, &draft);
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got["date"], "2026-11-18");
        assert_eq!(got["checked_by"], " ", "a cleared field is sent to be cleared");
        assert!(!got.contains_key("revision"), "unchanged: a newer value is kept");
    }
}

#[allow(clippy::too_many_arguments)]
fn confirm_page_props(
    o: &mut Open,
    ed: &Editor,
    id: &str,
    number: &str,
    title: &str,
    size: wc_core::PageSize,
    // `None`: the type was not changed in the dialog, and the page keeps the one it has now.
    kind: Option<state::PageKind>,
    fields: &std::collections::BTreeMap<String, String>,
    // `None`: the title block choice was not changed; `Some(None)`: the project's template.
    template: Option<Option<&str>>,
) -> Result<usize, String> {
    let (i, now) = o
        .project
        .pages
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == id)
        .map(|(i, p)| (i, state::PageKind::of(p)))
        .ok_or_else(|| "This page was removed by another participant.".to_owned())?;
    if let Some(name) = ed.held_by.get(id) {
        return Err(format!(
            "{name} has this page open; it is read-only here until they leave it."
        ));
    }
    let kind = kind.unwrap_or(now);
    let Some(template) = template else {
        return o.set_page_props(i, number, title, size, kind, Some(fields));
    };
    // A title block that is not saved is refused before anything changes (#2173 review).
    let template = o.saved_title_block_name(template)?;
    // The page's properties and its title block are one undo step.
    let mark = o.undo_mark();
    let id = id.to_owned();
    let result = o
        .set_page_props(i, number, title, size, kind, Some(fields))
        .and_then(|i| {
            o.set_page_template(i, template.as_deref())?;
            Ok(i)
        });
    o.squash_undo(mark);
    if result.is_err() && o.undo_mark() > mark {
        o.undo();
    }
    result.map(|_| o.project.pages.iter().position(|p| p.id == id).unwrap_or(0))
}

/// The shown panel's id and its picked item with that item's place, kept before a shared-session
/// sync, undo or redo so `follow_panel_pick` can find them again afterwards.
fn panel_pick_before(
    ed: &Editor,
    project: &wc_core::Project,
) -> Option<(String, Option<(usize, wc_core::panel::PanelItem)>)> {
    let p = project.panels.get(ed.panel?)?;
    let pick = ed.panel_pick.and_then(|i| Some((i, p.items.get(i)?.clone())));
    Some((p.id.clone(), pick))
}

/// A click on a result in the Check results dialog: page `i` (`pg`) is shown (a panel layout shown
/// closes, as from the Pages list) with the result's symbol or wire selected.
fn show_check_result(ed: &mut Editor, pg: &wc_core::project::Page, i: usize, item: Option<String>) {
    ed.show_page(i);
    ed.set_tool(Tool::Select);
    ed.view.fit = true;
    ed.selection = item
        .and_then(|it| {
            if pg.symbol(&it).is_some() {
                Some(Selection::Symbol(it))
            } else if pg.wires.iter().any(|w| w.id == it) {
                Some(Selection::Wire(it))
            } else {
                None
            }
        })
        .into_iter()
        .collect();
}

/// After a shared-session sync, or an undo or redo: show panel `id` and pick its item again, wherever they are now.
/// A device is found by its tag; a rail or duct by its kind and exact place and size, at its old
/// place in the list when it is still there. A panel or item that is gone is no longer shown or
/// picked.
fn follow_panel_pick(
    ed: &mut Editor,
    project: &wc_core::Project,
    id: &str,
    pick: Option<&(usize, wc_core::panel::PanelItem)>,
) {
    use wc_core::panel::PanelItem;
    let Some((pi, panel)) = project.panels.iter().enumerate().find(|(_, p)| p.id == id) else {
        ed.panel = None;
        ed.panel_pick = None;
        return;
    };
    ed.panel = Some(pi);
    ed.panel_pick = pick.and_then(|(old, item)| match item {
        PanelItem::Device { tag, .. } => panel
            .items
            .iter()
            .position(|i| matches!(i, PanelItem::Device { tag: t, .. } if t == tag)),
        PanelItem::Rail { .. } | PanelItem::Duct { .. } => {
            if panel.items.get(*old) == Some(item) {
                Some(*old)
            } else {
                panel.items.iter().position(|i| i == item)
            }
        }
    });
}

/// Who holds the page action `a` would change, in a shared session: then it is refused. Page
/// actions (properties, delete, move up or down) are about the current page even while a panel
/// is shown; canvas actions only when the page itself is shown, as in the panel view they work
/// on the panel.
/// Why Copy, Cut and Duplicate leave a selection of only these alone.
const NOT_COPIED: &str = "revision clouds and the revision table are not copied.";

/// Whether `sel` holds something, but only revision clouds and the revision table, which a
/// copy leaves out: then Copy, Cut and Duplicate say so rather than do nothing without a word.
fn only_uncopied(sel: &[Selection]) -> bool {
    !sel.is_empty()
        && sel
            .iter()
            .all(|s| matches!(s, Selection::Cloud(_) | Selection::RevisionTable))
}

/// OK in the folder dialog: rename folder `rename`, or put the page with id `id` in folder
/// `name` (out of every folder when blank, unless `new` asks for a new folder). A page going
/// into a folder that has pages goes directly after them; a new folder leaves the page where
/// it is. Returns the page's index when it moved, and a message for the status line ("merged
/// into folder X" when a rename joined two folders).
fn page_folder_ok(
    o: &mut Open,
    id: &str,
    rename: Option<&str>,
    new: bool,
    name: &str,
) -> Result<(Option<usize>, String), String> {
    if let Some(from) = rename {
        let done = o.rename_page_folder(from, name)?;
        let say = if done.merged {
            format!("Merged into folder {}.", done.name)
        } else {
            String::new()
        };
        return Ok((None, say));
    }
    if new && name.trim().is_empty() {
        return Err("A folder needs a name.".into());
    }
    let page = o
        .project
        .pages
        .iter()
        .position(|p| p.id == id)
        .ok_or("that page is no longer in the project")?;
    let folder = if name.trim().is_empty() {
        None
    } else {
        let name = wc_core::folder_name(name).map_err(|e| state::capital(&e.to_string()))?;
        Some(o.project.folder_spelling(&name, None))
    };
    let to = o.project.folder_place(page, folder.as_deref());
    o.place_page(page, to, Some(folder.as_deref()))
        .map(|i| (Some(i), String::new()))
}

fn held_for(a: Action, ed: &Editor, project: &wc_core::Project) -> Option<String> {
    // With a panel shown Duplicate and Mirror still work on the schematic page under it (Delete
    // and Rotate go to the panel's picked device instead; Select all, Copy, Cut and Paste are
    // off), so they follow that page's hold.
    let on_page_under_panel = ed.panel.is_some() && matches!(a, Action::Duplicate | Action::Mirror);
    let name = if a.edits_page_itself() || on_page_under_panel {
        let page = project.pages.get(ed.page)?;
        // Moving a page up or down renumbers its neighbour too.
        let neighbour = match a {
            Action::PageUp => ed.page.checked_sub(1).and_then(|i| project.pages.get(i)),
            Action::PageDown => project.pages.get(ed.page + 1),
            _ => None,
        };
        ed.held_by
            .get(&page.id)
            .or_else(|| neighbour.and_then(|n| ed.held_by.get(&n.id)))
            .map(String::as_str)
    } else if a.edits_page() {
        ed.held_page(project)
    } else {
        None
    };
    name.map(str::to_owned)
}

/// A note across the top of the canvas: someone else has this page open, so it is read-only.
fn read_only_banner(ui: &egui::Ui, t: &theme::Theme, name: &str) {
    let p = ui.painter();
    let galley = p.layout_no_wrap(
        format!("Read-only: {name} has this page open"),
        egui::FontId::proportional(13.0),
        t.text,
    );
    let top = ui.max_rect().center_top() + Vec2::new(0.0, 12.0);
    let rect = egui::Rect::from_center_size(
        top + Vec2::new(0.0, galley.size().y / 2.0 + 6.0),
        galley.size() + Vec2::new(24.0, 12.0),
    );
    p.rect_filled(rect, 6.0, t.surface);
    p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, t.warning), egui::StrokeKind::Inside);
    p.galley(rect.min + Vec2::new(12.0, 6.0), galley, t.text);
}

/// Why a recent project folder cannot be opened, or `None` when it is a folder. A folder that
/// cannot be read keeps the reason, so it is not taken for a missing one.
fn recent_problem(d: &Path) -> Option<String> {
    match std::fs::metadata(d) {
        Ok(m) if m.is_dir() => None,
        Ok(_) => Some("not a folder".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some("folder not found".into()),
        Err(e) => Some(format!("cannot be read: {e}")),
    }
}

/// The start screen shown when no project is open: a card with the two ways in and the
/// recently opened projects. A recent folder that is gone is shown muted, and any entry can be
/// taken out of the list from its right-click menu (`forget`).
fn welcome(
    ui: &mut egui::Ui,
    t: &theme::Theme,
    recent: &[PathBuf],
    start: &mut Option<Action>,
    open_recent: &mut Option<PathBuf>,
    forget: &mut Option<PathBuf>,
) {
    let width = 440.0;
    ui.add_space((ui.available_height() * 0.18).max(24.0));
    ui.vertical_centered(|ui| {
        ui.set_max_width(width);
        egui::Frame::new()
            .fill(t.surface)
            .stroke(Stroke::new(1.0_f32, t.border))
            .corner_radius(12.0)
            .shadow(ui.visuals().window_shadow)
            .inner_margin(egui::Margin::same(28))
            .show(ui, |ui| {
                ui.set_width(width - 56.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(44.0), egui::Sense::hover());
                    chrome::logo(ui.painter(), r, t);
                    ui.add_space(8.0);
                    ui.label(RichText::new("WiringCraft").font(theme::strong(22.0)).color(t.text));
                    ui.label(RichText::new("Electrical schematics, kept in plain files.").color(t.muted));
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - 236.0) / 2.0);
                        let primary = egui::Button::new(RichText::new("New project").color(egui::Color32::WHITE))
                            .fill(t.accent)
                            .min_size(Vec2::new(114.0, 30.0));
                        if ui.add(primary).clicked() {
                            *start = Some(Action::NewProject);
                        }
                        if ui
                            .add(egui::Button::new("Open…").min_size(Vec2::new(114.0, 30.0)))
                            .clicked()
                        {
                            *start = Some(Action::Open);
                        }
                    });
                    let pm = Action::ProjectManager.info();
                    if ui.link(pm.label).on_hover_text(pm.tip).clicked() {
                        *start = Some(Action::ProjectManager);
                    }
                });
                if !recent.is_empty() {
                    ui.add_space(18.0);
                    panels::section(ui, "Recent projects", None);
                    // Every entry stays reachable in a short window.
                    egui::ScrollArea::vertical().id_salt("recent").show(ui, |ui| {
                        for d in recent {
                            let (name, problem, hover) = chrome::recent_entry(d);
                            let (dot, text) = match problem {
                                None => (t.accent, RichText::new(name)),
                                Some(_) => (t.muted, RichText::new(name).color(t.muted)),
                            };
                            let r = panels::row(ui, false, panels::Lead::Dot(dot), text, false).on_hover_text(hover);
                            if r.clicked() {
                                *open_recent = Some(d.clone());
                            }
                            r.context_menu(|ui| {
                                if ui.button("Remove from recent projects").clicked() {
                                    *forget = Some(d.clone());
                                    ui.close_menu();
                                }
                            });
                        }
                    });
                }
            });
    });
}

/// How much of the log a problem report shows and copies (GitHub takes about 65 000 characters).
const REPORT_LOG_BYTES: usize = 60_000;
/// How much of the log's end goes into the report form itself (the link has a size limit).
const REPORT_FORM_BYTES: usize = 1_500;

/// The "Include this log" box: whether it can be used and whether it shows ticked. An empty log
/// has nothing to include, so the box is greyed out and unticked whatever was chosen.
fn include_log_box(log: &str, include: bool) -> (bool, bool) {
    let enabled = !log.is_empty();
    (enabled, enabled && include)
}

/// The report form's fields and the text for the clipboard: the log goes in only when the person
/// chose to include it and there is one.
fn report_request(log: &str, include: bool) -> (feedback::Request, Option<String>) {
    let mut request = feedback::Request::default();
    if include && !log.is_empty() {
        request.detail = report_detail(log);
        return (request, Some(log.to_owned()));
    }
    (request, None)
}

/// The "how to make it happen again" field of a report: the end of the log.
fn report_detail(log: &str) -> String {
    let mut start = log.len().saturating_sub(REPORT_FORM_BYTES);
    while !log.is_char_boundary(start) {
        start += 1;
    }
    let tail = &log[start..];
    let tail = if start > 0 {
        tail.split_once('\n').map_or(tail, |(_, rest)| rest)
    } else {
        tail
    };
    format!("End of the WiringCraft log (paste the whole log from the clipboard if it helps):\n```\n{tail}```\n")
}

impl App {
    /// Write new status messages and message boxes to the log, once each.
    fn log_messages(&mut self) {
        for (level, text) in self.new_messages() {
            applog::log(level, &text);
        }
    }

    /// Show the message box `shown`, and log `logged` instead of it.
    fn show_message_logged_as(&mut self, shown: String, logged: String) {
        self.log_instead = Some((shown.clone(), logged));
        self.dialog = Some(Dialog::Message(shown));
    }

    /// Status messages and message boxes not logged yet. A message box is logged once while it
    /// is open; after it closes, the same text is logged again the next time it shows.
    fn new_messages(&mut self) -> Vec<(applog::Level, String)> {
        let mut new = Vec::new();
        if !self.ed.message.is_empty() && self.ed.message != self.logged.0 {
            self.logged.0 = self.ed.message.clone();
            new.push((applog::Level::Info, self.logged.0.clone()));
        }
        match &self.dialog {
            Some(Dialog::Message(m)) if *m != self.logged.1 => {
                self.logged.1 = m.clone();
                let text = match &self.log_instead {
                    Some((shown, instead)) if shown == m => instead.clone(),
                    _ => m.clone(),
                };
                new.push((applog::Level::Warn, text));
            }
            Some(Dialog::Message(_)) => {}
            _ => self.logged.1.clear(),
        }
        new
    }
}

/// The custom sheet "Custom size…" starts from: the size shown, as it is drawn (A4 portrait
/// gives 210 x 297 mm).
fn custom_from(size: PageSize) -> PageSize {
    let (w, h) = size.mm();
    PageSize::Custom {
        width: w.round() as u32,
        height: h.round() as u32,
    }
}

fn main() -> eframe::Result {
    // Started by Claude Code as the assistant's MCP server: pass messages to the running app.
    let mut args = std::env::args_os();
    if args.nth(1).is_some_and(|a| a == "--mcp-bridge") {
        let addr = args
            .next()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_default();
        let token = std::env::var(wc_agent::bridge::TOKEN_VAR).unwrap_or_default();
        if let Err(e) = wc_agent::bridge::proxy(&addr, &token) {
            eprintln!("wiringcraft-app --mcp-bridge {addr}: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    applog::init();
    let dir = std::env::args_os().nth(1).map(PathBuf::from);
    let wanted = std::env::var(RENDERER_VAR).ok();
    let options = eframe::NativeOptions {
        viewport: main_viewport(&Prefs::load().window),
        renderer: renderer_for(wanted.as_deref()),
        event_loop_builder: quit_through_exit(),
        ..Default::default()
    };
    // No usable OpenGL (a remote desktop session, a virtual machine, a missing graphics driver
    // often offer only OpenGL 1.1): start again on wgpu (Direct3D, Metal or Vulkan, with a
    // software fallback). A window system cannot be started twice in one process, so this is a
    // new process. Some OpenGL failures panic inside eframe instead of returning an error, so a
    // panic before the app has started falls back the same way. Set WIRINGCRAFT_RENDERER=wgpu
    // to skip the first try.
    let fallback = falls_back(wanted.as_deref());
    if fallback {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            default_hook(info);
            if !STARTED.load(Ordering::SeqCst) {
                // Leave at once: waiting here would keep this process's half-made window on
                // screen while the new one runs.
                restart_with_wgpu(&format!("{info}"), false);
            }
        }));
    }
    let result = eframe::run_native(
        "WiringCraft",
        options,
        Box::new(|cc| {
            STARTED.store(true, Ordering::SeqCst);
            ask_before_terminate(&cc.egui_ctx);
            Ok(Box::new(App::new(cc, dir)))
        }),
    );
    if let Err(e) = &result
        && fallback
        && !STARTED.load(Ordering::SeqCst)
    {
        restart_with_wgpu(&e.to_string(), true);
    }
    result
}

/// On macOS, leave out winit's default application menu. Its Quit item (Cmd+Q) ends the app
/// at once, without the unsaved-changes question that File > Exit and the close button ask
/// (#2050). Without that menu Cmd+Q reaches the app as a key press and runs File > Exit.
#[cfg(target_os = "macos")]
fn quit_through_exit() -> Option<eframe::EventLoopBuilderHook> {
    Some(Box::new(|builder| {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
    }))
}

/// On macOS, Quit from the Dock, logging out and shutting down ask the app to `terminate:`.
/// winit's application delegate does not answer `applicationShouldTerminate:`, so AppKit ends
/// the app at once, without the unsaved-changes question (#2063). This adds that answer to
/// the delegate: the terminate is called off and the window is asked to close instead, which
/// runs the same question as the close button and File > Exit. Saved, or not saved, the app
/// then ends; Cancel keeps it open. A logout or shutdown is called off too, as macOS does for
/// any app that cancels, and can be started again once the work is saved.
#[cfg(target_os = "macos")]
fn ask_before_terminate(ctx: &egui::Context) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, msg_send, sel};

    /// `NSTerminateCancel` of `NSApplicationTerminateReply`.
    const TERMINATE_CANCEL: usize = 0;

    /// The window the terminate is turned into a close of.
    static CONTEXT: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

    /// `-[delegate applicationShouldTerminate:]`.
    unsafe extern "C-unwind" fn should_terminate(_this: *mut AnyObject, _cmd: Sel, _app: *mut AnyObject) -> usize {
        if let Some(ctx) = CONTEXT.get() {
            terminate_as_close(ctx);
        }
        TERMINATE_CANCEL
    }

    if CONTEXT.set(ctx.clone()).is_err() {
        return; // Added already.
    }
    // SAFETY: called on the main thread once winit has made NSApp and set its delegate (the
    // app is built inside the running event loop). `sharedApplication` and `delegate` take no
    // arguments and return objects; a missing delegate is checked for.
    let delegate: *mut AnyObject = unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        msg_send![app, delegate]
    };
    // SAFETY: `delegate` is a live object, checked for null.
    let Some(delegate) = (unsafe { delegate.as_ref() }) else {
        return;
    };
    let class: *const AnyClass = delegate.class();
    // SAFETY: `should_terminate` has the C signature of `applicationShouldTerminate:` (self,
    // _cmd, the NSApplication sender; NSUInteger result), which "Q@:@" spells. class_addMethod
    // adds it only when winit's delegate class has no such method, and never replaces one.
    unsafe {
        let imp = std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, Imp>(
            should_terminate,
        );
        objc2::ffi::class_addMethod(
            class.cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        );
    }
}

/// Turn a terminate (Dock > Quit, logout, shutdown) into a close of the main window, which asks
/// about unsaved changes as its close button does. A minimized window is restored and brought
/// to the front first, so the question shows instead of waiting unseen in the Dock (#2154
/// review).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn terminate_as_close(ctx: &egui::Context) {
    for cmd in [
        egui::ViewportCommand::Minimized(false),
        egui::ViewportCommand::Focus,
        egui::ViewportCommand::Close,
    ] {
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, cmd);
    }
}

/// Only macOS asks the app before it terminates: nothing to add elsewhere.
#[cfg(not(target_os = "macos"))]
fn ask_before_terminate(_ctx: &egui::Context) {}

/// The Project properties form for project `o`, as the open project's
/// ([`Dialog::with_other`] makes it another project's).
fn project_props_dialog(o: &state::Open) -> Dialog {
    let meta = &o.project.meta;
    let locations: Vec<(String, String)> = meta
        .locations
        .iter()
        .map(|l| (l.path.clone(), l.description.clone()))
        .collect();
    Dialog::ProjectProps {
        name: meta.name.clone(),
        fields: form_fields(&meta.title_block),
        loaded_locations: locations.clone(),
        locations,
        revisions: state::RevisionRow::of(&meta.revisions),
        loaded_revisions: state::RevisionRow::of(&meta.revisions),
        pdf_reports: meta.pdf_reports.as_ref().map(|_| pdf_report_kinds(meta)),
        loaded_pdf_reports: meta.pdf_reports.as_ref().map(|_| pdf_report_kinds(meta)),
        pdf_reports_unknown: pdf_report_choice(meta).1,
        reserve: reserve_text(meta.wire_reserve),
        loaded_reserve: reserve_text(meta.wire_reserve),
        depth: reserve_text(meta.duct_depth),
        loaded_depth: reserve_text(meta.duct_depth),
        rail_reserve: reserve_text(meta.rail_reserve),
        loaded_rail_reserve: reserve_text(meta.rail_reserve),
        other: None,
    }
}

/// The Project preview of `other`: its first page, fitted, with every page held (read-only)
/// and the Pan tool on, so a drag pans and nothing on the page can be changed.
fn project_preview_dialog(other: state::Open) -> Dialog {
    let mut ed = Editor::default();
    ed.held_by = other
        .project
        .pages
        .iter()
        .map(|p| (p.id.clone(), "Preview".to_owned()))
        .collect();
    ed.view_tool = Some(canvas::ViewTool::Pan);
    Dialog::ProjectPreview {
        other: Box::new(other),
        ed: Box::new(ed),
    }
}

/// The Project preview's contents: the page shown with Previous / Next and a page list, then
/// the page drawn as the canvas draws it, read-only. Returns whether Close was clicked.
fn project_preview_ui(ui: &mut egui::Ui, other: &mut state::Open, ed: &mut Editor, screen_height: f32) -> bool {
    let mut close = false;
    let count = other.project.pages.len();
    ui.label(RichText::new(format!("{} ({})", other.project.meta.name, other.dir.display())).strong());
    if count == 0 {
        ui.label("This project has no pages.");
    } else {
        let label = |i: usize| {
            other
                .project
                .pages
                .get(i)
                .map(|p| {
                    format!("Page {} of {count}: {} {}", i + 1, p.number, p.title)
                        .trim_end()
                        .to_owned()
                })
                .unwrap_or_default()
        };
        let mut page = ed.page.min(count - 1);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new("◀ Previous"))
                .on_hover_text("Show the page before this one")
                .clicked()
            {
                page -= 1;
            }
            egui::ComboBox::from_id_salt("project-preview-page")
                .selected_text(label(page))
                .show_ui(ui, |ui| {
                    for i in 0..count {
                        ui.selectable_value(&mut page, i, label(i));
                    }
                });
            if ui
                .add_enabled(page + 1 < count, egui::Button::new("Next ▶"))
                .on_hover_text("Show the page after this one")
                .clicked()
            {
                page += 1;
            }
        });
        if page != ed.page {
            ed.show_page(page);
        }
        let size = Vec2::new(ui.available_width(), (screen_height * 0.6).max(240.0));
        ui.allocate_ui(size, |ui| {
            ui.set_min_size(size);
            // Every page is held and no keyboard edit reaches it: only selecting, panning and
            // zooming work, and the project loaded for the preview is never saved.
            canvas::show(ui, other, ed, false, 1.0, false);
        });
    }
    ui.label(
        RichText::new("Read-only: drag to pan, scroll to zoom. Open the project to change it.")
            .small()
            .color(theme::Theme::of(ui.ctx()).muted),
    );
    if ui.button("Close").clicked() {
        close = true;
    }
    close
}

/// `Ok` when project `o`, loaded for another project's Properties form, is still as its folder
/// holds it; otherwise why it is not saved.
fn unchanged_since_loaded(o: &state::Open) -> Result<(), String> {
    let now =
        state::Open::load(&o.dir).map_err(|e| format!("Not saved: {} cannot be read again: {e}", o.dir.display()))?;
    if now.project == o.project {
        Ok(())
    } else {
        Err(format!(
            "Not saved: {} was changed outside since its Properties were opened. Open Properties again to edit it as it is now.",
            o.dir.display()
        ))
    }
}

impl Dialog {
    /// A Project properties form set to edit `other` instead of the open project.
    fn with_other(mut self, project: Option<Box<state::Open>>) -> Self {
        if let Dialog::ProjectProps { other, .. } = &mut self {
            *other = project;
        }
        self
    }
}

/// Other systems have no application menu of their own: nothing to change.
#[cfg(not(target_os = "macos"))]
fn quit_through_exit() -> Option<eframe::EventLoopBuilderHook> {
    None
}

/// Environment variable that picks the graphics backend: `glow` (OpenGL, the default) or `wgpu`.
const RENDERER_VAR: &str = "WIRINGCRAFT_RENDERER";

/// Set once the window and its renderer are up; a failure after that is not a renderer problem.
static STARTED: AtomicBool = AtomicBool::new(false);

/// The backend to start with: `wgpu` when asked for, OpenGL otherwise.
fn renderer_for(wanted: Option<&str>) -> eframe::Renderer {
    match wanted {
        Some("wgpu") => eframe::Renderer::Wgpu,
        _ => eframe::Renderer::Glow,
    }
}

/// Whether a failure before the app starts should try again on wgpu: only for the default
/// choice, so a backend picked by hand, and the second try itself, never loop.
fn falls_back(wanted: Option<&str>) -> bool {
    wanted.is_none()
}

/// Run this program again on wgpu with the same arguments, then leave: with the new process's
/// exit code when `wait`, at once otherwise.
fn restart_with_wgpu(why: &str, wait: bool) {
    eprintln!("wiringcraft-app: OpenGL could not start ({why}); starting again with wgpu");
    let child = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env(RENDERER_VAR, "wgpu")
            .spawn()
    });
    match child {
        Ok(mut c) if wait => std::process::exit(c.wait().ok().and_then(|s| s.code()).unwrap_or(1)),
        Ok(_) => std::process::exit(0),
        Err(err) => eprintln!("wiringcraft-app: could not start again with wgpu: {err}"),
    }
}

#[cfg(test)]
mod renderer_tests {
    use super::*;

    #[test]
    fn ctrl_shortcuts_wait_while_a_dialog_is_open() {
        let ctx = egui::Context::default();
        let press = |dialog_open: bool| {
            let raw = egui::RawInput {
                modifiers: Modifiers::COMMAND,
                events: vec![egui::Event::Key {
                    key: Key::N,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
                ..Default::default()
            };
            let mut got = Vec::new();
            let _ = ctx.run(raw, |ctx| got = ctrl_shortcuts(ctx, dialog_open, false));
            got
        };
        assert!(press(true).is_empty(), "Ctrl+N does nothing under a dialog");
        assert!(matches!(press(false).as_slice(), [Action::NewProject]));
    }

    /// Ctrl+P prints and Ctrl+Shift+P exports the PDF (#2075).
    #[test]
    fn ctrl_p_prints_and_ctrl_shift_p_exports_the_pdf() {
        let ctx = egui::Context::default();
        let press = |modifiers: Modifiers| {
            let raw = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key: Key::P,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let mut got = Vec::new();
            let _ = ctx.run(raw, |ctx| got = ctrl_shortcuts(ctx, false, false));
            got
        };
        assert_eq!(press(Modifiers::COMMAND), [Action::Print]);
        assert_eq!(press(Modifiers::COMMAND | Modifiers::SHIFT), [Action::ExportPdf]);
    }

    /// A floating panel's own window runs the app's shortcuts from its own keyboard input, while
    /// a text field there keeps its Ctrl+A, Ctrl+Z and Ctrl+Y and its typed letters, and a
    /// dialog takes every key (#2156).
    #[test]
    fn a_floating_windows_keys_run_the_apps_shortcuts() {
        let ctx = egui::Context::default();
        let field = egui::Id::new("float-field");
        let frame = |key: Key, modifiers: Modifiers, focus: bool, dialog_open: bool| {
            let raw = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let mut got = Vec::new();
            let _ = ctx.run(raw, |ctx| {
                got = float_window_shortcuts(ctx, dialog_open);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut text = String::new();
                    let r = ui.add(egui::TextEdit::singleline(&mut text).id(field));
                    if focus {
                        r.request_focus();
                    } else {
                        r.surrender_focus();
                    }
                });
            });
            got
        };
        let ctrl = Modifiers::COMMAND;
        let none = Modifiers::NONE;
        assert_eq!(frame(Key::S, ctrl, false, false), [Action::Save]);
        assert_eq!(frame(Key::Z, ctrl, false, false), [Action::Undo]);
        assert_eq!(frame(Key::O, ctrl, false, false), [Action::Open]);
        assert_eq!(frame(Key::Delete, none, false, false), [Action::Delete]);
        assert_eq!(frame(Key::G, none, false, false), [Action::ToggleGrid]);
        // Escape stays the main window's: it drops a shape drawn on the sheet.
        assert!(frame(Key::Escape, none, false, false).is_empty());
        assert!(frame(Key::S, ctrl, false, true).is_empty(), "a dialog takes the keys");
        assert!(
            frame(Key::Delete, none, false, true).is_empty(),
            "a dialog takes the keys"
        );
        // The field takes the keyboard from the next frame on.
        let _ = frame(Key::F24, none, true, false);
        assert_eq!(frame(Key::S, ctrl, true, false), [Action::Save], "Ctrl+S still saves");
        assert!(frame(Key::A, ctrl, true, false).is_empty(), "the field selects all");
        assert!(
            frame(Key::Z, ctrl, true, false).is_empty(),
            "the field undoes its typing"
        );
        assert!(
            frame(Key::Delete, none, true, false).is_empty(),
            "the field deletes a letter"
        );
        assert!(
            frame(Key::G, none, true, false).is_empty(),
            "a typed letter is not a tool"
        );
        // A Delete pressed while the field's value is being entered (a save waits for it) is
        // still the field's: the keys are read before the field gives up the keyboard.
        let _ = frame(Key::F24, none, true, false);
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: none,
            }],
            ..Default::default()
        };
        let mut got = vec![Action::Save];
        let _ = ctx.run(raw, |ctx| got = float_window_keys(ctx, false, true));
        assert!(got.is_empty(), "{got:?}");
        assert!(!text_field_focused(&ctx), "the value was entered");
    }

    #[test]
    fn arrow_keys_step_the_selection_by_the_snap() {
        use wc_core::geom::Point;
        let ctx = egui::Context::default();
        // `frame` is the frame's modifiers, `keys` each press with its own.
        let press = |frame: Modifiers, keys: &[(Key, Modifiers)]| {
            let raw = egui::RawInput {
                modifiers: frame,
                events: keys
                    .iter()
                    .map(|&(key, modifiers)| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    })
                    .collect(),
                ..Default::default()
            };
            let mut got = Vec::new();
            let _ = ctx.run(raw, |ctx| got = ctx.input(|i| arrow_steps(i, 2.5)));
            got
        };
        let none = Modifiers::NONE;
        assert_eq!(press(none, &[(Key::ArrowLeft, none)]), [Point::new(-2.5, 0.0)]);
        assert_eq!(press(none, &[(Key::ArrowDown, none)]), [Point::new(0.0, 2.5)]);
        assert_eq!(
            press(none, &[(Key::ArrowRight, none), (Key::ArrowUp, none)]),
            [Point::new(2.5, 0.0), Point::new(0.0, -2.5)]
        );
        // Two presses of one key in a frame are two steps.
        assert_eq!(
            press(none, &[(Key::ArrowRight, none), (Key::ArrowRight, none)]),
            [Point::new(2.5, 0.0), Point::new(2.5, 0.0)]
        );
        assert!(press(none, &[(Key::A, none)]).is_empty());
        assert!(
            press(Modifiers::COMMAND, &[(Key::ArrowLeft, Modifiers::COMMAND)]).is_empty(),
            "Ctrl+arrow is not a nudge"
        );
        // Each press's own modifiers count, not the frame's: a Ctrl+arrow in a frame that ends
        // with no modifier held is not a nudge, a plain arrow after Ctrl was let go is.
        assert!(press(none, &[(Key::ArrowLeft, Modifiers::COMMAND)]).is_empty());
        assert_eq!(
            press(
                Modifiers::COMMAND,
                &[(Key::ArrowLeft, none), (Key::ArrowUp, Modifiers::COMMAND)]
            ),
            [Point::new(-2.5, 0.0)]
        );
    }

    #[test]
    fn ctrl_shift_z_redoes_and_ctrl_z_undoes() {
        let ctx = egui::Context::default();
        let press = |modifiers: Modifiers, key: Key| press_ctrl(&ctx, modifiers, key, false);
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(press(shift, Key::Z), [Action::Redo]);
        assert_eq!(press(Modifiers::COMMAND, Key::Z), [Action::Undo]);
        assert_eq!(press(Modifiers::COMMAND, Key::Y), [Action::Redo]);
        assert_eq!(press(shift, Key::N), [Action::AddPage]);
    }

    /// The File shortcuts as in other CAD tools: Ctrl+N a new project, Ctrl+Shift+N a new page,
    /// Ctrl+W closes the project and Ctrl+Q exits; Ctrl+O, Ctrl+S and Ctrl+Shift+S as before
    /// (#2029).
    #[test]
    fn the_file_shortcuts_are_the_usual_ones() {
        let ctx = egui::Context::default();
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        for (m, k, a) in [
            (Modifiers::COMMAND, Key::N, Action::NewProject),
            (shift, Key::N, Action::AddPage),
            (Modifiers::COMMAND, Key::O, Action::Open),
            (Modifiers::COMMAND, Key::S, Action::Save),
            (shift, Key::S, Action::SaveAs),
            (Modifiers::COMMAND, Key::W, Action::CloseProject),
            (Modifiers::COMMAND, Key::Q, Action::Exit),
        ] {
            assert_eq!(press_ctrl(&ctx, m, k, false), [a], "{m:?} {k:?}");
            assert_eq!(press_ctrl(&ctx, m, k, true), [a], "{m:?} {k:?} in a text field");
        }
    }

    /// In a text field Ctrl+A, Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y are the field's (select its
    /// text, undo or redo the typing); the other Ctrl shortcuts still work.
    #[test]
    fn a_text_field_keeps_its_select_all_undo_and_redo_keys() {
        let ctx = egui::Context::default();
        let typing = |modifiers: Modifiers, key: Key| press_ctrl(&ctx, modifiers, key, true);
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        for (m, k) in [
            (Modifiers::COMMAND, Key::A),
            (Modifiers::COMMAND, Key::Z),
            (shift, Key::Z),
            (Modifiers::COMMAND, Key::Y),
        ] {
            assert!(typing(m, k).is_empty(), "{m:?} {k:?} is left to the text field");
        }
        assert_eq!(typing(Modifiers::COMMAND, Key::S), [Action::Save]);
        assert_eq!(typing(shift, Key::S), [Action::SaveAs]);
        assert_eq!(typing(Modifiers::COMMAND, Key::F), [Action::Find]);
        // Out of a text field they are the app's again.
        assert_eq!(press_ctrl(&ctx, Modifiers::COMMAND, Key::A, false), [Action::SelectAll]);
    }

    /// A focused button is not a text field: Ctrl+A and undo stay the app's. A focused text
    /// field is one.
    #[test]
    fn only_a_focused_text_field_counts_as_typing() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let frame = |ctx: &egui::Context, text: &mut String| {
            let mut button = egui::Id::NULL;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    button = ui.add(egui::Button::new("Close")).id;
                    ui.add(egui::TextEdit::singleline(text).id(egui::Id::new("field")));
                });
            });
            button
        };
        let field = egui::Id::new("field");
        let button = frame(&ctx, &mut text);
        ctx.memory_mut(|m| m.request_focus(button));
        frame(&ctx, &mut text);
        assert!(ctx.wants_keyboard_input(), "the button has the focus");
        assert!(!text_field_focused(&ctx), "a button is not a text field");
        let ctrl_a = press_ctrl(&ctx, Modifiers::COMMAND, Key::A, text_field_focused(&ctx));
        assert_eq!(ctrl_a, [Action::SelectAll]);
        ctx.memory_mut(|m| m.request_focus(field));
        frame(&ctx, &mut text);
        assert!(text_field_focused(&ctx), "the text field has the keyboard");
    }

    /// The Ctrl shortcuts of one key press, with or without a text field having the keyboard.
    fn press_ctrl(ctx: &egui::Context, modifiers: Modifiers, key: Key, typing: bool) -> Vec<Action> {
        let raw = egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut got = Vec::new();
        let _ = ctx.run(raw, |ctx| got = ctrl_shortcuts(ctx, false, typing));
        got
    }

    /// An empty log greys out "Include this log" and shows it unticked; a log leaves the choice.
    #[test]
    fn the_include_log_box_is_off_for_an_empty_log() {
        assert_eq!(include_log_box("", true), (false, false));
        assert_eq!(include_log_box("", false), (false, false));
        assert_eq!(include_log_box("started", true), (true, true));
        assert_eq!(include_log_box("started", false), (true, false));
    }

    #[test]
    fn opengl_is_the_default_and_wgpu_can_be_picked() {
        assert_eq!(renderer_for(None), eframe::Renderer::Glow);
        assert_eq!(renderer_for(Some("glow")), eframe::Renderer::Glow);
        assert_eq!(renderer_for(Some("wgpu")), eframe::Renderer::Wgpu);
        assert_eq!(renderer_for(Some("other")), eframe::Renderer::Glow);
    }

    #[test]
    fn only_the_default_choice_falls_back_so_the_second_try_never_loops() {
        assert!(falls_back(None));
        assert!(!falls_back(Some("wgpu")), "the second try runs with wgpu set");
        assert!(!falls_back(Some("glow")), "OpenGL picked by hand is not overruled");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod library_tests {
    use super::*;

    /// A recent folder that is there is fine; a missing one and a file each say why.
    #[test]
    fn a_recent_project_says_why_it_cannot_be_opened() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(recent_problem(tmp.path()), None);
        assert_eq!(
            recent_problem(&tmp.path().join("gone")).as_deref(),
            Some("folder not found")
        );
        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert_eq!(recent_problem(&file).as_deref(), Some("not a folder"));
    }

    #[test]
    fn wires_on_pins_a_new_symbol_version_drops_are_listed() {
        use wc_core::{Endpoint, Page, PlacedSymbol, Project, Wire};
        let mut p = Project::new("x");
        let mut page = Page::new("p1", "3", "Motor");
        page.symbols.push(PlacedSymbol {
            id: "s1".into(),
            symbol: "my.coil".into(),
            at: wc_core::geom::Point::new(0.0, 0.0),
            rotation: Default::default(),
            mirror: false,
            tag: Some(wc_core::DeviceTag::parse("-K1").unwrap()),
        });
        let pin = |p: &str| Endpoint::Pin {
            item: "s1".into(),
            pin: p.into(),
        };
        page.wires.push(Wire {
            id: "w1".into(),
            from: pin("A1"),
            to: pin("A2"),
            via: Vec::new(),
            number: None,
            potential: None,
            cable: None,
            route: Default::default(),
            spec: Default::default(),
        });
        p.pages.push(page);
        let mut ed = symbol_editor::SymbolEditor::new(Vec::new());
        ed.set_tool(symbol_editor::Tool::Pin);
        ed.pin_name = "A1".into();
        ed.click(wc_core::geom::Point::new(0.0, -5.0));
        assert_eq!(state::dangling_pins(&p, "my.coil", &ed.symbol), ["page 3 -K1:A2"]);
        assert!(state::dangling_pins(&p, "other", &ed.symbol).is_empty());
    }

    /// Makes `<root>/<rel>/symbols` and returns `<root>/<rel>` canonicalized.
    fn lib(root: &Path, rel: &str) -> PathBuf {
        std::fs::create_dir_all(root.join(rel).join("symbols")).unwrap();
        root.join(rel).canonicalize().unwrap()
    }

    #[test]
    fn the_library_is_found_in_each_install_layout() {
        let t = tempfile::tempdir().unwrap();
        let none = t.path().join("no-source");
        // Linux package: /usr/bin/wiringcraft-app with /usr/share/wiringcraft/library.
        let linux = t.path().join("usr");
        let want = lib(&linux, "share/wiringcraft/library");
        std::fs::create_dir_all(linux.join("bin")).unwrap();
        assert_eq!(find_library(Some(&linux.join("bin")), &none), Some(want));
        // macOS bundle: Contents/MacOS with Contents/Resources/library.
        let mac = t.path().join("WiringCraft.app/Contents");
        let want = lib(&mac, "Resources/library");
        std::fs::create_dir_all(mac.join("MacOS")).unwrap();
        assert_eq!(find_library(Some(&mac.join("MacOS")), &none), Some(want));
        // Nothing installed and no source checkout: no library.
        let empty = t.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(find_library(Some(&empty), &none), None);
    }

    #[test]
    fn a_library_next_to_the_program_wins() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("app");
        let beside = lib(&app, "library");
        let source = lib(t.path(), "source/library");
        assert_eq!(find_library(Some(&app), &source), Some(beside));
        assert_eq!(find_library(None, &source), Some(source));
    }
}

#[cfg(test)]
mod icon_tests {
    use eframe::egui;

    #[test]
    fn the_window_icon_is_built_in() {
        let icon = super::window_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn the_main_window_carries_the_icon() {
        let icon = super::main_viewport(&Default::default()).icon;
        assert_eq!(icon.map(|i| (i.width, i.height)), Some((256, 256)));
    }

    #[test]
    fn the_main_window_opens_at_the_kept_size_and_state() {
        let window = super::prefs::Window {
            size: Some([1200.0, 700.0]),
            maximized: true,
        };
        let v = super::main_viewport(&window);
        assert_eq!(v.inner_size, Some(egui::vec2(1200.0, 700.0)));
        assert_eq!(v.maximized, Some(true));
    }

    #[test]
    fn the_window_size_is_kept_without_the_gui_zoom() {
        let mut window = super::prefs::Window::default();
        let mut v = egui::ViewportInfo {
            inner_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            maximized: Some(false),
            ..Default::default()
        };
        // At GUI zoom 1.2 a 1440 x 960 window measures 1200 x 800 points.
        super::remember_window(&mut window, &v, 1.2);
        let kept = window.size;
        assert!(
            matches!(kept, Some([w, h]) if (w - 1440.0).abs() < 0.01 && (h - 960.0).abs() < 0.01),
            "{kept:?}"
        );
        // A minimized window changes nothing, not even the maximized state.
        v.minimized = Some(true);
        v.maximized = Some(true);
        v.inner_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(0.0, 0.0)));
        super::remember_window(&mut window, &v, 1.0);
        assert!(!window.maximized);
        assert_eq!(window.size, kept);
    }
}

#[cfg(test)]
mod theme_mode_tests {
    use super::theme;
    use eframe::egui;

    /// One frame with the OS reporting `system` as its mode.
    fn frame_with_system(ctx: &egui::Context, system: egui::Theme) {
        let raw = egui::RawInput {
            system_theme: Some(system),
            ..Default::default()
        };
        let _ = ctx.run(raw, |_| {});
    }

    #[test]
    fn the_chosen_mode_stays_when_the_system_mode_changes() {
        for (mode, dark, other) in [
            (theme::Mode::Light, false, egui::Theme::Dark),
            (theme::Mode::Dark, true, egui::Theme::Light),
        ] {
            let ctx = egui::Context::default();
            frame_with_system(&ctx, if dark { egui::Theme::Dark } else { egui::Theme::Light });
            theme::apply(&ctx, mode);
            frame_with_system(&ctx, other);
            let v = ctx.style().visuals.clone();
            assert_eq!(v.dark_mode, dark, "{mode:?}");
            assert_eq!(v.panel_fill, theme::Theme::new(dark).panel, "{mode:?}");
            assert_eq!(theme::Theme::of(&ctx).panel, theme::Theme::new(dark).panel);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod picker_tests {
    use super::*;

    #[test]
    fn a_queued_parts_picker_is_for_its_project_and_dropped_after_a_switch() {
        let (mut pending, mut pending_for) = (None, None);
        let a = PathBuf::from("a");
        let parts = Pending::Import(imports::Kind::PartsCsv, None);
        assert!(queue_pending(&mut pending, &mut pending_for, parts, Some(a.clone())));
        // The first picker stays while it waits.
        assert!(!queue_pending(
            &mut pending,
            &mut pending_for,
            Pending::Open,
            Some(a.clone())
        ));
        let Some(p) = pending.take() else {
            unreachable!("the parts picker was not queued");
        };
        assert!(matches!(p, Pending::Import(imports::Kind::PartsCsv, None)));
        assert!(pending_applies(&p, pending_for.as_deref(), Some(a.as_path())));
        assert!(!pending_applies(&p, pending_for.as_deref(), Some(Path::new("b"))));
        assert!(!pending_applies(&p, pending_for.as_deref(), None));
        assert!(pending_applies(&Pending::Open, None, Some(Path::new("b"))));
    }

    #[test]
    fn a_picker_that_never_showed_says_so_instead_of_doing_nothing() {
        use std::time::Duration;
        let d = PathBuf::from("/x");
        assert_eq!(picker_outcome(Some(d.clone()), Duration::ZERO, &[]), Picked::Path(d));
        assert_eq!(picker_outcome(None, Duration::from_secs(2), &[]), Picked::Cancelled);
        // An answer at once with nothing logged is said, but it may be a quick Cancel: it is
        // not a failure an export writes to its usual place on.
        assert!(matches!(
            picker_outcome(None, Duration::from_millis(5), &[]),
            Picked::Unsure(e) if e.contains("desktop portal")
        ));
        // Typed text the dialogs refuse opens the picker in the projects folder.
        if cfg!(windows) {
            assert_eq!(picker_start("C:foo"), picker_start(""));
        }
    }

    #[test]
    fn a_picker_that_fails_slowly_is_reported_and_a_cancel_after_a_portal_failure_is_not() {
        use std::time::Duration;
        // What rfd logs when the portal times out and zenity is not there.
        applog::listen_to_picker();
        applog::take_picker_errors();
        log::error!(target: "rfd::backend::xdg_desktop_portal", "Failed to pick folder: Portal request timed out");
        log::error!(
            target: "rfd::backend::xdg_desktop_portal",
            "Failed to pick folder with zenity: No such file or directory (os error 2)"
        );
        log::error!(target: "eframe", "not from the picker");
        let errors = applog::take_picker_errors();
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(applog::take_picker_errors().is_empty(), "taken once");
        assert!(matches!(
            picker_outcome(None, Duration::from_secs(25), &errors),
            Picked::Failed(e) if e.contains("desktop portal")
        ));
        // The portal failed but zenity showed and the user cancelled it.
        let portal_only = &errors[..1];
        assert_eq!(
            picker_outcome(None, Duration::from_secs(3), portal_only),
            Picked::Cancelled
        );
        let d = PathBuf::from("/x");
        assert_eq!(
            picker_outcome(Some(d.clone()), Duration::from_secs(3), &errors),
            Picked::Path(d)
        );
    }

    #[test]
    fn browse_starts_in_the_folder_picked_even_when_its_name_ends_in_a_space() {
        let tmp = tempfile::tempdir().unwrap();
        let spaced = tmp.path().join("Shared copy ");
        // Windows drops a trailing space from a folder name: nothing to test there.
        if std::fs::create_dir(&spaced).is_err()
            || !std::fs::read_dir(tmp.path())
                .unwrap()
                .any(|e| e.is_ok_and(|e| e.file_name() == "Shared copy "))
        {
            return;
        }
        let trimmed = tmp.path().join("Shared copy");
        std::fs::create_dir(&trimmed).unwrap();
        let mut field = prefs::FolderField::default();
        field.pick(spaced.clone()).unwrap();
        assert_eq!(field_picker_start(&field), Some(spaced));
        // Typed text is read as the dialogs read it (trimmed).
        let typed = prefs::FolderField::typed(format!("{} ", trimmed.display()));
        assert_eq!(field_picker_start(&typed), Some(trimmed));
    }

    #[test]
    fn the_picker_opens_where_the_dialog_would_put_the_project() {
        let nearest = |p: PathBuf| {
            p.ancestors()
                .find(|d| !d.as_os_str().is_empty() && d.is_dir())
                .map(Path::to_path_buf)
        };
        // A bare name is looked up under the projects folder, never the folder the app started
        // in, whether or not that name exists there.
        let name = "some-project-name";
        assert_eq!(picker_start(name), nearest(prefs::projects_dir().join(name)));
        assert_eq!(picker_start("  "), nearest(prefs::projects_dir()));
        // A full path opens at its nearest existing folder (inside a fresh, empty folder).
        let tmp = tempfile::tempdir().unwrap();
        let deep = tmp.path().join("not-there").join("deeper");
        assert_eq!(
            picker_start(&deep.display().to_string()),
            Some(tmp.path().to_path_buf())
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod marking_tests {
    use super::*;

    #[test]
    fn an_export_goes_only_where_the_save_dialog_says_and_nowhere_on_cancel() {
        let (tmp, o) = state::tests::project();
        let usual = export_file(&o, "aml");
        let cancel = |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Cancelled;
        assert!(export_whole(&o, Export::Aml, &cancel).is_none());
        assert!(!usual.exists() && !usual.parent().unwrap().exists());

        let picked = tmp.path().join("elsewhere").join("plant.aml");
        let to = picked.clone();
        let pick = move |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Path(to.clone());
        let msg = export_whole(&o, Export::Aml, &pick).unwrap();
        assert!(msg.contains("Exported"), "{msg}");
        assert!(picked.is_file());
        assert!(!usual.exists());

        // A dialog that closed at once without a file may have been cancelled: it says so and
        // writes nothing.
        let unsure = |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Unsure("At once.".into());
        let msg = export_whole(&o, Export::Aml, &unsure).unwrap();
        assert!(msg.contains("Nothing was written"), "{msg}");
        assert!(!usual.exists());

        // Without a dialog it goes to the usual place, and the note names it without claiming
        // it was saved before the export says so.
        let failed = |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Failed("No dialog.".into());
        let msg = export_whole(&o, Export::Aml, &failed).unwrap();
        assert!(msg.contains("So it goes to the usual place"), "{msg}");
        assert!(usual.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn an_export_does_not_write_through_a_link_in_the_export_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("elsewhere.txt");
        std::fs::write(&target, "keep").unwrap();
        let link = tmp.path().join("export").join("cut-list.csv");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let err = write_creating(&link, "new").unwrap_err();
        assert!(err.to_string().contains("cut-list.csv is a symbolic link"), "{err}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        // A plain file is still replaced.
        let plain = tmp.path().join("export").join("plain.csv");
        std::fs::write(&plain, "old").unwrap();
        write_creating(&plain, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&plain).unwrap(), "new");
    }

    #[test]
    fn attaching_a_footprint_or_model_without_a_file_picker_offers_a_typed_path() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        // The picker is asked for the kind of file each button attaches, in the project folder.
        let seen = std::cell::RefCell::new(Vec::new());
        let failed = |title: &str, at: &Path, filter: (&str, &[&str])| {
            seen.borrow_mut()
                .push((title.to_owned(), at.to_path_buf(), filter.1.to_vec().join(",")));
            Picked::Failed("The file picker could not open.".into())
        };
        for kind in [panels::Attach::Footprint, panels::Attach::Model] {
            // Without a picker the form to type the path opens, with the reason and for the part.
            let Some(Err(Dialog::AttachPath {
                kind: k,
                part,
                file,
                error,
            })) = attach_target(kind, "io.8", dir, &failed)
            else {
                unreachable!("no typed path form");
            };
            assert_eq!((k, part.as_str(), file.text.as_str()), (kind, "io.8", ""));
            let error = error.unwrap_or_default();
            assert!(
                error.contains("could not open") && error.contains("Type the file's path"),
                "{error}"
            );
        }
        assert_eq!(
            *seen.borrow(),
            [
                ("Footprint drawing".to_owned(), dir.to_path_buf(), "dxf".to_owned()),
                ("3D model".to_owned(), dir.to_path_buf(), "step,stp,STEP,STP".to_owned()),
            ]
        );
        // A picker that perhaps never showed offers the form too.
        let unsure = |_: &str, _: &Path, _: (&str, &[&str])| Picked::Unsure("At once.".into());
        assert!(matches!(
            attach_target(panels::Attach::Model, "io.8", dir, &unsure),
            Some(Err(Dialog::AttachPath { .. }))
        ));
        // A picked file is attached; Cancel does nothing.
        let dxf = dir.join("io-8.dxf");
        let picked = |_: &str, _: &Path, _: (&str, &[&str])| Picked::Path(dxf.clone());
        assert!(matches!(
            attach_target(panels::Attach::Footprint, "io.8", dir, &picked),
            Some(Ok(f)) if f == dxf
        ));
        let cancel = |_: &str, _: &Path, _: (&str, &[&str])| Picked::Cancelled;
        assert!(attach_target(panels::Attach::Footprint, "io.8", dir, &cancel).is_none());

        // The typed path must name a file.
        let typed = prefs::FolderField::typed(dxf.display().to_string());
        // A missing file says why it cannot be read; a folder is not a file.
        let missing = typed_file(&typed).unwrap_err();
        assert!(missing.starts_with(&format!("{}: ", dxf.display())), "{missing}");
        let folder = prefs::FolderField::typed(dir.display().to_string());
        assert!(typed_file(&folder).unwrap_err().contains("is not a file"));
        std::fs::write(&dxf, "0\nEOF\n").unwrap();
        assert_eq!(typed_file(&typed), Ok(dxf.clone()));
        assert!(typed_file(&prefs::FolderField::default()).is_err());
    }

    #[test]
    fn the_marking_options_come_back_after_a_cancelled_save_dialog() {
        let (_tmp, o) = state::tests::project();
        let options = wc_report::MarkingOptions {
            kinds: vec![wc_report::MarkerKind::Terminals],
            lines: vec![wc_report::LineField::Marker, wc_report::LineField::Description],
            language: wc_report::Language::De,
            strip: Some("-X1".into()),
            level_separator: "/".into(),
        };
        // Through the export itself, with its save dialog cancelled.
        let cancel = |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Cancelled;
        let Dialog::WagoMarking {
            kinds,
            lines,
            language,
            strip,
            level_separator,
            ..
        } = export_markers(&o, &options, &cancel)
        else {
            unreachable!("not the marking dialog");
        };
        assert_eq!(kinds, [true, false, false, false]);
        assert_eq!(
            lines,
            [
                Some(wc_report::LineField::Marker),
                Some(wc_report::LineField::Description),
                None
            ]
        );
        assert_eq!(language, wc_report::Language::De);
        assert_eq!(level_separator, "/");
        assert_eq!(strip.as_deref(), Some("-X1"));
        assert!(!o.dir.join("export").exists(), "nothing written");
    }

    /// Export PDF and Export drawings print the plate's heat line on the layout's sheet.
    #[test]
    fn exports_say_a_layout_s_heat_on_its_sheet() {
        let (_tmp, mut o) = state::tests::project();
        let mut psu = wc_core::Part {
            id: "acme.psu".into(),
            ..Default::default()
        };
        psu.properties.insert("Power loss".into(), "18.5 W".into());
        o.parts.insert(psu.id.clone(), psu);
        let Ok(tag) = wc_core::DeviceTag::parse("-T1") else {
            unreachable!("a valid tag")
        };
        o.project.devices.entry(tag.clone()).or_default().part = Some("acme.psu".into());
        let mut panel = wc_core::panel::Panel::new("main", "Main", 600.0, 400.0);
        let placed = panel.place_device(
            tag,
            wc_core::geom::Point::new(100.0, 100.0),
            (40.0, 80.0),
            wc_core::geom::Rotation::R0,
        );
        assert_eq!(placed, Ok(()));
        panel.enclosure = wc_core::panel::Enclosure::new(100.0, 100.0, 100.0).ok();
        o.project.panels.push(panel);
        let note = "18.5 W power loss  ·  +67.3 K inside its 100 x 100 x 100 mm enclosure, over 20 K: fan 2.1 m³/h";

        let pdf = o.dir.join("out.pdf");
        let msg = export_pdf_to(&o, &[], &pdf);
        assert!(msg.starts_with("Exported "), "{msg}");
        let hex: String = note
            .chars()
            .map(|c| match c {
                '·' => "B7".to_owned(),
                '³' => "B3".to_owned(),
                c => format!("{:02X}", c as u32),
            })
            .collect();
        let bytes = std::fs::read(&pdf).unwrap_or_default();
        assert!(
            String::from_utf8_lossy(&bytes).contains(&format!("<{hex}> Tj")),
            "the PDF sheet lacks the heat line"
        );

        let own = o.dir.join("export").join("drawings");
        let msg = export_drawings_to(&o, &own);
        assert!(msg.starts_with("Exported "), "{msg}");
        let svg = std::fs::read_to_string(own.join("panel-Main.svg")).unwrap_or_default();
        assert!(svg.contains(note), "the SVG drawing lacks the heat line");
    }

    #[test]
    fn pages_whose_numbers_differ_only_in_case_get_their_own_drawing_files() {
        let (_tmp, mut o) = state::tests::project();
        o.project.pages[0].number = "A1".into();
        o.project.pages[1].number = "a1".into();
        let own = o.dir.join("export").join("drawings");
        assert!(export_drawings_to(&o, &own).starts_with("Exported 2 pages"));
        let mut names: Vec<String> = std::fs::read_dir(&own)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_lowercase())
            .collect();
        names.sort();
        assert_eq!(names, ["a1.dxf", "a1.svg", "a1_.dxf", "a1_.svg"]);
    }

    #[test]
    fn a_page_number_with_a_dot_keeps_its_dot_in_the_drawing_file_names() {
        let (_tmp, mut o) = state::tests::project();
        o.project.pages.truncate(1);
        o.project.pages[0].number = "1.2".into();
        let own = o.dir.join("export").join("drawings");
        let msg = export_drawings_to(&o, &own);
        assert!(msg.starts_with("Exported 1 pages"), "{msg}");
        assert!(own.join("1.2.svg").is_file());
        assert!(own.join("1.2.dxf").is_file());
    }

    #[test]
    fn drawings_include_a_file_per_panel_layout() {
        let (_tmp, mut o) = state::tests::project();
        o.project.pages.truncate(1);
        o.project.pages[0].number = "1".into();
        o.project.panels.push(wc_core::panel::Panel::with_rails(
            "plate1",
            "Main cabinet",
            600.0,
            800.0,
        ));
        let own = o.dir.join("export").join("drawings");
        let msg = export_drawings_to(&o, &own);
        assert!(msg.starts_with("Exported 1 pages and 1 panel layout(s)"), "{msg}");
        let mut names: Vec<String> = std::fs::read_dir(&own)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["1.dxf", "1.svg", "panel-Main_cabinet.dxf", "panel-Main_cabinet.svg"]
        );
    }

    #[test]
    fn drawings_warn_about_a_text_the_dxf_writes_with_a_question_mark() {
        let (_tmp, mut o) = state::tests::project();
        o.project.pages.truncate(1);
        o.project.pages[0].number = "1".into();
        o.project.pages[0].graphics.push(wc_core::Shape::Text {
            at: wc_core::geom::Point::new(50.0, 50.0),
            text: "Pump \u{1F600}".into(),
            height: 3.0,
            align: Default::default(),
            angle: 0.0,
        });
        let own = o.dir.join("export").join("drawings");
        let msg = export_drawings_to(&o, &own);
        assert!(
            msg.contains("Warnings:\npage 1: the text \"Pump \u{1F600}\" is written as \"Pump ?\" in the DXF"),
            "{msg}"
        );
    }

    #[test]
    fn drawings_replace_their_own_folder_also_when_it_is_picked_by_another_route() {
        let (_tmp, o) = state::tests::project();
        let own = o.dir.join("export").join("drawings");
        assert!(export_drawings_to(&o, &own).starts_with("Exported"));
        std::fs::create_dir_all(o.dir.join("export").join("other")).unwrap();
        let around = o.dir.join("export").join("other").join("..").join("drawings");
        let msg = export_drawings_to(&o, &around);
        assert!(msg.starts_with("Exported"), "{msg}");
        assert!(same_dir(&around, &own));
        assert!(!same_dir(&o.dir.join("export").join("other"), &own));
        // Not there yet: compared as written.
        assert!(same_dir(&o.dir.join("missing"), &o.dir.join("missing")));
    }

    #[test]
    fn drawings_replace_their_own_folder_but_not_other_files_in_a_picked_one() {
        let (tmp, o) = state::tests::project();
        let own = o.dir.join("export").join("drawings");
        assert!(export_drawings_to(&o, &own).starts_with("Exported"));
        assert!(
            export_drawings_to(&o, &own).starts_with("Exported"),
            "a new export replaces the last"
        );

        let other = tmp.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let name = std::fs::read_dir(&own).unwrap().next().unwrap().unwrap().file_name();
        std::fs::write(other.join(&name), "someone else's").unwrap();
        let msg = export_drawings_to(&o, &other);
        assert!(
            msg.starts_with("Nothing exported") && msg.contains("not replaced"),
            "{msg}"
        );
        assert_eq!(std::fs::read_to_string(other.join(&name)).unwrap(), "someone else's");
        assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1, "nothing else written");

        let empty = tmp.path().join("empty");
        assert!(export_drawings_to(&o, &empty).starts_with("Exported"));
    }

    #[test]
    fn terminal_strips_are_exported_for_the_wago_configurator() {
        let (_tmp, mut o) = state::tests::project();
        let msg = export_wago_configurator(&o);
        assert!(msg.starts_with("Nothing exported"), "{msg}");
        let path = o.dir.join("export").join("wago-configurator.csv");
        assert!(!path.exists());

        for (x, tag) in [(20.0, "-X1.2"), (40.0, "-X1.1"), (60.0, "-X2.1")] {
            let id = o.place(1, "wc.terminal", wc_core::geom::Point::new(x, 20.0)).unwrap();
            let s = o.project.pages[1].symbols.iter_mut().find(|s| s.id == id).unwrap();
            s.tag = Some(wc_core::DeviceTag::parse(tag).unwrap());
        }
        let msg = export_wago_configurator(&o);
        assert!(msg.contains("Exported 2 terminal strips (3 rows)"), "{msg}");
        let csv = std::fs::read_to_string(&path).unwrap();
        let rows: Vec<&str> = csv.lines().map(|l| l.split(';').next().unwrap()).collect();
        assert_eq!(rows, ["\u{feff}Index", "-X1/T:1", "-X1/T:2", "-X2/T:1"]);
        assert!(csv.contains("-X1/T:1;Terminal;-X1;1;1;"), "{csv}");
    }

    #[test]
    fn articles_chosen_in_the_wago_configurator_come_back_as_one_undo_step() {
        let (_tmp, mut o) = state::tests::project();
        for (x, tag) in [(20.0, "-X1.1"), (40.0, "-X1.2")] {
            let id = o.place(1, "wc.terminal", wc_core::geom::Point::new(x, 20.0)).unwrap();
            let s = o.project.pages[1].symbols.iter_mut().find(|s| s.id == id).unwrap();
            s.tag = Some(wc_core::DeviceTag::parse(tag).unwrap());
        }
        let x1 = wc_core::DeviceTag::parse("-X1").unwrap();
        o.project
            .meta
            .add_jumper(&x1, &["1".to_owned(), "2".to_owned()])
            .unwrap();
        export_wago_configurator(&o);
        let csv = std::fs::read_to_string(o.dir.join("export").join("wago-configurator.csv"))
            .unwrap()
            .replace("-X1/T:1;Terminal;-X1;1;1;;;", "-X1/T:1;Terminal;-X1;1;1;;EX-TB-2.5;")
            .replace("-X1/T:2;Terminal;-X1;2;2;;;", "-X1/T:2;Terminal;-X1;2;2;;NO-SUCH;")
            .replace("-X1/J1;Jumper;-X1;;;;;", "-X1/J1;Jumper;-X1;;;;EX-TB-2.5;");
        let before = o.undo_mark();
        let pid = "example.ex-tb-2-5";
        assert!(!o.project.lock.parts.contains_key(pid), "not pinned yet");
        let lock = o.project.lock.clone();
        let msg = o.import_wago_configured(csv.as_bytes()).unwrap();
        assert!(o.project.lock.parts.contains_key(pid), "taken and pinned");
        assert!(
            msg.starts_with(
                "WAGO configurator: 2 device(s) or jumper(s) changed, 0 row(s) already up to date, 1 not matched."
            ),
            "{msg}"
        );
        assert_eq!(o.project.meta.jumpers[0].part.as_deref(), Some("example.ex-tb-2-5"));
        assert!(msg.contains("NO-SUCH"), "{msg}");
        let x11 = wc_core::DeviceTag::parse("-X1.1").unwrap();
        assert_eq!(
            o.project.devices.get(&x11).and_then(|d| d.part.as_deref()),
            Some("example.ex-tb-2-5")
        );
        assert!(o.parts.contains_key("example.ex-tb-2-5"), "loaded");
        assert_eq!(o.undo_mark(), before + 1);
        assert!(o.undo());
        assert!(o.project.devices.get(&x11).and_then(|d| d.part.as_deref()).is_none());
        assert!(
            o.project.meta.jumpers[0].part.is_none(),
            "the jumper in the same undo step"
        );
        assert_eq!(o.project.lock, lock, "and the pin");
        o.save().unwrap();
        assert!(!wc_core::store::load(&o.dir).unwrap().lock.parts.contains_key(pid));
        assert!(o.redo());
        assert!(o.project.lock.parts.contains_key(pid), "Redo brings the pin back");
        assert_eq!(o.project.devices.get(&x11).and_then(|d| d.part.as_deref()), Some(pid));
        // Undone again, then given by hand: the copy left behind is pinned again.
        assert!(o.undo());
        o.set_device_part(&x11, Some(pid)).unwrap();
        assert!(o.project.lock.parts.contains_key(pid));
        assert!(o.undo());
        assert_eq!(o.project.lock, lock, "setting a part is one undo step with its pin");
        assert!(o.import_wago_configured(b"Article\n1\n").is_err());
    }

    #[test]
    fn a_wago_jumper_row_is_matched_to_the_jumper_after_a_terminal_change_still_in_progress() {
        let (_tmp, mut o) = state::tests::project();
        let mut ids = Vec::new();
        for (x, tag) in [(20.0, "-X1.1"), (40.0, "-X1.2")] {
            let id = o.place(1, "wc.terminal", wc_core::geom::Point::new(x, 20.0)).unwrap();
            let s = o.project.pages[1].symbols.iter_mut().find(|s| s.id == id).unwrap();
            s.tag = Some(wc_core::DeviceTag::parse(tag).unwrap());
            ids.push(id);
        }
        let x1 = wc_core::DeviceTag::parse("-X1").unwrap();
        o.project
            .meta
            .add_jumper(&x1, &["1".to_owned(), "2".to_owned()])
            .unwrap();
        export_wago_configurator(&o);
        let csv = std::fs::read_to_string(o.dir.join("export").join("wago-configurator.csv"))
            .unwrap()
            .replace("-X1/J1;Jumper;-X1;;;;;", "-X1/J1;Jumper;-X1;;;;EX-TB-2.5;");
        assert!(csv.contains("EX-TB-2.5"), "{csv}");

        // Terminal 2 becomes 5 after the list was exported, and the jumper has not followed yet.
        o.checkpoint();
        let s = o.project.pages[1].symbols.iter_mut().find(|s| s.id == ids[1]).unwrap();
        s.tag = Some(wc_core::DeviceTag::parse("-X1.5").unwrap());
        assert_eq!(o.project.meta.jumpers[0].terminals, ["1", "2"], "not followed yet");

        let mark = o.undo_mark();
        let msg = o.import_wago_configured(csv.as_bytes()).unwrap();
        assert_eq!(
            o.undo_mark(),
            mark,
            "nothing taken, no undo step: Undo goes to the terminal edit"
        );
        assert!(msg.contains("0 device(s) or jumper(s) changed"), "{msg}");
        assert!(msg.contains("1 not matched"), "{msg}");
        assert_eq!(o.project.meta.jumpers[0].terminals, ["1", "5"], "followed");
        assert!(
            o.project.meta.jumpers[0].part.is_none(),
            "the row stood for terminals 1 and 2"
        );
    }

    #[test]
    fn one_strips_markers_are_exported_from_its_menu_with_the_chosen_lines() {
        let (_tmp, mut o) = state::tests::project();
        let a = o
            .place(1, "wc.terminal", wc_core::geom::Point::new(20.0, 20.0))
            .unwrap();
        let b = o
            .place(1, "wc.terminal", wc_core::geom::Point::new(40.0, 20.0))
            .unwrap();
        let x1 = wc_core::DeviceTag::parse("-X1").unwrap();
        o.project.devices.entry(x1).or_default().description = "Field terminals".into();
        for (id, tag) in [(&a, "-X1.1"), (&b, "-X2.1")] {
            let s = o.project.pages[1].symbols.iter_mut().find(|s| s.id == *id).unwrap();
            s.tag = Some(wc_core::DeviceTag::parse(tag).unwrap());
        }

        // The devices list offers the strip of a terminal, and nothing for other devices.
        let index = o.project.tag_index();
        let uses = |t: &str| index.get(&wc_core::DeviceTag::parse(t).unwrap()).cloned().unwrap();
        assert_eq!(
            panels::terminal_strip_of(&o, &wc_core::DeviceTag::parse("-X1.1").unwrap(), &uses("-X1.1")),
            Some("-X1".into())
        );
        let c = o.place(1, "wc.coil", wc_core::geom::Point::new(60.0, 20.0)).unwrap();
        let coil = o.project.pages[1]
            .symbols
            .iter()
            .find(|s| s.id == c)
            .unwrap()
            .tag
            .clone()
            .unwrap();
        let index = o.project.tag_index();
        assert_eq!(panels::terminal_strip_of(&o, &coil, &index[&coil]), None);

        // From that menu the dialog opens with only the strip's terminals.
        let Dialog::WagoMarking {
            kinds, strip, strips, ..
        } = wago_marking_dialog(&o, Some("-X1".into()))
        else {
            unreachable!("not the marking dialog");
        };
        assert_eq!(kinds, [true, false, false, false]);
        assert_eq!(strip.as_deref(), Some("-X1"));
        assert_eq!(strips, ["-X1", "-X2"]);

        let options = wc_report::MarkingOptions {
            kinds: vec![wc_report::MarkerKind::Terminals],
            lines: vec![wc_report::LineField::Marker, wc_report::LineField::Description],
            language: wc_report::Language::De,
            strip,
            level_separator: wc_report::LEVEL_SEPARATOR.to_owned(),
        };
        let msg = export_wago_marking(&o, &options);
        assert!(
            msg.contains("Exported 1 markers") && msg.contains("Line columns"),
            "{msg}"
        );
        let csv = std::fs::read_to_string(o.dir.join("export").join("wago-marking--X1.csv")).unwrap();
        assert_eq!(
            csv,
            "\u{feff}Typ;Gruppe;Zeile 1;Zeile 2;Anzahl\r\nKlemme;-X1;1;Field terminals;1\r\n"
        );
        assert_eq!(file_stem("=A+C1/X1"), "=A+C1_X1");
        use wc_report::LineField::{Description, Marker};
        assert_eq!(chosen_lines(&[Some(Marker), None, Some(Description)]), [Marker]);
        assert_eq!(
            chosen_lines(&[Some(Description), Some(Marker), None]),
            [Description, Marker]
        );

        // A strip drawn only on an overview page has nothing to export: no file is written.
        o.project.pages[1].overview = true;
        std::fs::remove_file(o.dir.join("export").join("wago-marking--X1.csv")).unwrap();
        let msg = export_wago_marking(&o, &options);
        assert!(msg.starts_with("Nothing exported") && msg.contains("-X1"), "{msg}");
        assert!(!o.dir.join("export").join("wago-marking--X1.csv").exists());
    }
}

#[cfg(test)]
mod escape_tests {
    use super::*;

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> bool {
        let mut esc = false;
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| esc = escape_cancels(ctx),
        );
        esc
    }

    fn escape() -> egui::Event {
        key(false)
    }

    fn release() -> egui::Event {
        egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    pub(super) fn key(repeat: bool) -> egui::Event {
        egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn escape_cancels_a_form_dialog_unless_it_closes_an_open_drop_down() {
        let ctx = egui::Context::default();
        assert!(!frame(&ctx, vec![]));
        assert!(frame(&ctx, vec![escape()]));
        // Escape held down: its repeats do not cancel the form.
        assert!(!frame(&ctx, vec![key(true)]));
        // Let go of Escape so the popup case below is a fresh press, not a repeat.
        assert!(!frame(&ctx, vec![release()]));
        ctx.memory_mut(|m| m.open_popup(egui::Id::new("combo")));
        assert!(!frame(&ctx, vec![escape()]));
    }
}

#[cfg(test)]
mod page_size_tests {
    use super::*;

    #[test]
    fn a_custom_sheet_starts_from_the_size_shown() {
        assert_eq!(
            custom_from(PageSize::A4Portrait),
            PageSize::Custom {
                width: 210,
                height: 297
            }
        );
        assert_eq!(
            custom_from(PageSize::A3),
            PageSize::Custom {
                width: 420,
                height: 297
            }
        );
    }
}

/// How the connection point dialog names an edge of a black box.
fn side_name(side: wc_core::BoxSide) -> &'static str {
    match side {
        wc_core::BoxSide::Top => "top",
        wc_core::BoxSide::Bottom => "bottom",
        wc_core::BoxSide::Left => "left",
        wc_core::BoxSide::Right => "right",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod nudge_tests {
    use super::*;
    use wc_core::geom::Point;

    /// An app with the test project open on its second page, a contact at (50, 20) and a coil
    /// at `coil` on it, the coil selected; snap 5 mm.
    fn app(coil: Point, auto_wire: bool) -> (tempfile::TempDir, App, egui::Context) {
        let (tmp, mut open) = state::tests::project();
        let page = open.project.pages.iter().position(|p| p.id == "p0002").unwrap();
        open.place(page, "wc.contact.no", Point::new(50.0, 20.0)).unwrap();
        let k = open.place(page, "wc.coil", coil).unwrap();
        let prefs = Prefs {
            snap: 5.0,
            auto_wire,
            ..Prefs::default()
        };
        let mut ed = Editor::default();
        ed.page = page;
        ed.select_only(Selection::Symbol(k));
        let app = App {
            prefs,
            open: Some(open),
            ed,
            chrome: Default::default(),
            panels: Default::default(),
            dialog: None,
            clipboard: Default::default(),
            copied_text: None,
            applied_theme: theme::Mode::Light,
            assistant: Default::default(),
            open_url: Vec::new(),
            logged: Default::default(),
            log_instead: None,
            share: Default::default(),
            symbol_editor: None,
            find: None,
            project_manager: None,
            pending: None,
            pending_for: None,
            strip_editor: None,
            library_manager: None,
            library_syncs: Default::default(),
            show_layers: false,
            live: Default::default(),
            check_follows_live: false,
            fetch: None,
            importing: None,
            printing: None,
            printer_lookup: None,
            zipping: None,
            unarchived: None,
            after_typed: Vec::new(),
            closing: Closing::No,
            title: String::new(),
            after_open: None,
            preview_behind: None,
            dock_gen: 0,
            float_unsaved: None,
            float_moved: Default::default(),
            float_place: Default::default(),
            float_opened: Default::default(),
            float_typing: false,
            float_keys: Vec::new(),
            editing: Default::default(),
        };
        (tmp, app, egui::Context::default())
    }

    /// The menu and toolbars do not offer what the symbol editor holds back: the commands it
    /// refuses show disabled while it is open, and enabled again once it is closed (#1345).
    #[test]
    fn commands_held_by_the_symbol_editor_show_disabled() {
        use chrome::Status;
        let (_tmp, mut app, _) = app(Point::new(80.0, 60.0), false);
        app.clipboard = app.open.as_ref().unwrap().copy(app.ed.page, &app.ed.selection);
        let held = [
            Action::Cut,
            Action::Copy,
            Action::Paste,
            Action::Duplicate,
            Action::Rotate,
            Action::Mirror,
            Action::SelectAll,
        ];
        let se = symbol_editor::SymbolEditor::new(Vec::new());
        for editor in [None, Some(&se)] {
            let status = StatusView {
                open: app.open.as_ref(),
                ed: &app.ed,
                prefs: &app.prefs,
                clipboard: &app.clipboard,
                sharing: false,
                share_undo: false,
                share_redo: false,
                show_layers: false,
                symbol_editor: editor,
            };
            for a in held {
                assert!(held_by_symbol_editor(a));
                assert_eq!(status.enabled(a), editor.is_none(), "{a:?}");
            }
        }
    }

    /// One frame with `key` pressed; `focus_text` gives a text field the keyboard first.
    fn press(app: &mut App, ctx: &egui::Context, key: Key, focus_text: bool) {
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            if focus_text {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("a text field")));
            }
            app.nudge_by_arrows(ctx);
        });
    }

    fn coil_at(app: &App) -> Point {
        let open = app.open.as_ref().unwrap();
        open.project.pages[app.ed.page].symbols[1].at
    }

    fn wires(app: &App) -> usize {
        let open = app.open.as_ref().unwrap();
        open.project.pages[app.ed.page].wires.len()
    }

    #[test]
    fn an_arrow_press_through_the_app_frame_moves_the_selection() {
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let mut frame = eframe::Frame::_new_kittest();
        // As App::new does; the fonts take effect from the next frame.
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            eframe::App::update(&mut app, ctx, &mut frame)
        });
        assert_eq!(coil_at(&app), Point::new(80.0, 60.0));
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| eframe::App::update(&mut app, ctx, &mut frame));
        assert_eq!(
            coil_at(&app),
            Point::new(85.0, 60.0),
            "the app's frame nudges the selection"
        );
    }

    /// The app's shortcuts read in a floating panel's own window run with the next frame's keys,
    /// and a panel floating inside the main window (where only one window opens, as here) does
    /// not run the main window's keys a second time (#2156).
    #[test]
    fn keys_from_a_floating_window_run_once_in_the_next_frame() {
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let mut run = |app: &mut App, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame));
        };
        run(&mut app, Vec::new());
        let grid = app.prefs.show_grid;
        app.float_keys.push(Action::ToggleGrid);
        run(&mut app, Vec::new());
        assert_ne!(app.prefs.show_grid, grid, "the floating window's G toggles the grid");
        assert!(app.float_keys.is_empty());
        // A dialog opened since takes the queued keys, as it takes the main window's.
        let grid = app.prefs.show_grid;
        app.dialog = Some(Dialog::Message("Note".into()));
        app.float_keys.push(Action::ToggleGrid);
        run(&mut app, Vec::new());
        assert_eq!(app.prefs.show_grid, grid, "dropped under the dialog");
        assert!(app.float_keys.is_empty());
        app.dialog = None;
        // Floating inside the main window: one G press toggles the grid once, not twice.
        app.apply_dock_cmd(dock::DockCmd::Float(dock::Pane::Symbols));
        run(&mut app, Vec::new());
        run(&mut app, Vec::new());
        let grid = app.prefs.show_grid;
        let g = egui::Event::Key {
            key: Key::G,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, vec![g]);
        run(&mut app, Vec::new());
        assert_ne!(app.prefs.show_grid, grid, "toggled once");
        assert!(app.float_keys.is_empty());
    }

    #[test]
    fn each_arrow_press_is_one_snap_step_and_one_undo_step() {
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        press(&mut app, &ctx, Key::ArrowRight, false);
        assert_eq!(coil_at(&app), Point::new(85.0, 60.0));
        press(&mut app, &ctx, Key::ArrowDown, false);
        assert_eq!(coil_at(&app), Point::new(85.0, 65.0));
        assert!(app.open.as_mut().unwrap().undo());
        assert_eq!(coil_at(&app), Point::new(85.0, 60.0), "one undo takes back one press");
        assert!(app.open.as_mut().unwrap().undo());
        assert_eq!(
            coil_at(&app),
            Point::new(80.0, 60.0),
            "the second undo takes back the first press"
        );
    }

    #[test]
    fn nothing_moves_while_a_text_field_has_the_keyboard_or_a_drag_runs() {
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let revision = app.open.as_ref().unwrap().revision();
        press(&mut app, &ctx, Key::ArrowRight, true);
        assert_eq!(coil_at(&app), Point::new(80.0, 60.0));
        app.ed.start_move_drag();
        press(&mut app, &ctx, Key::ArrowRight, false);
        assert_eq!(
            coil_at(&app),
            Point::new(80.0, 60.0),
            "no nudge in the middle of a move drag"
        );
        // Nothing selected (and the drag over): a press takes no undo step.
        let page = app.ed.page;
        app.ed = Editor::default();
        app.ed.page = page;
        press(&mut app, &ctx, Key::ArrowRight, false);
        assert_eq!(
            app.open.as_ref().unwrap().revision(),
            revision,
            "no press took an undo step or changed the project"
        );
    }

    #[test]
    fn a_nudge_wires_pins_that_line_up_only_with_auto_wiring_on() {
        for on in [true, false] {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), on);
            press(&mut app, &ctx, Key::ArrowLeft, false);
            assert_eq!(coil_at(&app), Point::new(50.0, 60.0));
            assert_eq!(wires(&app), usize::from(on), "auto-wiring {on}");
            // The wire is part of the press's undo step.
            assert!(app.open.as_mut().unwrap().undo());
            assert_eq!((coil_at(&app), wires(&app)), (Point::new(55.0, 60.0), 0));
        }
    }

    /// A device tag typed in the Properties panel and not entered yet (the field still has the
    /// keyboard) is entered before Ctrl+S saves, one frame later: the saved project has it (#932).
    #[test]
    fn ctrl_s_saves_a_value_typed_but_not_entered_yet() {
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        let mut frame_with = |app: &mut App, events: Vec<egui::Event>, modifiers: Modifiers| {
            let raw = egui::RawInput {
                events,
                modifiers,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame));
        };
        let tag = |app: &App| {
            let open = app.open.as_ref().unwrap();
            open.project.pages[app.ed.page].symbols[1]
                .tag
                .as_ref()
                .map(ToString::to_string)
        };
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        ctx.memory_mut(|m| m.request_focus(field));
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        assert!(
            ctx.memory(|m| m.has_focus(field)),
            "the device tag field has the keyboard"
        );
        let before = tag(&app).unwrap();
        // The cursor goes to the end of the field: "-K2" becomes "-K27". The text and Ctrl+S
        // come in one frame, as with fast typing: the field still takes the text.
        let typed = format!("{before}7");
        let save = egui::Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        frame_with(&mut app, vec![egui::Event::Text("7".into()), save], Modifiers::COMMAND);
        assert_eq!(tag(&app), Some(before), "typed, not entered yet");
        assert_eq!(app.after_typed, [Action::Save], "the save waits a frame");
        // Ctrl+O in the frame the save waits for runs after the save, on the project saved.
        let open_key = egui::Event::Key {
            key: Key::O,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        frame_with(&mut app, vec![open_key], Modifiers::COMMAND);
        assert!(
            matches!(app.pending, Some(Pending::Open)),
            "the Open waited behind the save"
        );
        assert!(
            app.assistant.typed_field,
            "an assistant's open in the frame the value is entered waits too (#1091)"
        );
        assert_eq!(tag(&app).as_ref(), Some(&typed), "entered before the save");
        let open = app.open.as_ref().unwrap();
        assert!(!open.dirty, "saved after the value was entered");
        let saved = wc_core::store::load(&open.dir).unwrap();
        let page = &saved.pages[app.ed.page];
        assert!(
            page.symbols
                .iter()
                .any(|s| s.tag.as_ref().is_some_and(|t| t.to_string() == typed)),
            "the saved project has the typed tag"
        );
    }

    /// A base project fetched for a new project while Ctrl+S waits a frame for a typed value
    /// does not replace the open project first: the open project is saved with the typed value,
    /// and the new one still waits (#932).
    #[test]
    fn a_fetched_project_waits_while_a_save_waits_for_a_typed_value() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        let mut frame_with = |app: &mut App, events: Vec<egui::Event>, modifiers: Modifiers| {
            let raw = egui::RawInput {
                events,
                modifiers,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame));
        };
        let tag = |app: &App| {
            let open = app.open.as_ref().unwrap();
            open.project.pages[app.ed.page].symbols[1]
                .tag
                .as_ref()
                .map(ToString::to_string)
        };
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        ctx.memory_mut(|m| m.request_focus(field));
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        assert!(
            ctx.memory(|m| m.has_focus(field)),
            "the device tag field has the keyboard"
        );
        let typed = format!("{}7", tag(&app).unwrap());
        let was_open = app.open.as_ref().unwrap().dir.clone();
        // A new project's base project is fetched, and its outcome is already in.
        let new_dir = tmp.path().join("fetched");
        wc_core::store::create(&new_dir, "Fetched").unwrap();
        let (tx, done) = std::sync::mpsc::channel();
        tx.send(Ok(())).unwrap();
        app.fetch = Some(BaseFetch {
            dir: new_dir,
            source: "https://example.invalid/base.git".into(),
            was_open: Some(was_open.clone()),
            made: false,
            cancel: std::sync::Arc::default(),
            done,
        });
        let save = egui::Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        frame_with(&mut app, vec![egui::Event::Text("7".into()), save], Modifiers::COMMAND);
        assert_eq!(app.after_typed, [Action::Save], "the save waits a frame");
        assert_eq!(
            app.open.as_ref().map(|o| &o.dir),
            Some(&was_open),
            "the fetched project does not replace the open one while the save waits"
        );
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        assert!(app.after_typed.is_empty(), "the save ran");
        let open = app.open.as_ref().unwrap();
        assert_eq!(open.dir, was_open, "the open project was saved before any replacement");
        assert!(!open.dirty, "saved after the value was entered");
        assert_eq!(tag(&app).as_ref(), Some(&typed), "entered before the save");
        let saved = wc_core::store::load(&was_open).unwrap();
        assert!(
            saved.pages[app.ed.page]
                .symbols
                .iter()
                .any(|s| s.tag.as_ref().is_some_and(|t| t.to_string() == typed)),
            "the saved project has the typed tag"
        );
        assert!(app.fetch.is_some(), "the fetched project still waits to be opened");
        // Not opened here: opening it would remember it in the user's own settings.
        app.fetch = None;
    }

    /// One frame of the whole app; `close` adds the window's close button. Returns the
    /// commands the frame sent to the window.
    fn app_frame(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        close: bool,
    ) -> Vec<egui::ViewportCommand> {
        let out = app_frame_output(app, ctx, events, close);
        out.viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default()
    }

    /// [`app_frame`], returning all the frame gave: what it painted too.
    fn app_frame_output(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>, close: bool) -> egui::FullOutput {
        let mut frame = eframe::Frame::_new_kittest();
        let mut raw = egui::RawInput {
            events,
            ..Default::default()
        };
        if close {
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .events
                .push(egui::ViewportEvent::Close);
        }
        ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame))
    }

    /// Click the button labelled `label` where the frame painted it (the topmost one, as in an
    /// open dialog), as a person does: the pointer moves onto it, presses and lets go. Then one
    /// more frame, for the work the click asked for. Returns the commands those frames sent to
    /// the window.
    fn click_button(app: &mut App, ctx: &egui::Context, label: &str) -> Vec<egui::ViewportCommand> {
        // A window just opened is laid out unseen in its first frame: a second one shows it.
        let Some(at) = (0..2).find_map(|_| {
            let out = app_frame_output(app, ctx, Vec::new(), false);
            out.shapes.iter().rev().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
        }) else {
            unreachable!("no {label} button painted")
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut sent = Vec::new();
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
            Vec::new(),
        ] {
            sent.extend(app_frame(app, ctx, events, false));
        }
        sent
    }

    /// [`click_button`] without its last, idle frame: the frame after the release is the
    /// caller's.
    fn click_button_only(app: &mut App, ctx: &egui::Context, label: &str) {
        let Some(at) = (0..2).find_map(|_| {
            let out = app_frame_output(app, ctx, Vec::new(), false);
            out.shapes.iter().rev().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
        }) else {
            unreachable!("no {label} button painted")
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ] {
            app_frame(app, ctx, events, false);
        }
    }

    /// While an import runs, its window's Grid and Dark mode controls read as on when the grid
    /// is shown and the theme is dark, as the toolbar and menu show them.
    #[test]
    fn the_import_window_shows_the_grid_and_dark_mode_as_they_are() {
        let tab = egui::Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for (grid, dark) in [(true, true), (false, false), (true, false), (false, true)] {
            let (tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            app.prefs.show_grid = grid;
            app.prefs.theme = if dark { theme::Mode::Dark } else { theme::Mode::Light };
            theme::apply(&ctx, app.prefs.theme);
            let (job, _running) = imports::Job::running("plan.edz", tmp.path());
            app.importing = Some(Importing {
                job,
                kind: imports::Kind::Eplan,
                file: tmp.path().join("plan.edz"),
                lib: None,
                target: None,
                made: None,
            });
            app_frame(&mut app, &ctx, Vec::new(), false);
            // Tab through the window's controls and read whether each shows as on.
            let mut seen: std::collections::BTreeMap<String, bool> = Default::default();
            for _ in 0..200 {
                let out = app_frame_output(&mut app, &ctx, vec![tab.clone()], false);
                for e in &out.platform_output.events {
                    if let egui::output::OutputEvent::FocusGained(w) = e
                        && let (Some(label), Some(on)) = (&w.label, w.selected)
                    {
                        seen.insert(label.clone(), on);
                    }
                }
                if seen.contains_key("Grid") && seen.contains_key("Dark mode") {
                    break;
                }
            }
            assert!(app.importing.is_some(), "the import still runs");
            assert_eq!(seen.get("Grid"), Some(&grid), "grid {grid}, dark {dark}: {seen:?}");
            assert_eq!(seen.get("Dark mode"), Some(&dark), "grid {grid}, dark {dark}: {seen:?}");
        }
    }

    /// Save as template keeps the saved project in the templates folder (not while it has
    /// unsaved changes, nor under a name a template has), and New project lists it by name and
    /// makes a project from it (#2074).
    #[test]
    fn save_as_template_keeps_the_project_and_new_project_starts_from_it() {
        let (tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        let templates = tmp.path().join("settings").join("templates");
        prefs::TEMPLATES_DIR.with(|d| *d.borrow_mut() = Some(templates.clone()));
        app.open
            .as_mut()
            .unwrap()
            .project
            .meta
            .title_block
            .insert("project_title".into(), "{name}".into());
        app.run(Action::SaveAsTemplate);
        assert!(matches!(&app.dialog, Some(Dialog::SaveTemplate { name, .. }) if !name.is_empty()));
        app.dialog = None;
        let e = app.save_template("Standard").unwrap_err();
        assert!(e.contains("unsaved changes"), "{e}");
        assert!(!templates.exists(), "nothing is made");
        app.open.as_mut().unwrap().save().unwrap();
        let dir = app.open.as_ref().unwrap().dir.clone();
        std::fs::create_dir_all(dir.join("export")).unwrap();
        std::fs::write(dir.join("export").join("drawing.pdf"), b"%PDF").unwrap();
        app.dialog = Some(Dialog::SaveTemplate {
            name: "Standard".into(),
            error: None,
        });
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        click_button(&mut app, &ctx, "Save");
        assert!(app.dialog.is_none());
        assert!(app.ed.message.contains("\"Standard\""), "{}", app.ed.message);
        let kept = templates.join("Standard");
        assert!(kept.join(wc_core::store::PROJECT_FILE).is_file());
        assert!(!kept.join("export").exists(), "the exports stay out");
        assert!(!kept.join(".git").exists(), "the history stays out");
        let e = app.save_template("standard").unwrap_err();
        assert!(e.contains("there already"), "{e}");
        for bad in ["", "a/b", "..", "x:"] {
            assert!(app.save_template(bad).is_err(), "{bad:?}");
        }
        assert_eq!(prefs::templates().unwrap(), [("Standard".to_owned(), kept.clone())]);

        // New project shows the template by name, and picking it makes it the base project.
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.dialog = Some(Dialog::NewProject {
            location: prefs::FolderField::typed(tmp.path().display().to_string()),
            name: "Pump station".into(),
            base: String::new(),
            error: None,
        });
        // Windows CI twice found the list closed after one click (the cause is not known; the
        // same frames open it on Linux and macOS), so click again while it is closed.
        for _ in 0..3 {
            click_button(&mut app, &ctx, "Pick a template…");
            if ctx.memory(|m| m.any_popup_open()) {
                break;
            }
        }
        // Let the list's popup settle for a few frames before the click. Windows CI once found
        // no "Standard" in it after the two frames `click_button` waits, so say what was
        // painted if it is missing.
        let mut painted = Vec::new();
        for _ in 0..5 {
            let out = app_frame_output(&mut app, &ctx, Vec::new(), false);
            painted = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        assert!(
            painted.iter().any(|t| t == "Standard"),
            "the template list shows Standard (popup open: {}); painted: {painted:?}",
            ctx.memory(|m| m.any_popup_open())
        );
        click_button(&mut app, &ctx, "Standard");
        assert!(
            matches!(&app.dialog, Some(Dialog::NewProject { base, .. }) if *base == kept.display().to_string()),
            "the template is the base project"
        );
        click_button(&mut app, &ctx, "Create");
        let new = tmp.path().join("Pump station");
        let made = wc_core::store::load(&new).unwrap();
        assert_eq!(made.meta.name, "Pump station");
        assert_eq!(made.meta.title_block["project_title"], "Pump station");
        assert_eq!(
            std::fs::canonicalize(&app.open.as_ref().unwrap().dir).unwrap(),
            std::fs::canonicalize(&new).unwrap(),
            "the new project is open"
        );
        prefs::TEMPLATES_DIR.with(|d| *d.borrow_mut() = None);
    }

    /// The Save button of an open Save as template dialog refuses what the menu action refuses:
    /// an archive started meanwhile, and a black-box form change not applied yet (which leaves
    /// the project itself unchanged). Once the change is saved, the template is made with it.
    #[test]
    fn save_as_template_refuses_a_running_archive_and_a_black_box_draft() {
        let (tmp, mut app, _ctx, id) = black_box_draft_app();
        let templates = tmp.path().join("settings").join("templates");
        prefs::TEMPLATES_DIR.with(|d| *d.borrow_mut() = Some(templates.clone()));
        let e = app.save_template("Boxes").unwrap_err();
        assert!(e.contains("unsaved changes"), "{e}");
        assert!(!templates.exists(), "nothing is made");

        let (_tx, done) = std::sync::mpsc::channel();
        app.zipping = Some(Zipping {
            work: ZipWork::Archive {
                file: tmp.path().join("Plant.zip"),
                note: String::new(),
                unsaved: false,
            },
            done,
            cancel: Default::default(),
        });
        assert_eq!(app.save_template("Boxes").unwrap_err(), ZIP_RUNNING);
        app.zipping = None;

        app.run(Action::Save);
        assert!(!app.unsaved(), "the form's change is applied and saved");
        app.save_template("Boxes").unwrap();
        let page = app.ed.page;
        assert_eq!(box_points_on_disk(&templates.join("Boxes"), page, &id), ["A"]);

        // A templates folder that cannot be read says so, in the list and when saving.
        let not_a_folder = tmp.path().join("not-a-folder");
        std::fs::write(&not_a_folder, b"").unwrap();
        prefs::TEMPLATES_DIR.with(|d| *d.borrow_mut() = Some(not_a_folder));
        let e = prefs::templates().unwrap_err();
        assert!(e.contains("cannot be read"), "{e}");
        let e = app.save_template("Other").unwrap_err();
        assert!(e.contains("cannot be read"), "{e}");
        prefs::TEMPLATES_DIR.with(|d| *d.borrow_mut() = None);
    }

    /// Escape cancels the Open project, Save as, New project and Save as macro dialogs, as it
    /// does the other small dialogs.
    #[test]
    fn escape_cancels_the_path_and_macro_dialogs() {
        let dialogs: [fn() -> Dialog; 4] = [
            || Dialog::OpenPath(prefs::FolderField::typed(""), None),
            || Dialog::SaveAsPath(prefs::FolderField::typed(""), None),
            || Dialog::NewProject {
                location: prefs::FolderField::typed(""),
                name: String::new(),
                base: String::new(),
                error: None,
            },
            || Dialog::SaveMacro {
                clip: Default::default(),
                page: None,
                name: "M".into(),
                description: String::new(),
                error: None,
            },
        ];
        for make in dialogs {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            theme::apply(&ctx, app.prefs.theme);
            app.dialog = Some(make());
            app_frame(&mut app, &ctx, Vec::new(), false);
            assert!(app.dialog.is_some());
            let escape = egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            app_frame(&mut app, &ctx, vec![escape], false);
            assert!(app.dialog.is_none(), "Escape cancels");
        }
    }

    /// Escape that cancels one of those dialogs is used up there: a shape half drawn in the
    /// symbol editor behind it is kept.
    #[test]
    fn escape_on_a_path_or_macro_dialog_keeps_a_half_drawn_symbol_shape() {
        let dialogs: [fn() -> Dialog; 4] = [
            || Dialog::OpenPath(prefs::FolderField::typed(""), None),
            || Dialog::SaveAsPath(prefs::FolderField::typed(""), None),
            || Dialog::NewProject {
                location: prefs::FolderField::typed(""),
                name: String::new(),
                base: String::new(),
                error: None,
            },
            || Dialog::SaveMacro {
                clip: Default::default(),
                page: None,
                name: "M".into(),
                description: String::new(),
                error: None,
            },
        ];
        for make in dialogs {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            theme::apply(&ctx, app.prefs.theme);
            let mut ed = symbol_editor::SymbolEditor::new(Vec::new());
            ed.set_tool(symbol_editor::Tool::Line);
            ed.click(Point::new(0.0, 0.0));
            ed.owner = app.open.as_ref().map(|o| o.dir.clone());
            assert!(ed.drawing_shape());
            app.symbol_editor = Some(ed);
            app.dialog = Some(make());
            app_frame(&mut app, &ctx, Vec::new(), false);
            app_frame(&mut app, &ctx, Vec::new(), false);
            ctx.memory_mut(|m| m.stop_text_input());
            let escape = egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            app_frame(&mut app, &ctx, vec![escape], false);
            assert!(app.dialog.is_none(), "Escape cancels");
            assert!(
                app.symbol_editor
                    .as_ref()
                    .is_some_and(symbol_editor::SymbolEditor::drawing_shape),
                "the half drawn shape is kept"
            );
        }
    }

    /// Enter in either field of Save as macro saves the macro when it has a name, and does
    /// nothing while the name is blank.
    #[test]
    fn enter_in_a_macro_field_saves_only_a_named_macro() {
        let key = |key: Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        // Tab to the next widget and say what took the focus: its kind and its text.
        let tab = |app: &mut App, ctx: &egui::Context| {
            let out = app_frame_output(app, ctx, vec![key(Key::Tab)], false);
            out.platform_output.events.iter().find_map(|e| match e {
                egui::output::OutputEvent::FocusGained(w) => Some((w.typ, w.current_text_value.clone())),
                _ => None,
            })
        };
        for (name, in_description) in [("Starter", false), ("Starter", true), ("  ", false), ("  ", true)] {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            theme::apply(&ctx, app.prefs.theme);
            // The selected coil is what the macro holds.
            let clip = app.open.as_ref().unwrap().copy(app.ed.page, &app.ed.selection);
            assert!(!clip.is_empty());
            app.dialog = Some(Dialog::SaveMacro {
                clip,
                page: None,
                name: name.into(),
                description: String::new(),
                error: None,
            });
            app_frame(&mut app, &ctx, Vec::new(), false);
            // Tab past the menus to the Name field, and on to Description if asked.
            let mut tabs = 0;
            while tab(&mut app, &ctx) != Some((egui::WidgetType::TextEdit, Some(name.to_owned()))) {
                tabs += 1;
                assert!(tabs < 200, "no Name field to tab to");
            }
            if in_description {
                assert_eq!(
                    tab(&mut app, &ctx),
                    Some((egui::WidgetType::TextEdit, Some(String::new()))),
                    "Description follows Name"
                );
            }
            // A frame with the field focused, so Enter makes it lose the focus.
            app_frame(&mut app, &ctx, Vec::new(), false);
            app_frame(&mut app, &ctx, vec![key(Key::Enter)], false);
            let saved = app.ed.message.starts_with("Saved macro");
            if name.trim().is_empty() {
                assert!(app.dialog.is_some(), "a blank name is not saved ({in_description})");
                assert!(!saved, "{}", app.ed.message);
            } else {
                assert!(app.dialog.is_none(), "Enter saves ({in_description})");
                assert!(saved, "{}", app.ed.message);
            }
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// The version and branch dialogs give their field the keyboard when they open, so typing
    /// goes straight in; Enter (Ctrl+Enter in the multi-line message) does nothing while the
    /// field is blank, and Escape cancels them.
    #[test]
    fn version_and_branch_dialogs_take_typing_at_once_and_close_on_escape() {
        for commit in [true, false] {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            theme::apply(&ctx, app.prefs.theme);
            app.dialog = Some(if commit {
                Dialog::Commit(String::new(), false)
            } else {
                Dialog::NewBranch(String::new(), false)
            });
            app_frame(&mut app, &ctx, Vec::new(), false);
            let confirm = key(Key::Enter, if commit { Modifiers::COMMAND } else { Modifiers::NONE });
            app_frame(&mut app, &ctx, vec![confirm], false);
            assert!(app.dialog.is_some(), "commit {commit}: nothing to confirm yet");
            app_frame(&mut app, &ctx, vec![egui::Event::Text("fix".into())], false);
            match &app.dialog {
                Some(Dialog::Commit(text, _) | Dialog::NewBranch(text, _)) => {
                    assert_eq!(text, "fix", "commit {commit}: typed into the field")
                }
                _ => unreachable!("commit {commit}: the dialog stays open"),
            }
            app_frame(&mut app, &ctx, vec![key(Key::Escape, Modifiers::NONE)], false);
            assert!(app.dialog.is_none(), "commit {commit}: Escape cancels");
        }
    }

    /// An app with its coil moved one step: the project has unsaved changes.
    fn changed_app() -> (tempfile::TempDir, App, egui::Context) {
        let (tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.open.as_mut().unwrap().save().unwrap();
        press(&mut app, &ctx, Key::ArrowLeft, false);
        assert!(app.open.as_ref().unwrap().dirty, "the move is not saved yet");
        (tmp, app, ctx)
    }

    fn coil_on_disk(app: &App) -> Point {
        let saved = wc_core::store::load(&app.open.as_ref().unwrap().dir).unwrap();
        saved.pages[app.ed.page].symbols[1].at
    }

    /// Whether the frame painted the text `label`.
    fn painted(app: &mut App, ctx: &egui::Context, label: &str) -> bool {
        let out = app_frame_output(app, ctx, Vec::new(), false);
        out.shapes
            .iter()
            .any(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == label))
    }

    /// File > Close project (Ctrl+W) with unsaved changes asks first: Cancel keeps the project
    /// open with its changes, Don't save closes it and shows the start screen (#2029).
    #[test]
    fn close_project_asks_about_unsaved_changes_first() {
        let ctrl_w = || vec![key(Key::W, Modifiers::COMMAND)];
        let (_tmp, mut app, ctx) = changed_app();
        app_frame(&mut app, &ctx, ctrl_w(), false);
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(Leave::CloseProject))),
            "the person is asked"
        );
        click_button(&mut app, &ctx, "Cancel");
        assert!(app.dialog.is_none());
        assert!(
            app.open.as_ref().is_some_and(|o| o.dirty),
            "Cancel keeps the project and its change"
        );
        app_frame(&mut app, &ctx, ctrl_w(), false);
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::CloseProject))));
        let sent = click_button(&mut app, &ctx, "Don't save");
        assert!(app.open.is_none(), "Don't save closes the project");
        assert!(!sent.contains(&egui::ViewportCommand::Close), "the window stays open");
        assert!(painted(&mut app, &ctx, "Open…"), "the start screen shows");
    }

    /// File > Close project without unsaved changes closes at once and shows the start screen;
    /// the menus and the frame cope with no project open (#2029).
    #[test]
    fn close_project_without_changes_shows_the_start_screen() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.open.as_mut().unwrap().save().unwrap();
        app.find = Some(Default::default());
        app_frame(&mut app, &ctx, vec![key(Key::W, Modifiers::COMMAND)], false);
        assert!(app.open.is_none(), "closed");
        assert!(app.dialog.is_none(), "nothing asked");
        assert!(app.find.is_none(), "the find window went with the project");
        assert!(painted(&mut app, &ctx, "Open…"), "the start screen shows");
        // With no project open the project's own commands do nothing.
        for a in [Action::Save, Action::AddPage, Action::CloseProject, Action::ExportPdf] {
            app.run(a);
        }
        assert!(app.open.is_none());
        app_frame(&mut app, &ctx, Vec::new(), false);
    }

    /// File > Exit (Ctrl+Q) asks about unsaved changes as the window's close button does, and
    /// closes the window once answered; without changes it closes at once (#2029).
    #[test]
    fn exit_asks_about_unsaved_changes_then_closes_the_window() {
        use egui::ViewportCommand::Close;
        let fresh = app;
        let ctrl_q = || vec![key(Key::Q, Modifiers::COMMAND)];
        let (_tmp, mut app, ctx) = changed_app();
        let sent = app_frame(&mut app, &ctx, ctrl_q(), false);
        assert!(!sent.contains(&Close), "not closed yet");
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
            "the person is asked"
        );
        let sent = click_button(&mut app, &ctx, "Cancel");
        assert!(!sent.contains(&Close), "Cancel keeps the window");
        assert!(app.open.as_ref().is_some_and(|o| o.dirty));
        app_frame(&mut app, &ctx, ctrl_q(), false);
        let sent = click_button(&mut app, &ctx, "Don't save");
        assert!(sent.contains(&Close), "Don't save closes the window");

        let (_tmp, mut clean, ctx) = fresh(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        clean.open.as_mut().unwrap().save().unwrap();
        let sent = app_frame(&mut clean, &ctx, ctrl_q(), false);
        assert!(sent.contains(&Close), "nothing unsaved: closes at once");
        assert!(clean.dialog.is_none());
    }

    /// Unsaved changes in the symbol editor are not dropped with the project: Close project,
    /// Exit, Open, Open archive, New project and opening another project stop with a message
    /// until the symbol is saved or the editor closed (#2029).
    #[test]
    fn unsaved_symbol_edits_stop_leaving_the_project() {
        use egui::ViewportCommand::Close;
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.open.as_mut().unwrap().save().unwrap();
        let dir = app.open.as_ref().unwrap().dir.clone();
        let mut ed = symbol_editor::SymbolEditor::new(Vec::new());
        ed.owner = Some(dir.clone());
        ed.set_tool(symbol_editor::Tool::Line);
        ed.click(Point::new(0.0, 0.0));
        ed.click(Point::new(10.0, 0.0));
        assert!(ed.unsaved(), "a line was drawn");
        app.symbol_editor = Some(ed);
        let held = |app: &App| {
            app.open.as_ref().is_some_and(|o| o.dir == dir)
                && app.symbol_editor.as_ref().is_some_and(|e| e.unsaved())
                && app.ed.message.contains("symbol editor has unsaved changes")
        };

        app_frame(&mut app, &ctx, vec![key(Key::W, Modifiers::COMMAND)], false);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(held(&app), "Close project: {}", app.ed.message);

        app.ed.message.clear();
        let sent = app_frame(&mut app, &ctx, vec![key(Key::Q, Modifiers::COMMAND)], false);
        let sent2 = app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!sent.contains(&Close) && !sent2.contains(&Close), "Exit");
        assert!(held(&app), "Exit: {}", app.ed.message);

        for a in [Action::Open, Action::OpenArchive, Action::NewProject] {
            app.ed.message.clear();
            app.run(a);
            assert!(app.pending.is_none() && app.dialog.is_none(), "{a:?}");
            assert!(held(&app), "{a:?}: {}", app.ed.message);
        }

        let (_other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        let mut prefs = std::mem::take(&mut app.prefs);
        app.ed.message.clear();
        app.open_dir(&other.dir, &mut prefs);
        assert!(held(&app), "a recent project: {}", app.ed.message);
        // Answered Don't save to the project's question after the symbol was changed.
        app.ed.message.clear();
        app.leave(Leave::CloseProject);
        assert!(held(&app), "Don't save: {}", app.ed.message);

        // Once the editor is closed (dropping its changes on purpose), the project closes.
        app.symbol_editor = None;
        app_frame(&mut app, &ctx, vec![key(Key::W, Modifiers::COMMAND)], false);
        assert!(app.open.is_none(), "closed");

        // An editor without changes does not hold anything up.
        let (_tmp, mut app, ctx) = app_with_editor_unchanged();
        app_frame(&mut app, &ctx, vec![key(Key::W, Modifiers::COMMAND)], false);
        assert!(app.open.is_none(), "closed with an unchanged symbol editor open");
        app.prefs = prefs;
    }

    fn app_with_editor_unchanged() -> (tempfile::TempDir, App, egui::Context) {
        let (tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.open.as_mut().unwrap().save().unwrap();
        let mut ed = symbol_editor::SymbolEditor::new(Vec::new());
        ed.owner = app.open.as_ref().map(|o| o.dir.clone());
        app.symbol_editor = Some(ed);
        (tmp, app, ctx)
    }

    /// The project manager's Duplicate puts the copy on the Recent list, and its Delete takes
    /// the deleted folder (and the projects in it) off it, keeping a sibling with a longer name
    /// (#2072 review).
    #[test]
    fn duplicate_and_delete_in_the_project_manager_update_recent() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let (other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        let other_dir = prefs::absolute(&other.dir).unwrap();
        app.prefs.recent = vec![other_dir.clone()];
        app.project_manager = Some(Default::default());

        let Some(parent) = other_dir.parent() else {
            unreachable!()
        };
        app.duplicate_project(&other_dir, "Copied plant");
        assert!(parent.join("Copied plant").is_dir(), "the copy is made");
        // Remembered as the copy resolved its folder (on macOS the temporary folder is reached
        // through a link, /var to /private/var), so compared as the file system walks it.
        let Some(copy) = app.prefs.recent.first().cloned() else {
            unreachable!("Recent is not empty")
        };
        assert_eq!(
            copy.canonicalize().ok(),
            parent.join("Copied plant").canonicalize().ok(),
            "the copy is on Recent first: {:?}",
            app.prefs.recent
        );

        // A sibling whose name starts with the deleted one's stays on the list.
        let sibling = PathBuf::from(format!("{}-b", copy.display()));
        app.prefs.recent.push(sibling.clone());
        let mut binned = Vec::new();
        app.delete_project(&copy, |p| {
            binned.push(p.to_path_buf());
            Ok(())
        });
        assert_eq!(binned, std::slice::from_ref(&copy), "the folder went to the bin");
        assert!(!app.prefs.recent.contains(&copy), "{:?}", app.prefs.recent);
        assert!(app.prefs.recent.contains(&other_dir) && app.prefs.recent.contains(&sibling));
        drop(other_tmp);
    }

    /// Every file under `dir` with its bytes, for telling what a step changed.
    fn files_of(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    todo.push(path);
                } else {
                    out.insert(
                        path.strip_prefix(dir).unwrap().to_path_buf(),
                        std::fs::read(&path).unwrap(),
                    );
                }
            }
        }
        out
    }

    /// The project manager's Properties edits a project that is not open: OK saves the fields
    /// edited into that project's `project.toml` and changes no other file, and the open project
    /// is left alone (#2071).
    #[test]
    fn properties_in_the_project_manager_save_only_that_project_s_project_toml() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.open.as_mut().unwrap().save().unwrap();
        let open_before = app.open.as_ref().unwrap().project.clone();
        let open_files = files_of(&app.open.as_ref().unwrap().dir);
        let (_other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        let other_dir = prefs::absolute(&other.dir).unwrap();
        let before = files_of(&other_dir);
        let meta_before = other.project.meta.clone();
        app.project_manager = Some(Default::default());

        app.project_props_of(&other_dir);
        let Some(Dialog::ProjectProps {
            name, fields, other, ..
        }) = &mut app.dialog
        else {
            unreachable!("the form is open");
        };
        assert!(other.is_some(), "the form is for the other project");
        *name = "Renamed plant".into();
        let Some((_, customer)) = fields.iter_mut().find(|(k, _)| k == "customer") else {
            unreachable!("no customer field in {fields:?}");
        };
        *customer = "ACME".into();
        for _ in 0..3 {
            app_frame(&mut app, &ctx, Vec::new(), false);
        }
        click_button(&mut app, &ctx, "OK");
        let _ = app_frame_output(&mut app, &ctx, Vec::new(), false);
        assert!(app.dialog.is_none(), "the form closed");

        // Only project.toml changed, and in it only the fields edited.
        let after = files_of(&other_dir);
        let changed: Vec<&PathBuf> = after
            .iter()
            .filter(|(p, b)| before.get(*p) != Some(*b))
            .map(|(p, _)| p)
            .chain(before.keys().filter(|p| !after.contains_key(*p)))
            .collect();
        assert_eq!(changed, [&PathBuf::from("project.toml")], "{changed:?}");
        let reloaded = state::Open::load(&other_dir).unwrap();
        let mut want = meta_before;
        want.name = "Renamed plant".into();
        want.title_block.insert("customer".into(), "ACME".into());
        assert_eq!(reloaded.project.meta, want);
        // The open project is as it was, in memory and on disk.
        assert_eq!(app.open.as_ref().unwrap().project, open_before);
        assert_eq!(files_of(&app.open.as_ref().unwrap().dir), open_files);
        assert!(!app.open.as_ref().unwrap().dirty);
        let note = app
            .project_manager
            .as_ref()
            .and_then(|pm| pm.note.clone())
            .unwrap_or_default();
        assert!(note.starts_with("Saved the properties of "), "{note}");
    }

    /// Another project changed outside after its Properties opened is not saved over: OK leaves
    /// its files as the other program left them and says why.
    #[test]
    fn properties_in_the_project_manager_do_not_write_over_a_change_made_since() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.open.as_mut().unwrap().save().unwrap();
        let (_other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        let other_dir = prefs::absolute(&other.dir).unwrap();
        app.project_manager = Some(Default::default());
        app.project_props_of(&other_dir);
        let Some(Dialog::ProjectProps { name, .. }) = &mut app.dialog else {
            unreachable!("the form is open");
        };
        *name = "Renamed plant".into();
        // Another program sets the customer while the form is open.
        let mut outside = state::Open::load(&other_dir).unwrap();
        outside
            .project
            .meta
            .title_block
            .insert("customer".into(), "Outside".into());
        outside.save().unwrap();
        let before = files_of(&other_dir);
        for _ in 0..3 {
            app_frame(&mut app, &ctx, Vec::new(), false);
        }
        click_button(&mut app, &ctx, "OK");
        let _ = app_frame_output(&mut app, &ctx, Vec::new(), false);
        assert_eq!(files_of(&other_dir), before, "nothing written");
        let note = app
            .project_manager
            .as_ref()
            .and_then(|pm| pm.note.clone())
            .unwrap_or_default();
        assert!(
            note.starts_with("Not saved") && note.contains("changed outside"),
            "{note}"
        );
    }

    /// The project manager's Preview shows another project's pages read-only: paging through
    /// them, dragging on the page and pressing Delete leave every file of that project, the open
    /// project and the recent list as they were (#2098).
    #[test]
    fn preview_in_the_project_manager_changes_no_file_and_not_the_open_project() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.open.as_mut().unwrap().save().unwrap();
        let open_before = app.open.as_ref().unwrap().project.clone();
        let open_files = files_of(&app.open.as_ref().unwrap().dir);
        let recent = app.prefs.recent.clone();
        let (_other_tmp, mut other) = state::tests::project();
        other.place(1, "wc.coil", Point::new(40.0, 40.0)).unwrap();
        other.add_page();
        other.save().unwrap();
        let other_dir = prefs::absolute(&other.dir).unwrap();
        let before = files_of(&other_dir);
        let project_before = state::Open::load(&other_dir).unwrap().project;
        app.project_manager = Some(Default::default());

        app.preview_project(&other_dir);
        let Some(Dialog::ProjectPreview { other: shown, ed }) = &app.dialog else {
            unreachable!("the preview is open");
        };
        assert!(shown.project.pages.len() >= 2, "a page to page to");
        assert_eq!(ed.page, 0);
        assert!(ed.held_page(&shown.project).is_some(), "the page is read-only");
        for _ in 0..3 {
            app_frame(&mut app, &ctx, Vec::new(), false);
        }
        // A drag over the page and Delete change nothing.
        let (from, to) = (egui::pos2(500.0, 420.0), egui::pos2(560.0, 470.0));
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(from)],
            vec![button(from, true)],
            vec![egui::Event::PointerMoved(to)],
            vec![button(to, false)],
            vec![egui::Event::Key {
                key: Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            app_frame(&mut app, &ctx, events, false);
        }
        click_button(&mut app, &ctx, "Next ▶");
        let Some(Dialog::ProjectPreview { other: shown, ed }) = &app.dialog else {
            unreachable!("the preview stays open");
        };
        assert_eq!(ed.page, 1, "Next shows the second page");
        assert_eq!(shown.project, project_before, "nothing changed in the preview");
        click_button(&mut app, &ctx, "Close");
        assert!(app.dialog.is_none(), "Close closes the preview");

        assert_eq!(files_of(&other_dir), before, "no file of the previewed project changed");
        assert_eq!(app.open.as_ref().unwrap().project, open_before);
        assert_eq!(files_of(&app.open.as_ref().unwrap().dir), open_files);
        assert!(!app.open.as_ref().unwrap().dirty);
        assert_eq!(app.prefs.recent, recent, "the recent list is as it was");

        // A folder that holds no project says why and opens nothing.
        app.preview_project(&other_dir.join("missing"));
        assert!(app.dialog.is_none());
        let note = app
            .project_manager
            .as_ref()
            .and_then(|pm| pm.note.clone())
            .unwrap_or_default();
        assert!(note.contains("cannot be read"), "{note}");
    }

    /// The preview holds no work of its own: closing the open project is not stopped by it,
    /// and the preview of the other project stays open. A dialog with input not applied yet
    /// is not replaced by a preview (#2098).
    #[test]
    fn preview_neither_stops_close_project_nor_replaces_a_dialog_with_work() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        let (_other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        let other_dir = prefs::absolute(&other.dir).unwrap();
        app.project_manager = Some(Default::default());

        // Project properties of the open project, with its form open: Preview keeps it.
        let dir = app.open.as_ref().unwrap().dir.clone();
        app.project_props_of(&dir);
        assert!(app.dialog_holds_work());
        app.preview_project(&other_dir);
        assert!(
            matches!(app.dialog, Some(Dialog::ProjectProps { .. })),
            "the form is kept"
        );
        let note = app
            .project_manager
            .as_ref()
            .and_then(|pm| pm.note.clone())
            .unwrap_or_default();
        assert!(note.contains("finish or close the open dialog"), "{note}");

        // With the form closed, the preview opens; closing the open project keeps it.
        app.dialog = None;
        app.preview_project(&other_dir);
        assert!(matches!(app.dialog, Some(Dialog::ProjectPreview { .. })));
        app.ask_close_project();
        assert!(app.open.is_none(), "the project closed: {}", app.ed.message);
        assert!(
            matches!(app.dialog, Some(Dialog::ProjectPreview { .. })),
            "the preview of the other project stays open"
        );
    }

    /// Close project with unsaved changes while the project preview is open asks the save
    /// question (#2118): the preview waits behind it and is shown again whatever the answer.
    /// Cancel keeps the project open, Don't save closes it unsaved, Save saves and closes it.
    #[test]
    fn close_project_with_the_preview_open_asks_and_keeps_the_preview() {
        for answer in ["Cancel", "Don't save", "Save"] {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            theme::apply(&ctx, app.prefs.theme);
            app.open.as_mut().unwrap().save().unwrap();
            let (_other_tmp, mut other) = state::tests::project();
            other.save().unwrap();
            let other_dir = prefs::absolute(&other.dir).unwrap();
            app.project_manager = Some(Default::default());
            app.preview_project(&other_dir);
            assert!(matches!(app.dialog, Some(Dialog::ProjectPreview { .. })));
            let page = app.ed.page;
            let open = app.open.as_mut().unwrap();
            open.place(page, "wc.coil", Point::new(100.0, 100.0)).unwrap();
            assert!(app.unsaved(), "{answer}: a change not saved");
            let dir = app.open.as_ref().unwrap().dir.clone();
            let symbols = |d: &Path| wc_core::store::load(d).unwrap().pages[page].symbols.len();
            let on_disk = symbols(&dir);

            app.ask_close_project();
            assert!(
                matches!(app.dialog, Some(Dialog::Unsaved(Leave::CloseProject))),
                "{answer}: the question is asked: {}",
                app.ed.message
            );
            click_button_only(&mut app, &ctx, answer);
            assert!(
                matches!(&app.dialog, Some(Dialog::ProjectPreview { other, .. }) if other.dir == other_dir),
                "{answer}: the preview is shown again in the frame of the answer"
            );
            if answer == "Cancel" {
                // The preview is back before the next frame's keys: Delete and an arrow, each in
                // its own frame, change nothing in the project behind it.
                assert!(!app.ed.selection.is_empty(), "something is selected to delete or nudge");
                let revision = app.open.as_ref().unwrap().revision();
                for key in [Key::Delete, Key::ArrowRight] {
                    let press = egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    };
                    app_frame(&mut app, &ctx, vec![press], false);
                    assert_eq!(app.open.as_ref().unwrap().revision(), revision, "{key:?} edits nothing");
                }
            }
            assert_eq!(app.open.is_some(), answer == "Cancel", "{answer}: the project is open");
            let saved = if answer == "Save" { on_disk + 1 } else { on_disk };
            assert_eq!(symbols(&dir), saved, "{answer}: what is on disk");
        }
    }

    /// Properties on the open project's own row is the open project's form.
    #[test]
    fn properties_of_the_open_project_in_the_project_manager_is_its_own_form() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        let dir = app.open.as_ref().unwrap().dir.clone();
        app.project_props_of(&dir);
        assert!(matches!(app.dialog, Some(Dialog::ProjectProps { other: None, .. })));
        // A folder that holds no project says why and opens no form.
        app.dialog = None;
        app.project_manager = Some(Default::default());
        app.project_props_of(&dir.join("missing"));
        assert!(app.dialog.is_none());
        let note = app
            .project_manager
            .as_ref()
            .and_then(|pm| pm.note.clone())
            .unwrap_or_default();
        assert!(note.contains("cannot be read"), "{note}");
    }

    /// File > Recent projects lists the start screen's recent projects and opens the one picked
    /// (#2029).
    #[test]
    fn the_recent_projects_submenu_opens_a_project() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.open.as_mut().unwrap().save().unwrap();
        let (_other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        let other_dir = prefs::absolute(&other.dir).unwrap();
        app.prefs.recent = vec![other_dir.clone()];
        let (name, problem, _) = chrome::recent_entry(&other_dir);
        assert_eq!(problem, None);
        click_button(&mut app, &ctx, "File");
        click_button(&mut app, &ctx, "Recent projects");
        click_button(&mut app, &ctx, &name);
        assert_eq!(
            app.open.as_ref().map(|o| o.dir.clone()),
            Some(other_dir),
            "the recent project is open"
        );
    }

    /// Escape closes Help, Report a problem as Cancel does: no form is opened (#1632).
    #[test]
    fn escape_cancels_the_report_a_problem_dialog() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.carry_out(Action::ReportProblem);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(matches!(app.dialog, Some(Dialog::Report { .. })), "the dialog is open");
        let escape = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        app_frame(&mut app, &ctx, vec![escape], false);
        assert!(app.dialog.is_none(), "Escape cancels");
        assert!(app.copied_text.is_none(), "no log is copied for a form");
    }

    /// Closing the window with unsaved changes asks first: Cancel keeps the window and the
    /// changes, Don't save closes without them, Save closes with them on disk (#1019).
    #[test]
    fn closing_the_window_asks_to_save_unsaved_changes() {
        use egui::ViewportCommand::{CancelClose, Close};
        let unsaved = Point::new(50.0, 60.0);
        for answer in ["Cancel", "Don't save", "Save"] {
            let (_tmp, mut app, ctx) = changed_app();
            let sent = app_frame(&mut app, &ctx, Vec::new(), true);
            assert!(sent.contains(&CancelClose), "{answer}: the close is called off");
            assert!(
                matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
                "{answer}: the person is asked"
            );
            let sent = click_button(&mut app, &ctx, answer);
            assert!(app.dialog.is_none(), "{answer}: the question is answered");
            assert_eq!(sent.contains(&Close), answer != "Cancel", "{answer}: the window closes");
            if answer != "Cancel" {
                // The close request that makes is let through, without asking again.
                let sent = app_frame(&mut app, &ctx, Vec::new(), true);
                assert!(!sent.contains(&CancelClose), "{answer}: not called off again");
                assert!(app.dialog.is_none(), "{answer}: not asked again");
            }
            let open = app.open.as_ref().unwrap();
            assert_eq!(coil_at(&app), unsaved, "{answer}: the open project keeps the change");
            assert_eq!(open.dirty, answer != "Save", "{answer}");
            let on_disk = if answer == "Save" {
                unsaved
            } else {
                Point::new(55.0, 60.0)
            };
            assert_eq!(coil_on_disk(&app), on_disk, "{answer}: what is on disk");
        }
        // Nothing unsaved: the window closes at once.
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(!sent.contains(&CancelClose));
        assert!(app.dialog.is_none());
    }

    /// The window title is sent once when it changes, not on every frame (#1544).
    #[test]
    fn the_window_title_is_sent_only_when_it_changes() {
        let titles = |sent: Vec<egui::ViewportCommand>| {
            sent.into_iter()
                .filter_map(|c| match c {
                    egui::ViewportCommand::Title(t) => Some(t),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.open.as_mut().unwrap().save().unwrap();
        let name = app.open.as_ref().unwrap().project.meta.name.clone();
        let first = titles(app_frame(&mut app, &ctx, Vec::new(), false));
        assert_eq!(
            first,
            vec![format!("{name} – WiringCraft")],
            "the first frame titles the window"
        );
        let again = titles(app_frame(&mut app, &ctx, Vec::new(), false));
        assert!(again.is_empty(), "nothing changed: not sent again, got {again:?}");
        // A real edit (the selected coil nudged left) makes the project unsaved.
        let mut dirty = titles(app_frame(
            &mut app,
            &ctx,
            vec![key(Key::ArrowLeft, Modifiers::NONE)],
            false,
        ));
        assert!(app.open.as_ref().unwrap().dirty, "the nudge is not saved yet");
        dirty.extend(titles(app_frame(&mut app, &ctx, Vec::new(), false)));
        assert_eq!(
            dirty,
            vec![format!("• {name} – WiringCraft")],
            "the unsaved marker shows"
        );
        assert!(titles(app_frame(&mut app, &ctx, Vec::new(), false)).is_empty());
    }

    /// Escape answers the unsaved-changes question as Cancel: the window stays open, the
    /// change stays in the project and nothing is written. Enter or Escape closes a message
    /// as OK (#1493).
    #[test]
    fn escape_cancels_the_unsaved_question_and_closes_a_message() {
        use egui::ViewportCommand::Close;
        let key = |key| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]
        };
        let (_tmp, mut app, ctx) = changed_app();
        app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
            "the person is asked"
        );
        // A window just opened is laid out unseen in its first frame.
        app_frame(&mut app, &ctx, Vec::new(), false);
        let mut sent = app_frame(&mut app, &ctx, key(Key::Escape), false);
        sent.extend(app_frame(&mut app, &ctx, Vec::new(), false));
        assert!(app.dialog.is_none(), "Escape answers the question");
        assert!(!sent.contains(&Close), "the window stays open");
        assert!(app.open.as_ref().unwrap().dirty, "the change is kept, unsaved");
        assert_eq!(coil_on_disk(&app), Point::new(55.0, 60.0), "nothing is written");
        for k in [Key::Enter, Key::Escape] {
            app.dialog = Some(Dialog::Message("Done.".into()));
            app_frame(&mut app, &ctx, Vec::new(), false);
            app_frame(&mut app, &ctx, key(k), false);
            assert!(app.dialog.is_none(), "{k:?} closes the message");
        }
    }

    /// A device tag typed and not entered yet when the window's close button is pressed is
    /// entered first: it counts as an unsaved change, and Save writes it (#1019).
    #[test]
    fn closing_the_window_enters_a_typed_value_first() {
        use egui::ViewportCommand::{CancelClose, Close};
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        let tag = |app: &App| {
            app.open.as_ref().unwrap().project.pages[app.ed.page].symbols[1]
                .tag
                .as_ref()
                .map(ToString::to_string)
        };
        app_frame(&mut app, &ctx, Vec::new(), false);
        ctx.memory_mut(|m| m.request_focus(field));
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(
            ctx.memory(|m| m.has_focus(field)),
            "the device tag field has the keyboard"
        );
        let typed = format!("{}7", tag(&app).unwrap());
        // The text and the close come in one frame: the field still takes the text.
        let sent = app_frame(&mut app, &ctx, vec![egui::Event::Text("7".into())], true);
        assert!(sent.contains(&CancelClose), "the close waits");
        assert_eq!(app.closing, Closing::WaitsForTyped);
        assert!(!app.open.as_ref().unwrap().dirty, "typed, not entered yet");
        let sent = app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!sent.contains(&Close));
        assert_eq!(tag(&app).as_ref(), Some(&typed), "entered");
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
            "the entered value is an unsaved change: the person is asked"
        );
        app.dialog = None;
        app.save_and_leave(Leave::Close);
        let sent = app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(sent.contains(&Close), "saved, then closed");
        let open = app.open.as_ref().unwrap();
        let saved = wc_core::store::load(&open.dir).unwrap();
        assert_eq!(
            saved.pages[app.ed.page].symbols[1]
                .tag
                .as_ref()
                .map(ToString::to_string),
            Some(typed)
        );

        // A field with the keyboard and nothing typed: the close waits a frame, then goes on.
        let (_tmp, mut app, ctx) = self::app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        app_frame(&mut app, &ctx, Vec::new(), false);
        ctx.memory_mut(|m| m.request_focus(field));
        app_frame(&mut app, &ctx, Vec::new(), false);
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(sent.contains(&CancelClose));
        let sent = app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(sent.contains(&Close), "nothing unsaved: it closes");
        assert!(app.dialog.is_none());
    }

    /// Opening another project with unsaved changes asks first: Cancel keeps the open project
    /// and its changes, Don't save opens the other without saving, Save saves, then opens it
    /// (#1019).
    #[test]
    fn opening_another_project_asks_to_save_unsaved_changes() {
        for answer in ["Cancel", "Don't save", "Save"] {
            let (tmp, mut app, ctx) = changed_app();
            let first = app.open.as_ref().unwrap().dir.clone();
            let page = app.ed.page;
            let other = tmp.path().join("other");
            wc_core::store::create(&other, "Other").unwrap();
            let mut prefs = Prefs::default();
            app.open_dir(&other, &mut prefs);
            assert_eq!(app.open.as_ref().unwrap().dir, first, "{answer}: not replaced yet");
            assert!(
                matches!(&app.dialog, Some(Dialog::Unsaved(Leave::Open(asked))) if *asked == other),
                "{answer}: the person is asked"
            );
            click_button(&mut app, &ctx, answer);
            let open = app.open.as_ref().unwrap();
            let opened = answer != "Cancel";
            assert_eq!(open.dir != first, opened, "{answer}: the other project is open");
            if !opened {
                assert!(open.dirty, "Cancel keeps the changes");
            }
            let saved = wc_core::store::load(&first).unwrap();
            let on_disk = saved.pages[page].symbols[1].at;
            let expected = if answer == "Save" {
                Point::new(50.0, 60.0)
            } else {
                Point::new(55.0, 60.0)
            };
            assert_eq!(on_disk, expected, "{answer}: what is on disk");
        }
    }

    /// Ctrl+O typed in a field with a value not entered yet waits a frame like Ctrl+S, so the
    /// value is in the project when Open asks about unsaved changes (#1019).
    #[test]
    fn ctrl_o_enters_a_typed_value_first() {
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        app_frame(&mut app, &ctx, Vec::new(), false);
        ctx.memory_mut(|m| m.request_focus(field));
        app_frame(&mut app, &ctx, Vec::new(), false);
        let open_key = egui::Event::Key {
            key: Key::O,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        let mut frame = eframe::Frame::_new_kittest();
        let raw = egui::RawInput {
            events: vec![egui::Event::Text("7".into()), open_key],
            modifiers: Modifiers::COMMAND,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| eframe::App::update(&mut app, ctx, &mut frame));
        assert_eq!(app.after_typed, [Action::Open], "Open waits a frame");
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(matches!(app.pending, Some(Pending::Open)), "then asks for the folder");
        assert!(app.open.as_ref().unwrap().dirty, "with the typed value entered");
        PICKED_OPEN.set(Some(Picked::Cancelled));
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(PICKED_OPEN.take().is_none(), "the Open file dialog was shown");
        assert!(app.pending.is_none(), "and cancelled");
    }

    /// The assistant's open_project while a field has a value typed and not entered yet is
    /// refused once: the field gives up the keyboard in the next frame, the value is entered,
    /// and asked again the assistant's open asks about the unsaved change (#1091).
    #[test]
    fn the_assistant_open_enters_a_typed_value_first() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        let first = app.open.as_ref().unwrap().dir.clone();
        let other = tmp.path().join("other");
        wc_core::store::create(&other, "Other").unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        let tag = |app: &App| {
            app.open.as_ref().unwrap().project.pages[app.ed.page].symbols[1]
                .tag
                .as_ref()
                .map(ToString::to_string)
        };
        app_frame(&mut app, &ctx, Vec::new(), false);
        ctx.memory_mut(|m| m.request_focus(field));
        app_frame(&mut app, &ctx, Vec::new(), false);
        let typed = format!("{}7", tag(&app).unwrap());
        app_frame(&mut app, &ctx, vec![egui::Event::Text("7".into())], false);
        assert!(ctx.memory(|m| m.has_focus(field)), "the field still has the keyboard");
        assert!(!app.open.as_ref().unwrap().dirty, "typed, not entered yet");
        let path = serde_json::json!({ "path": other.display().to_string() });
        let r = app.agent_tool("open_project", &path);
        assert!(
            matches!(&r, Err(e) if e.contains("typed in a field")),
            "refused for the typed value: {r:?}"
        );
        assert_eq!(app.open.as_ref().unwrap().dir, first, "not replaced");
        assert!(!app.fetch_may_open(), "a fetched base project waits for the value too");
        app_frame(&mut app, &ctx, Vec::new(), false);
        // The frame the field gives up the keyboard: the tools run before the panels enter the
        // value, so an open asked again in it (through the assistant's poll) is refused too.
        assert!(
            app.assistant.typed_field,
            "an open in the frame the value is entered still waits"
        );
        assert_eq!(tag(&app).as_ref(), Some(&typed), "entered");
        assert!(app.open.as_ref().unwrap().dirty, "an unsaved change now");
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!app.assistant.typed_field, "no field has the keyboard now");
        let r = app.agent_tool("open_project", &path);
        assert!(matches!(&r, Ok(m) if m.contains("unsaved changes")), "{r:?}");
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Open(_)))));
        assert_eq!(app.open.as_ref().unwrap().dir, first, "still not replaced");

        // With the keyboard in the assistant's own message box the open goes ahead.
        let (tmp, mut app, ctx) = self::app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        let other = tmp.path().join("other");
        wc_core::store::create(&other, "Other").unwrap();
        theme::install_fonts(&ctx);
        app.prefs.show_assistant = true;
        app_frame(&mut app, &ctx, Vec::new(), false);
        let Some(input) = app.assistant.input_id else {
            unreachable!("the assistant panel shows its message box")
        };
        ctx.memory_mut(|m| m.request_focus(input));
        app_frame(&mut app, &ctx, Vec::new(), false);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(ctx.memory(|m| m.has_focus(input)), "the message box has the keyboard");
        assert!(!app.assistant.typed_field, "not a field with a typed value");
        let path = serde_json::json!({ "path": other.display().to_string() });
        assert!(app.agent_tool("open_project", &path).is_ok());
        assert_eq!(app.open.as_ref().unwrap().dir, other);
    }

    /// A session join that would replace the open project waits while a save waits for a
    /// typed value, also when something syncs the session before the panels have entered it
    /// (an assistant's Undo does): the typed value is saved in the project it was typed in,
    /// then the joined copy opens (#932).
    #[test]
    fn a_session_join_waits_while_a_save_waits_for_a_typed_value() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        let mut frame_with = |app: &mut App, events: Vec<egui::Event>, modifiers: Modifiers| {
            let raw = egui::RawInput {
                events,
                modifiers,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame));
        };
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        ctx.memory_mut(|m| m.request_focus(field));
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        assert!(
            ctx.memory(|m| m.has_focus(field)),
            "the device tag field has the keyboard"
        );
        let first = app.open.as_ref().unwrap().dir.clone();
        let page = app.ed.page;
        let before = app.open.as_ref().unwrap().project.pages[page].symbols[1]
            .tag
            .as_ref()
            .map(ToString::to_string)
            .unwrap();
        let typed = format!("{before}7");
        // A host has let this window in: the joined copy opens at the next sync that may.
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        let save = egui::Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        frame_with(&mut app, vec![egui::Event::Text("7".into()), save], Modifiers::COMMAND);
        assert_eq!(app.after_typed, [Action::Save], "the save waits a frame");
        assert_eq!(app.open.as_ref().unwrap().dir, first, "not joined in the Ctrl+S frame");
        // A sync before the panels of the next frame, as an assistant's Undo makes.
        app.sync_session_now(false);
        assert_eq!(app.open.as_ref().unwrap().dir, first, "the join waits for the save");
        frame_with(&mut app, Vec::new(), Modifiers::NONE);
        assert!(app.after_typed.is_empty(), "the save ran");
        let saved = wc_core::store::load(&first).unwrap();
        assert!(
            saved.pages[page]
                .symbols
                .iter()
                .any(|s| s.tag.as_ref().is_some_and(|t| t.to_string() == typed)),
            "the typed tag is saved in the project it was typed in"
        );
        assert_ne!(app.open.as_ref().unwrap().dir, first, "then the joined copy opened");
    }

    /// A session join waits while an assistant's open waits for a typed value: the value is
    /// entered in the project it was typed in before the joined copy can open (#1091).
    #[test]
    fn a_session_join_waits_while_an_assistant_open_waits_for_a_typed_value() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        app_frame(&mut app, &ctx, Vec::new(), false);
        ctx.memory_mut(|m| m.request_focus(field));
        app_frame(&mut app, &ctx, Vec::new(), false);
        let first = app.open.as_ref().unwrap().dir.clone();
        let page = app.ed.page;
        let before = app.open.as_ref().unwrap().project.pages[page].symbols[1]
            .tag
            .as_ref()
            .map(ToString::to_string);
        let typed = format!("{}7", before.unwrap());
        app_frame(&mut app, &ctx, vec![egui::Event::Text("7".into())], false);
        let other = tmp.path().join("other");
        wc_core::store::create(&other, "Other").unwrap();
        let path = serde_json::json!({ "path": other.display().to_string() });
        assert!(app.agent_tool("open_project", &path).is_err(), "the open waits");
        // A host has let this window in: the joined copy opens at the next sync that may.
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        app.sync_session_now(false);
        assert_eq!(
            app.open.as_ref().unwrap().dir,
            first,
            "the join waits for the typed value"
        );
        // The panels enter the value, then the frame's sync lets the join in: the joined copy
        // replaces the project only after its unsaved work, the typed value, is saved.
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!app.assistant.enter_typed, "the wait is over once the value is entered");
        assert_ne!(app.open.as_ref().unwrap().dir, first, "then the joined copy opened");
        let saved = wc_core::store::load(&first).unwrap();
        assert_eq!(
            saved.pages[page].symbols[1].tag.as_ref().map(ToString::to_string),
            Some(typed),
            "the typed tag is saved in the project it was typed in"
        );
    }

    /// A black box form changed and not applied is applied by Ctrl+S: the project read back
    /// from disk has the new point name (#932).
    #[test]
    fn ctrl_s_saves_a_black_box_form_not_applied() {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let page = app.ed.page;
        let pins = [BoxPin {
            name: "1".into(),
            side: BoxSide::Left,
            offset: 5.0,
        }];
        let open = app.open.as_mut().unwrap();
        let id = open
            .add_black_box(page, Point::new(120.0, 40.0), Point::new(140.0, 50.0), &pins, None)
            .unwrap();
        app.ed.select_only(Selection::Symbol(id.clone()));
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            eframe::App::update(&mut app, ctx, &mut frame)
        });
        let form = panels::black_box_form_mut(&mut app.panels).unwrap();
        form.rows[0].name = "A".into();
        let save = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            modifiers: Modifiers::COMMAND,
            ..Default::default()
        };
        let _ = ctx.run(save, |ctx| eframe::App::update(&mut app, ctx, &mut frame));
        let open = app.open.as_ref().unwrap();
        assert!(!open.dirty, "saved");
        let back = state::Open::load(&open.dir).unwrap();
        let symbol = back.project.pages[page].symbol(&id).unwrap().symbol.clone();
        let names: Vec<&str> = back.symbols[&symbol].pins.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["A"], "the saved box has the point name typed in the form");
    }

    /// Save in the unsaved-changes question with a black box form whose change is refused
    /// (two points with one name): the project is saved, but the window stays open and the
    /// form keeps the change and its reason (#1019).
    #[test]
    fn save_and_close_stays_open_when_the_black_box_form_is_refused() {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let page = app.ed.page;
        let pin = |name: &str, offset| BoxPin {
            name: name.into(),
            side: BoxSide::Left,
            offset,
        };
        let open = app.open.as_mut().unwrap();
        let id = open
            .add_black_box(
                page,
                Point::new(120.0, 40.0),
                Point::new(140.0, 60.0),
                &[pin("1", 5.0), pin("2", 10.0)],
                None,
            )
            .unwrap();
        app.ed.select_only(Selection::Symbol(id));
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app_frame(&mut app, &ctx, Vec::new(), false);
        let form = panels::black_box_form_mut(&mut app.panels).unwrap();
        form.rows[1].name = "1".into();
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(sent.contains(&egui::ViewportCommand::CancelClose));
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))));
        app.dialog = None;
        app.save_and_leave(Leave::Close);
        assert!(!app.open.as_ref().unwrap().dirty, "the project itself was saved");
        assert!(
            panels::black_box_draft_refused(&app.panels, &app.ed),
            "the form keeps the change"
        );
        assert!(app.ed.message.contains("not changed"), "{}", app.ed.message);
        let sent = app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!sent.contains(&egui::ViewportCommand::Close), "the window stays open");
        // The project is saved, but the refused change is not in it: a second close, or an
        // Open, asks again instead of dropping it.
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(sent.contains(&egui::ViewportCommand::CancelClose));
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))));
        app.dialog = None;
        let other = _tmp.path().join("other");
        wc_core::store::create(&other, "Other").unwrap();
        let mut prefs = std::mem::take(&mut app.prefs);
        app.open_dir(&other, &mut prefs);
        app.prefs = prefs;
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Open(_)))));
        assert_ne!(app.open.as_ref().unwrap().dir, other, "not opened before the answer");
    }

    /// A saved project with a black box selected, whose form has a point renamed from 1 to A
    /// and not applied: nothing else is unsaved.
    fn black_box_draft_app() -> (tempfile::TempDir, App, egui::Context, String) {
        use wc_core::{BoxPin, BoxSide};
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let page = app.ed.page;
        let pins = [BoxPin {
            name: "1".into(),
            side: BoxSide::Left,
            offset: 5.0,
        }];
        let open = app.open.as_mut().unwrap();
        let id = open
            .add_black_box(page, Point::new(120.0, 40.0), Point::new(140.0, 50.0), &pins, None)
            .unwrap();
        open.save().unwrap();
        app.ed.select_only(Selection::Symbol(id.clone()));
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app_frame(&mut app, &ctx, Vec::new(), false);
        panels::black_box_form_mut(&mut app.panels).unwrap().rows[0].name = "A".into();
        assert!(!app.open.as_ref().unwrap().dirty, "only the form holds the change");
        (tmp, app, ctx, id)
    }

    /// The point names of the black box `id` in the project saved in `dir`.
    fn box_points_on_disk(dir: &Path, page: usize, id: &str) -> Vec<String> {
        let back = state::Open::load(dir).unwrap();
        let symbol = back.project.pages[page].symbol(id).unwrap().symbol.clone();
        back.symbols[&symbol].pins.iter().map(|p| p.name.clone()).collect()
    }

    /// A black box form changed and not applied counts as an unsaved change when the window is
    /// closed: the person is asked; Cancel keeps the form's change, Don't save closes without
    /// it, Save applies it and closes with it on disk (#1024).
    #[test]
    fn closing_the_window_asks_about_a_black_box_form_not_applied() {
        use egui::ViewportCommand::{CancelClose, Close};
        for answer in ["Cancel", "Don't save", "Save"] {
            let (_tmp, mut app, ctx, id) = black_box_draft_app();
            let sent = app_frame(&mut app, &ctx, Vec::new(), true);
            assert!(sent.contains(&CancelClose), "{answer}: the close is called off");
            assert!(
                matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
                "{answer}: the person is asked"
            );
            let sent = click_button(&mut app, &ctx, answer);
            assert!(app.dialog.is_none(), "{answer}: the question is answered");
            assert_eq!(sent.contains(&Close), answer != "Cancel", "{answer}: the window closes");
            if answer == "Cancel" {
                let form = panels::black_box_form_mut(&mut app.panels).unwrap();
                assert_eq!(form.rows[0].name, "A", "Cancel keeps the form's change");
            }
            let dir = app.open.as_ref().unwrap().dir.clone();
            let on_disk = if answer == "Save" { "A" } else { "1" };
            assert_eq!(
                box_points_on_disk(&dir, app.ed.page, &id),
                [on_disk],
                "{answer}: what is on disk"
            );
        }
    }

    /// Opening another project with a black box form changed and not applied asks first:
    /// Cancel keeps the form's change, Don't save opens the other project without it, Save
    /// applies it, saves, then opens the other one. A change the form refuses keeps the project
    /// open (#1024).
    #[test]
    fn opening_another_project_asks_about_a_black_box_form_not_applied() {
        for answer in ["Cancel", "Don't save", "Save", "Save refused"] {
            let (tmp, mut app, ctx, id) = black_box_draft_app();
            let first = app.open.as_ref().unwrap().dir.clone();
            let page = app.ed.page;
            if answer == "Save refused" {
                // A point with no name is refused.
                panels::black_box_form_mut(&mut app.panels).unwrap().rows[0].name = String::new();
            }
            let other = tmp.path().join("other");
            wc_core::store::create(&other, "Other").unwrap();
            let mut prefs = Prefs::default();
            app.open_dir(&other, &mut prefs);
            assert_eq!(app.open.as_ref().unwrap().dir, first, "{answer}: not replaced yet");
            assert!(
                matches!(&app.dialog, Some(Dialog::Unsaved(Leave::Open(asked))) if *asked == other),
                "{answer}: the person is asked"
            );
            click_button(&mut app, &ctx, answer.trim_end_matches(" refused"));
            let opened = matches!(answer, "Don't save" | "Save");
            assert_eq!(
                app.open.as_ref().unwrap().dir != first,
                opened,
                "{answer}: the other project is open"
            );
            if !opened {
                assert!(
                    panels::black_box_form_mut(&mut app.panels).is_some_and(|f| f.rows[0].name != "1"),
                    "{answer}: the form keeps its change"
                );
            }
            if answer == "Save refused" {
                assert!(app.ed.message.contains("not changed"), "{}", app.ed.message);
            }
            let on_disk = if answer == "Save" { "A" } else { "1" };
            assert_eq!(
                box_points_on_disk(&first, page, &id),
                [on_disk],
                "{answer}: what is on disk"
            );
        }
    }

    /// File > New while a black box form holds a change not applied: the unsaved changes are
    /// asked about first. What is told about the new project (its first version not recorded,
    /// the starter library not added and how to add it) shows once the answer opens it; when
    /// nothing opens (Cancel, a refused save) it is dropped (#1978).
    #[test]
    fn what_is_told_about_a_new_project_waits_for_the_unsaved_changes_question() {
        for answer in ["Save", "Don't save", "Cancel", "Save refused"] {
            let (tmp, mut app, ctx, _id) = black_box_draft_app();
            let first = app.open.as_ref().unwrap().dir.clone();
            if answer == "Save refused" {
                // A point with no name is refused.
                panels::black_box_form_mut(&mut app.panels).unwrap().rows[0].name = String::new();
            }
            let dir = tmp.path().join("New");
            wc_core::store::create(&dir, "New").unwrap();
            // A `.git` git cannot use: the first version is not recorded.
            std::fs::write(dir.join(".git"), "not a repository").unwrap();
            STARTER_REFUSED.with(|r| r.set(Some("the disk is full")));
            app.finish_new_project(&dir, true);
            STARTER_REFUSED.with(|r| r.set(None));
            assert!(
                matches!(&app.dialog, Some(Dialog::Unsaved(Leave::Open(asked))) if *asked == dir),
                "{answer}: the unsaved changes are asked about first"
            );
            assert_eq!(app.open.as_ref().unwrap().dir, first, "{answer}: not open yet");
            click_button(&mut app, &ctx, answer.trim_end_matches(" refused"));
            if matches!(answer, "Cancel" | "Save refused") {
                assert_eq!(app.open.as_ref().unwrap().dir, first, "{answer}: nothing opens");
                assert!(app.after_open.is_none(), "{answer}: nothing waits any more");
                assert!(
                    !matches!(&app.dialog, Some(Dialog::Message(m)) if m.contains("could not be recorded")),
                    "{answer}: not told about a project that did not open"
                );
                continue;
            }
            assert_eq!(app.open.as_ref().unwrap().dir, dir, "{answer}: the new project is open");
            let Some(Dialog::Message(m)) = &app.dialog else {
                unreachable!("{answer}: nothing told, the status line says {:?}", app.ed.message)
            };
            assert!(m.contains("first version could not be recorded"), "{answer}: {m}");
            assert!(m.contains("invalid gitfile format"), "{answer}: git's reason: {m}");
            assert!(m.contains("starter symbol library could not be added"), "{answer}: {m}");
            assert!(m.contains("the disk is full"), "{answer}: the reason: {m}");
            assert!(
                m.contains("lib add starter folder"),
                "{answer}: how to add it by hand: {m}"
            );
            assert!(app.after_open.is_none(), "{answer}: told once");
        }
    }

    /// What waits for a new project is not told when another project is opened instead.
    #[test]
    fn what_waits_for_a_new_project_is_not_told_for_another_one() {
        let (tmp, mut app, ctx, _id) = black_box_draft_app();
        let dir = tmp.path().join("New");
        wc_core::store::create(&dir, "New").unwrap();
        STARTER_REFUSED.with(|r| r.set(Some("the disk is full")));
        app.finish_new_project(&dir, true);
        STARTER_REFUSED.with(|r| r.set(None));
        assert!(app.after_open.is_some(), "the starter library's problem waits");
        // Asked to open another project in its place: that question replaces the first one.
        let other = tmp.path().join("other");
        wc_core::store::create(&other, "Other").unwrap();
        let mut prefs = std::mem::take(&mut app.prefs);
        app.open_dir(&other, &mut prefs);
        app.prefs = prefs;
        assert!(app.after_open.is_none(), "dropped for the other project");
        click_button(&mut app, &ctx, "Don't save");
        assert_eq!(app.open.as_ref().unwrap().dir, other);
        assert!(app.dialog.is_none(), "nothing told: {:?}", app.dialog.is_some());
    }

    /// While the unsaved-changes question is open, a session join does not come in: it would
    /// save the changes the question asks about, and drop the question (#1019).
    #[test]
    fn a_session_join_waits_while_the_unsaved_changes_question_is_open() {
        let (tmp, mut app, ctx) = changed_app();
        let first = app.open.as_ref().unwrap().dir.clone();
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(sent.contains(&egui::ViewportCommand::CancelClose));
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))));
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        app_frame(&mut app, &ctx, Vec::new(), false);
        let open = app.open.as_ref().unwrap();
        assert_eq!(open.dir, first, "not joined while the question is open");
        assert!(open.dirty, "nothing was saved");
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
            "the question stays"
        );
    }

    /// An assistant's Undo syncs the session directly; it does not join a guest's copy while
    /// the unsaved-changes question is open either (#1019).
    #[test]
    fn an_assistant_sync_waits_while_the_unsaved_changes_question_is_open() {
        let (tmp, mut app, ctx) = changed_app();
        let first = app.open.as_ref().unwrap().dir.clone();
        app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))));
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        app.sync_session_now(false);
        let open = app.open.as_ref().unwrap();
        assert_eq!(open.dir, first, "not joined while the question is open");
        assert!(open.dirty, "nothing was saved");
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))),
            "the question stays"
        );
    }

    /// After Don't save the window is closing: a session join approved meanwhile does not save
    /// the changes the person chose to drop (#1019).
    #[test]
    fn a_session_join_does_not_save_after_dont_save() {
        let (tmp, mut app, ctx) = changed_app();
        let first = app.open.as_ref().unwrap().dir.clone();
        app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))));
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        app.dialog = None;
        app.leave(Leave::Close);
        app.sync_session_now(false);
        assert_eq!(app.open.as_ref().unwrap().dir, first, "not joined while closing");
        assert_eq!(
            coil_on_disk(&app),
            Point::new(55.0, 60.0),
            "the dropped change is not saved"
        );
    }

    /// An Open whose file dialog has not been shown yet keeps a join from saving and replacing
    /// the project it will ask about (#1019).
    #[test]
    fn a_session_join_waits_while_an_open_is_pending() {
        let (tmp, mut app, _ctx) = changed_app();
        let first = app.open.as_ref().unwrap().dir.clone();
        app.run(Action::Open);
        assert!(matches!(app.pending, Some(Pending::Open)));
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        app.sync_session_now(false);
        let open = app.open.as_ref().unwrap();
        assert_eq!(open.dir, first, "not joined while the Open waits");
        assert!(open.dirty, "nothing was saved without asking");
    }

    /// File > Print, Page setup and Print setup open their dialogs, and a print hands the PDF
    /// of the chosen pages, on the chosen sheet, to the print command (#2075).
    #[test]
    fn print_page_setup_and_print_setup_open_their_dialogs_and_print_hands_over_a_pdf() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        let enabled = |app: &App, a: Action| {
            use chrome::Status;
            StatusView {
                open: app.open.as_ref(),
                ed: &app.ed,
                prefs: &app.prefs,
                clipboard: &app.clipboard,
                sharing: false,
                share_undo: false,
                share_redo: false,
                show_layers: false,
                symbol_editor: None,
            }
            .enabled(a)
        };
        for (a, open) in [
            (Action::Print, true),
            (Action::PageSetup, false),
            (Action::PrintSetup, false),
        ] {
            assert!(enabled(&app, a), "{a:?}");
            app.run(a);
            assert!(
                match a {
                    Action::Print => matches!(app.dialog, Some(Dialog::Print { current: false })),
                    Action::PageSetup => matches!(app.dialog, Some(Dialog::PageSetup(s)) if s == app.prefs.page_setup),
                    _ => matches!(app.dialog, Some(Dialog::PrintSetup { .. })),
                },
                "{a:?}"
            );
            app_frame(&mut app, &ctx, Vec::new(), false);
            assert!(app.dialog.is_some(), "{a:?} draws");
            app.dialog = None;
            // Print needs a project; the two setups do not.
            let kept = app.open.take();
            assert_eq!(enabled(&app, a), !open, "{a:?} without a project");
            app.open = kept;
        }
        // The page shown, on A4 portrait fitted, to a named printer: the command gets the PDF.
        let setup = print::PageSetup {
            sheet: print::Sheet::A4,
            orientation: print::Orientation::Portrait,
            ..print::PageSetup::default()
        };
        let printer = print::PrintSetup {
            printer: "Office".into(),
        };
        let Some(open) = app.open.as_ref() else {
            unreachable!("the test app has a project")
        };
        let shown = open.project.pages.get(app.ed.page).map(|p| p.id.clone());
        let mut sent = None;
        let m = print_pdf(open, shown, &setup, &printer, |cmd| {
            sent = Some(
                cmd.get_args()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
            );
            Ok(())
        });
        assert!(
            m.starts_with("Sent 1 pages to printer Office (A4 portrait, fitted)."),
            "{m}"
        );
        let args = sent.unwrap_or_default();
        let file = if cfg!(windows) {
            let script = args.last().cloned().unwrap_or_default();
            assert!(script.contains("PrintTo") && script.contains("Office"), "{script}");
            script
                .split('\'')
                .nth(1)
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
        } else {
            assert_eq!(args.get(..2), Some(&["-d".to_owned(), "Office".to_owned()][..]));
            assert!(args.contains(&"media=A4".to_owned()), "{args:?}");
            args.last().map(std::path::PathBuf::from).unwrap_or_default()
        };
        let pdf = std::fs::read(&file).unwrap_or_default();
        let _ = std::fs::remove_file(&file);
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(text.matches("/Type /Page ").count(), 1, "only the page shown");
        assert!(text.contains("/MediaBox [0 0 595.28 841.89]"), "on A4 portrait");
        // All pages and the reports, as drawn, and a printer that refuses: said, PDF kept.
        let m = print_pdf(
            open,
            None,
            &print::PageSetup::default(),
            &print::PrintSetup::default(),
            |_| Err("lp: no default destination".into()),
        );
        assert!(m.starts_with("Print failed: lp: no default destination"), "{m}");
        if let Some(kept) = m.split("The PDF is kept at ").nth(1) {
            let kept = kept.trim_end_matches('.');
            assert!(std::path::Path::new(kept).exists(), "{kept}");
            let _ = std::fs::remove_file(kept);
        } else {
            unreachable!("no kept file named: {m}")
        }
    }

    /// File > Print and Print setup wait on the system off the window thread (#2128): while
    /// a stand-in command blocks, frames keep drawing and say "Printing…" or "Looking for
    /// printers…"; once it ends, its answer is shown.
    #[test]
    fn print_and_printer_lookup_keep_the_window_drawing() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        let (release, wait) = std::sync::mpsc::channel::<()>();
        app.print_with(false, move |_| {
            let _ = wait.recv();
            Err("printer offline".into())
        });
        assert!(matches!(app.dialog, Some(Dialog::Printing)));
        for _ in 0..2 {
            app_frame(&mut app, &ctx, Vec::new(), false);
        }
        assert!(
            painted(&mut app, &ctx, "Printing…"),
            "the frame drew while the command blocks"
        );
        assert!(app.printing.is_some() && matches!(app.dialog, Some(Dialog::Printing)));
        // A second print while the first one waits is refused, the first one kept.
        app.print_with(false, |_| Ok(()));
        assert!(matches!(&app.dialog, Some(Dialog::Message(m)) if m.starts_with("Not printed")));
        app.dialog = Some(Dialog::Printing);
        assert!(release.send(()).is_ok());
        let ended = (0..500).any(|_| {
            app_frame(&mut app, &ctx, Vec::new(), false);
            let ended = !matches!(app.dialog, Some(Dialog::Printing));
            if !ended {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            ended
        });
        assert!(ended && app.printing.is_none(), "the answer came in");
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("the print's answer is shown")
        };
        assert!(m.starts_with("Print failed: printer offline"), "{m}");
        if let Some(kept) = m.split("The PDF is kept at ").nth(1) {
            let _ = std::fs::remove_file(kept.trim_end_matches('.'));
        }

        // Print setup opens at once and fills its list when the system answers.
        let (release, wait) = std::sync::mpsc::channel::<()>();
        app.open_print_setup(move || {
            let _ = wait.recv();
            Ok(vec!["Office".to_owned(), "Plotter".to_owned()])
        });
        for _ in 0..2 {
            app_frame(&mut app, &ctx, Vec::new(), false);
        }
        assert!(
            painted(&mut app, &ctx, "Looking for printers…"),
            "the frame drew while the lookup blocks"
        );
        assert!(matches!(app.dialog, Some(Dialog::PrintSetup { looking: true, .. })));
        assert!(release.send(()).is_ok());
        let answered = (0..500).any(|_| {
            app_frame(&mut app, &ctx, Vec::new(), false);
            let done = app.printer_lookup.is_none();
            if !done {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            done
        });
        assert!(answered, "the lookup answered");
        let Some(Dialog::PrintSetup {
            found, error, looking, ..
        }) = app.dialog.as_ref()
        else {
            unreachable!("Print setup stays open")
        };
        assert_eq!(
            (found.as_slice(), error, *looking),
            (&["Office".to_owned(), "Plotter".to_owned()][..], &None, false)
        );
        assert!(painted(&mut app, &ctx, "Plotter"), "the printers are offered");

        // Reopening Print setup while a lookup stalls keeps that lookup: no second worker.
        let (release, wait) = std::sync::mpsc::channel::<()>();
        app.open_print_setup(move || {
            let _ = wait.recv();
            Ok(vec!["Stalled".to_owned()])
        });
        app.dialog = None;
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = started.clone();
        app.open_print_setup(move || {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(Vec::new())
        });
        assert!(release.send(()).is_ok());
        let answered = (0..500).any(|_| {
            app_frame(&mut app, &ctx, Vec::new(), false);
            let done = app.printer_lookup.is_none();
            if !done {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            done
        });
        assert!(answered, "the first lookup answered the reopened dialog");
        assert!(
            !started.load(std::sync::atomic::Ordering::SeqCst),
            "no second lookup ran"
        );
        assert!(matches!(
            app.dialog.as_ref(),
            Some(Dialog::PrintSetup { found, looking: false, .. }) if found == &["Stalled".to_owned()]
        ));

        // "Printing…" holds no work: the question about unsaved changes takes its place.
        app.dialog = Some(Dialog::Printing);
        app.ask_unsaved(Leave::Close);
        assert!(matches!(app.dialog, Some(Dialog::Unsaved(Leave::Close))));
    }

    /// View > Snap turns snapping off and on, and View > Parameters keeps the snap step and
    /// grid spacing it can use, which the canvas then draws and snaps with (#2030).
    #[test]
    fn snap_toggle_and_parameters_reach_the_canvas() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        assert!(app.prefs.snap_on);
        app.run(Action::ToggleSnap);
        assert!(!app.prefs.snap_on);
        assert_eq!(app.prefs.snap_step(), 0.0);
        app.run(Action::ToggleSnap);
        assert!(app.prefs.snap_on);
        app.run(Action::Parameters);
        assert!(matches!(app.dialog, Some(Dialog::Parameters { .. })));
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(
            matches!(app.dialog, Some(Dialog::Parameters { .. })),
            "the dialog draws"
        );
        app.dialog = None;
        app.set_parameters(1.0, 10.0);
        assert_eq!((app.prefs.snap, app.prefs.grid), (1.0, 10.0));
        app.set_parameters(0.0, 1e9);
        assert_eq!(
            (app.prefs.snap, app.prefs.grid),
            (1.0, 10.0),
            "unusable values are not taken"
        );
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert_eq!(app.ed.grid_step, 10.0, "the canvas draws the grid set");
    }

    /// The View actions' keys: Z zoom to area, P pan, F3 object snap, F7 grid, F8 orthomode,
    /// F9 snap and Ctrl+G go to page (#2069).
    #[test]
    fn the_view_actions_have_keys() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        let press = |app: &mut App, key: Key, modifiers: Modifiers| {
            let e = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            app_frame(app, &ctx, vec![e], false);
        };
        let none = Modifiers::NONE;
        press(&mut app, Key::Z, none);
        assert_eq!(app.ed.view_tool, Some(canvas::ViewTool::ZoomArea));
        press(&mut app, Key::P, none);
        assert_eq!(app.ed.view_tool, Some(canvas::ViewTool::Pan));
        let before = (app.prefs.osnap, app.prefs.show_grid, app.prefs.ortho, app.prefs.snap_on);
        for k in [Key::F3, Key::F7, Key::F8, Key::F9] {
            press(&mut app, k, none);
        }
        assert_eq!(
            (app.prefs.osnap, app.prefs.show_grid, app.prefs.ortho, app.prefs.snap_on),
            (!before.0, !before.1, !before.2, !before.3),
            "each key turns its option over"
        );
        press(&mut app, Key::G, Modifiers::COMMAND);
        assert!(matches!(app.dialog, Some(Dialog::GoToPage { .. })));
        assert_eq!(app.prefs.show_grid, !before.1, "Ctrl+G does not turn the grid over");
        for (k, a) in [
            ("Z", Action::ZoomArea),
            ("P", Action::PanTool),
            ("F3", Action::ToggleObjectSnap),
            ("F8", Action::ToggleOrtho),
            ("F9", Action::ToggleSnap),
            ("Ctrl+G", Action::GoToPage),
        ] {
            assert_eq!(a.info().shortcut, k, "the menus show the key of {a:?}");
        }
        // With the symbol editor open, Z and P leave the schematic behind it alone: the tool
        // would stay on unseen after the editor closes.
        app.dialog = None;
        app.ed.view_tool = None;
        let mut editor = symbol_editor::SymbolEditor::new(Vec::new());
        editor.owner = app.open.as_ref().map(|o| o.dir.clone());
        app.symbol_editor = Some(editor);
        press(&mut app, Key::Z, none);
        press(&mut app, Key::P, none);
        assert!(app.symbol_editor.is_some(), "the editor is still open");
        assert_eq!(app.ed.view_tool, None);
    }

    /// View > Parameters shows a valid snap step below the field's old lower end (0.1) as it is,
    /// so OK keeps it when only something else changed (#2069).
    #[test]
    fn parameters_keep_a_small_valid_snap_step() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.prefs.snap = 0.05;
        assert!(prefs::valid_snap(0.05));
        app.run(Action::Parameters);
        app_frame(&mut app, &ctx, Vec::new(), false);
        app_frame(&mut app, &ctx, Vec::new(), false);
        let Some(Dialog::Parameters { snap, grid, .. }) = app.dialog.as_ref() else {
            unreachable!("the Parameters dialog stays open")
        };
        let (snap, grid) = (*snap, *grid);
        assert_eq!(snap, 0.05, "the dialog shows the step as it is");
        app.dialog = None;
        app.set_parameters(snap, grid);
        assert_eq!(app.prefs.snap, 0.05, "OK keeps it");
    }

    /// View > Orthomode turns on and off, is kept in the preferences and reaches the canvas
    /// (#2030).
    #[test]
    fn orthomode_toggle_reaches_the_canvas() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        assert!(!app.prefs.ortho && !app.ed.ortho);
        app.run(Action::ToggleOrtho);
        assert!(app.prefs.ortho);
        assert!(app.ed.message.contains("Orthomode is on"), "{}", app.ed.message);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(app.ed.ortho, "the canvas draws in orthomode");
        let kept = prefs::Prefs::parse(&toml::to_string_pretty(&app.prefs).unwrap_or_default());
        assert!(kept.ortho, "kept in the preferences");
        app.run(Action::ToggleOrtho);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!app.prefs.ortho && !app.ed.ortho);
    }

    /// View > Object snap turns on and off, its kinds come from the preferences (set in View >
    /// Parameters) and both reach the canvas (#2030).
    #[test]
    fn object_snap_toggle_and_kinds_reach_the_canvas() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        assert!(app.prefs.osnap);
        app.run(Action::ToggleObjectSnap);
        assert!(!app.prefs.osnap);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!app.ed.object_snap.on, "off on the canvas");
        app.run(Action::ToggleObjectSnap);
        app.prefs.set_object_snap_kinds(canvas::ObjectSnap {
            on: false,
            endpoints: false,
            midpoints: true,
            centres: false,
        });
        assert!(app.prefs.osnap, "the kinds do not turn it off");
        let kept = prefs::Prefs::parse(&toml::to_string_pretty(&app.prefs).unwrap_or_default());
        assert_eq!(kept.object_snap(), app.prefs.object_snap(), "kept in the preferences");
        app.run(Action::Parameters);
        let Some(Dialog::Parameters { osnap, .. }) = &app.dialog else {
            unreachable!("the Parameters dialog opens")
        };
        assert!(
            !osnap.endpoints && osnap.midpoints && !osnap.centres,
            "it shows the kinds"
        );
        app_frame(&mut app, &ctx, Vec::new(), false);
        app.dialog = None;
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert_eq!(
            app.ed.object_snap,
            canvas::ObjectSnap {
                on: true,
                endpoints: false,
                midpoints: true,
                centres: false,
            }
        );
    }

    /// View > Line weights turns on and off, is kept in the preferences and reaches the canvas
    /// (#2030).
    #[test]
    fn line_weights_toggle_reaches_the_canvas() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        assert!(app.prefs.line_weights && app.ed.line_weights);
        app.run(Action::ToggleLineWeights);
        assert!(!app.prefs.line_weights);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(!app.ed.line_weights, "the canvas draws every line thin");
        let kept = prefs::Prefs::parse(&toml::to_string_pretty(&app.prefs).unwrap_or_default());
        assert!(!kept.line_weights, "kept in the preferences");
        app.run(Action::ToggleLineWeights);
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(app.ed.line_weights);
    }

    /// View > Go to page opens the page with the number typed, else the first one whose title
    /// holds the text, and keeps the dialog with the reason when none does (#2030).
    #[test]
    fn go_to_page_finds_a_page_by_number_or_title_fragment() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        {
            let o = app.open.as_mut().unwrap();
            let mut extra = o.project.pages[0].clone();
            for (i, (number, title)) in [("10", "Power supply"), ("11", "Motor feeders")]
                .into_iter()
                .enumerate()
            {
                extra.id = format!("goto-{i}");
                extra.number = number.into();
                extra.title = title.into();
                o.project.pages.push(extra.clone());
            }
        }
        let n = app.open.as_ref().unwrap().project.pages.len();
        app.ed.page = 0;
        app.run(Action::GoToPage);
        assert!(matches!(app.dialog, Some(Dialog::GoToPage { .. })));
        // The dialog itself draws.
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(matches!(app.dialog, Some(Dialog::GoToPage { .. })));
        app.go_to_page("11").unwrap();
        assert_eq!(app.ed.page, n - 1, "by number");
        app.go_to_page("POWER").unwrap();
        assert_eq!(app.ed.page, n - 2, "by a part of the title, ignoring case");
        let err = app.go_to_page("no such page").unwrap_err();
        assert!(err.contains("no such page"), "{err}");
        assert_eq!(app.ed.page, n - 2, "a page not found changes nothing");
        assert!(find_page(&app.open.as_ref().unwrap().project.pages, "  ").is_err());
    }

    /// Page > Renumber pages numbers the pages again in their order, in one undo step, and a
    /// refused numbering changes nothing (#1886).
    #[test]
    fn pages_go_into_folders_and_are_dragged_to_another_place_in_one_undo_step() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        while app.open.as_ref().unwrap().project.pages.len() < 4 {
            app.open.as_mut().unwrap().add_page();
        }
        let ids = |app: &App| -> Vec<String> {
            app.open
                .as_ref()
                .unwrap()
                .project
                .pages
                .iter()
                .map(|p| p.id.clone())
                .collect()
        };
        let numbers = |app: &App| -> Vec<String> {
            app.open
                .as_ref()
                .unwrap()
                .project
                .pages
                .iter()
                .map(|p| p.number.clone())
                .collect()
        };
        let before = app.open.as_ref().unwrap().project.clone();
        let (was, nums) = (ids(&app), numbers(&app));

        // Page 2 dragged onto page 4 takes its place, as two Page down steps would (page 1 is
        // the cover page, which is not dragged).
        app.ed.page = 1;
        app.ed.page_drop = panels::drop_page(&before, &was[1], panels::DropOn::Page(3));
        app.apply_page_drop();
        assert_eq!(
            ids(&app),
            [was[0].clone(), was[2].clone(), was[3].clone(), was[1].clone()]
        );
        assert_eq!(numbers(&app), nums, "the numbers stay in their places");
        assert_eq!(app.ed.page, 3, "the dragged page stays shown");
        assert!(app.open.as_mut().unwrap().undo());
        assert_eq!(app.open.as_ref().unwrap().project, before, "one undo step");

        // New folder from the page's menu.
        app.ed.page = 1;
        app.run(Action::NewPageFolder);
        assert!(matches!(app.dialog, Some(Dialog::PageFolder { new: true, .. })));
        let o = app.open.as_mut().unwrap();
        assert!(
            page_folder_ok(o, &was[1], None, true, " ").is_err(),
            "a new folder needs a name"
        );
        page_folder_ok(o, &was[1], None, true, "Motors").unwrap();
        assert_eq!(o.project.pages[1].folder.as_deref(), Some("Motors"));
        assert_eq!(
            panels::page_tree(&o.project),
            [
                panels::TreeEntry::Page(0),
                panels::TreeEntry::Folder("Motors".into(), vec![1]),
                panels::TreeEntry::Page(2),
                panels::TreeEntry::Page(3),
            ]
        );

        // Page 4 dropped on the folder goes in directly after the folder's last page, so the
        // folder's pages stay together; dropped on its own row nothing changes.
        let project = app.open.as_ref().unwrap().project.clone();
        assert_eq!(panels::drop_page(&project, &was[3], panels::DropOn::Page(3)), None);
        app.ed.page_drop = panels::drop_page(&project, &was[3], panels::DropOn::Folder("Motors"));
        app.apply_page_drop();
        assert_eq!(
            ids(&app),
            [was[0].clone(), was[1].clone(), was[3].clone(), was[2].clone()]
        );
        assert_eq!(numbers(&app), nums, "the numbers stay in their places");
        assert_eq!(
            panels::page_tree(&app.open.as_ref().unwrap().project),
            [
                panels::TreeEntry::Page(0),
                panels::TreeEntry::Folder("Motors".into(), vec![1, 2]),
                panels::TreeEntry::Page(3),
            ]
        );

        // Rename folder renames it on every page in it; Move to folder with a blank name takes
        // a page out again.
        app.ed.page = 2;
        app.run(Action::RenamePageFolder);
        assert!(matches!(app.dialog, Some(Dialog::PageFolder { rename: Some(ref f), .. }) if f == "Motors"));
        let o = app.open.as_mut().unwrap();
        page_folder_ok(o, &was[3], Some("Motors"), false, "Drives").unwrap();
        assert_eq!(o.project.page_folders(), ["Drives"]);
        assert_eq!(o.project.pages[1].folder.as_deref(), Some("Drives"));
        page_folder_ok(o, &was[3], None, false, "").unwrap();
        assert_eq!(o.project.pages[2].folder, None);
        // Undo takes the steps back one by one.
        assert!(o.undo() && o.undo() && o.undo() && o.undo());
        assert_eq!(o.project, before);
    }

    /// Folder names with a line break or a slash are refused with the reason, a name differing
    /// only in letter case is the folder there, Move to folder puts the page after the folder's
    /// pages, a rename onto another folder's name says it merged them, and the cover page is not
    /// dragged, put in a folder or given another page's place (#2033).
    #[test]
    fn folder_names_merges_and_the_cover_page_in_the_pages_panel() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        while app.open.as_ref().unwrap().project.pages.len() < 4 {
            app.open.as_mut().unwrap().add_page();
        }
        let o = app.open.as_mut().unwrap();
        let was: Vec<String> = o.project.pages.iter().map(|p| p.id.clone()).collect();
        for bad in ["Po\nwer", "a/b", "a\\b"] {
            let err = page_folder_ok(o, &was[1], None, true, bad).unwrap_err();
            assert!(err.contains("folder name cannot"), "{err}");
        }
        assert!(o.project.page_folders().is_empty(), "nothing changed");
        page_folder_ok(o, &was[1], None, true, "Power").unwrap();
        // Move to folder "power": the folder Power, directly after its page.
        let (at, _) = page_folder_ok(o, &was[3], None, false, "power").unwrap();
        assert_eq!(at, Some(2));
        assert_eq!(o.project.pages[2].folder.as_deref(), Some("Power"));
        page_folder_ok(o, &was[2], None, true, "Controls").unwrap();
        let (_, say) = page_folder_ok(o, &was[2], Some("Controls"), false, "POWER").unwrap();
        assert_eq!(say, "Merged into folder Power.");
        assert_eq!(o.project.page_folders(), ["Power"]);
        // The cover page.
        assert!(o.project.set_cover(0, true).is_some());
        let err = page_folder_ok(o, &was[0], None, false, "Power").unwrap_err();
        assert!(err.contains("cover page"), "{err}");
        let project = o.project.clone();
        for on in [panels::DropOn::Page(0), panels::DropOn::Folder("Power")] {
            let from = if matches!(on, panels::DropOn::Page(_)) {
                &was[1]
            } else {
                &was[0]
            };
            app.ed.page_drop = panels::drop_page(&project, from, on);
            assert!(app.ed.page_drop.is_some());
            app.apply_page_drop();
            assert!(app.ed.message.contains("cover page"), "{}", app.ed.message);
            assert_eq!(app.open.as_ref().unwrap().project, project, "nothing moved");
            app.ed.message.clear();
        }
    }

    /// A cover page in the middle of the pages keeps its number: a folder move from the menu
    /// or by a drag that would take a page past it is refused (#2033).
    #[test]
    fn a_folder_move_past_a_cover_page_in_the_middle_is_refused() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        while app.open.as_ref().unwrap().project.pages.len() < 4 {
            app.open.as_mut().unwrap().add_page();
        }
        let o = app.open.as_mut().unwrap();
        let was: Vec<String> = o.project.pages.iter().map(|p| p.id.clone()).collect();
        assert!(o.project.set_cover(1, true).is_some());
        page_folder_ok(o, &was[0], None, true, "Power").unwrap();
        let project = o.project.clone();
        let err = page_folder_ok(o, &was[3], None, false, "Power").unwrap_err();
        assert!(err.contains("cover page"), "{err}");
        assert_eq!(o.project, project, "nothing moved");
        app.ed.page_drop = panels::drop_page(&project, &was[3], panels::DropOn::Folder("Power"));
        assert!(app.ed.page_drop.is_some());
        app.apply_page_drop();
        assert!(app.ed.message.contains("cover page"), "{}", app.ed.message);
        assert_eq!(app.open.as_ref().unwrap().project, project, "nothing moved");
    }

    #[test]
    fn renumber_pages_numbers_the_pages_again_in_one_undo_step() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.run(Action::RenumberPages);
        let shown = app.open.as_ref().unwrap().project.pages[app.ed.page].id.clone();
        let opened = match &app.dialog {
            Some(Dialog::RenumberPages { shown, from, .. }) => Some((shown.clone().map(|s| s.0), from.clone())),
            _ => None,
        };
        assert_eq!(
            opened,
            Some((Some(shown), None)),
            "the dialog opens for every page, offering the page shown"
        );
        let o = app.open.as_mut().unwrap();
        let before = o.project.clone();
        let n = o.project.pages.len();
        let changed = o.renumber_pages(None, "=A1/", 1, 1).unwrap();
        assert_eq!(changed, n);
        let numbers: Vec<String> = o.project.pages.iter().map(|p| p.number.clone()).collect();
        let want: Vec<String> = (1..=n).map(|k| format!("=A1/{k}")).collect();
        assert_eq!(numbers, want);
        let ids: Vec<&str> = o.project.pages.iter().map(|p| p.id.as_str()).collect();
        let was: Vec<&str> = before.pages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, was, "the order stays");
        assert!(o.undo());
        assert_eq!(o.project, before);
        let err = o.renumber_pages(None, "A1", 1, 1).unwrap_err();
        assert!(err.contains("ends in a digit"), "{err}");
        assert_eq!(o.project, before);
        // The dialog itself draws.
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(matches!(app.dialog, Some(Dialog::RenumberPages { .. })));

        // Through the dialog's OK: a refusal keeps the dialog with its draft and the reason.
        app.ed.page = 1;
        app.run(Action::RenumberPages);
        if let Some(Dialog::RenumberPages { prefix, .. }) = &mut app.dialog {
            *prefix = "A1".into();
        }
        click_button(&mut app, &ctx, "OK");
        match &app.dialog {
            Some(Dialog::RenumberPages { prefix, error, .. }) => {
                assert_eq!(prefix, "A1");
                assert!(
                    error.as_deref().is_some_and(|e| e.contains("ends in a digit")),
                    "{error:?}"
                );
            }
            _ => unreachable!("a refused numbering keeps the dialog open"),
        }
        assert_eq!(app.open.as_ref().unwrap().project, before);
        // Only from the page shown on: the pages before keep their numbers, and the page shown
        // stays shown.
        if let Some(Dialog::RenumberPages {
            prefix, from, shown, ..
        }) = &mut app.dialog
        {
            *prefix = "=B/".into();
            *from = shown.as_ref().map(|s| s.0.clone());
        }
        let shown = app.open.as_ref().unwrap().project.pages[1].id.clone();
        click_button(&mut app, &ctx, "OK");
        assert!(app.dialog.is_none(), "OK closes the dialog");
        let o = app.open.as_ref().unwrap();
        assert_eq!(o.project.pages[0].number, before.pages[0].number);
        let want: Vec<String> = (1..n).map(|k| format!("=B/{k}")).collect();
        let numbers: Vec<String> = o.project.pages[1..].iter().map(|p| p.number.clone()).collect();
        assert_eq!(numbers, want);
        assert_eq!(o.project.pages[app.ed.page].id, shown);
    }

    /// Wire values by potential: the dialog's rows round-trip the table, Apply fills the wires
    /// as one undo step, and a page someone else has open keeps its wires.
    #[test]
    fn wire_values_by_potential_fill_the_wires() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let o = app.open.as_mut().unwrap();
        let at = |x: f64, y: f64| wc_core::Endpoint::Point { at: Point::new(x, y) };
        o.add_wire(0, at(10.0, 10.0), at(50.0, 10.0), Vec::new());
        o.add_wire(1, at(10.0, 20.0), at(50.0, 20.0), Vec::new());
        o.project.pages[0].wires.last_mut().unwrap().potential = Some("24V".into());
        o.project.pages[1].wires.last_mut().unwrap().potential = Some("24v".into());
        let mut rows = vec![
            [
                "24V".to_owned(),
                " 0.75 mm² ".into(),
                "BU".into(),
                String::new(),
                String::new(),
                String::new(),
            ],
            Default::default(),
        ];
        let specs = potential_specs_of(&rows);
        assert_eq!(specs.len(), 1, "an empty row is dropped");
        assert_eq!(specs[0].spec.section.as_deref(), Some("0.75 mm²"));
        rows.truncate(1);
        rows[0][1] = "0.75 mm²".into();
        assert_eq!(potential_rows(&specs), rows);

        let before = o.project.clone();
        let held = o.project.pages[1].id.clone();
        o.held_by_others.insert(held, "Ola".into());
        let (changed, skipped) = o.set_potential_specs(specs.clone(), Some(false)).unwrap();
        assert_eq!(changed, 1);
        assert_eq!(skipped, [o.project.pages[1].number.clone()]);
        assert_eq!(
            o.project.pages[0].wires.last().unwrap().spec.colour.as_deref(),
            Some("BU")
        );
        assert!(
            o.project.pages[1].wires.last().unwrap().spec.is_empty(),
            "held page left alone"
        );
        assert_eq!(o.project.meta.potential_specs, specs);
        // Twice the same potential is refused; OK alone keeps the table without applying it.
        let mut twice = specs.clone();
        twice.push(wc_core::potential_spec::PotentialSpec {
            potential: " 24v".into(),
            ..Default::default()
        });
        assert!(o.set_potential_specs(twice, None).is_err());
        assert!(o.undo());
        assert_eq!(o.project, before);
        o.held_by_others.clear();
        assert_eq!(o.set_potential_specs(specs, None).unwrap(), (0, vec![]));
        assert!(o.project.pages[0].wires.last().unwrap().spec.is_empty());
    }

    /// The Wire values by potential window as a person uses it: Apply to wires keeps the table
    /// and fills the wires, OK keeps only the table, and a table someone else changed meanwhile
    /// is not put back.
    #[test]
    fn the_wire_values_window_applies_and_keeps_the_table() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        let o = app.open.as_mut().unwrap();
        let at = |x: f64, y: f64| wc_core::Endpoint::Point { at: Point::new(x, y) };
        o.add_wire(0, at(10.0, 10.0), at(50.0, 10.0), Vec::new());
        o.project.pages[0].wires.last_mut().unwrap().potential = Some("24V".into());
        let row = |colour: &str| {
            [
                "24V".to_owned(),
                String::new(),
                colour.into(),
                String::new(),
                String::new(),
                String::new(),
            ]
        };
        let open_with = |app: &mut App, colour: &str| {
            let mut d = potential_specs_dialog(&app.open.as_ref().unwrap().project.meta.potential_specs);
            if let Dialog::PotentialSpecs { rows, .. } = &mut d {
                *rows = vec![row(colour)];
            }
            app.dialog = Some(d);
            // The window settles its size over its first frames.
            for _ in 0..3 {
                app_frame(app, &ctx, Vec::new(), false);
            }
        };
        let colour = |app: &App| {
            app.open.as_ref().unwrap().project.pages[0]
                .wires
                .last()
                .unwrap()
                .spec
                .colour
                .clone()
        };
        let table = |app: &App| app.open.as_ref().unwrap().project.meta.potential_specs.clone();

        open_with(&mut app, "BU");
        click_button(&mut app, &ctx, "Apply to wires");
        assert_eq!(colour(&app).as_deref(), Some("BU"));
        assert_eq!(table(&app)[0].spec.colour.as_deref(), Some("BU"));
        assert!(matches!(&app.dialog, Some(Dialog::Message(m)) if m.starts_with("1 wire(s) changed")));

        // OK keeps the new table and leaves the wires.
        open_with(&mut app, "RD");
        click_button(&mut app, &ctx, "OK");
        assert_eq!(table(&app)[0].spec.colour.as_deref(), Some("RD"));
        assert_eq!(colour(&app).as_deref(), Some("BU"));

        // Changed by someone else while open: nothing is put back, and the window shows theirs.
        open_with(&mut app, "GN");
        app.open.as_mut().unwrap().project.meta.potential_specs[0].spec.colour = Some("WH".into());
        click_button(&mut app, &ctx, "OK");
        assert_eq!(table(&app)[0].spec.colour.as_deref(), Some("WH"));
        assert!(app.ed.message.contains("changed by someone else"), "{}", app.ed.message);
        let Some(Dialog::PotentialSpecs { rows, .. }) = &app.dialog else {
            unreachable!("the window is open again")
        };
        assert_eq!(rows[0][2], "WH");
    }

    /// Project properties' cut list reserve: typed as text, empty for none, one undo step, and
    /// refused when it is no length of 0 mm or more.
    #[test]
    fn project_properties_keep_the_cut_list_reserve() {
        assert_eq!(parse_reserve(" "), Ok(None));
        assert_eq!(parse_reserve("150"), Ok(Some(150.0)));
        assert_eq!(parse_reserve(" 12,5 "), Ok(Some(12.5)));
        for bad in ["-1", "ten", "inf", "NaN"] {
            assert!(parse_reserve(bad).is_err(), "{bad}");
        }
        assert_eq!(reserve_text(None), "");
        assert_eq!(reserve_text(Some(12.5)), "12.5");
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let o = app.open.as_mut().unwrap();
        let before = o.project.clone();
        let name = o.project.meta.name.clone();
        let fields = form_fields(&o.project.meta.title_block);
        o.set_project_props_with(
            &name,
            &fields,
            None,
            None,
            None,
            state::PanelSettings {
                wire_reserve: Some(Some(150.0)),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(o.project.meta.reserve(), 150.0);
        // Left out, it stays; a negative one is refused and nothing changes.
        o.set_project_props(&name, &fields, None, None).unwrap();
        assert_eq!(o.project.meta.wire_reserve, Some(150.0));
        assert!(
            o.set_project_props_with(
                &name,
                &fields,
                None,
                None,
                None,
                state::PanelSettings {
                    wire_reserve: Some(Some(-1.0)),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(o.project.meta.wire_reserve, Some(150.0));
        o.set_project_props_with(
            &name,
            &fields,
            None,
            None,
            None,
            state::PanelSettings {
                wire_reserve: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(o.project.meta.wire_reserve, None);
        assert!(o.undo());
        assert!(o.undo());
        assert_eq!(o.project, before);
    }

    /// A hand-edited duct depth that is no depth (60 mm is taken) does not block OK while it is
    /// left as loaded: other changes are saved and the depth stays as it was.
    #[test]
    fn project_properties_ok_with_an_unchanged_bad_duct_depth() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        app.open.as_mut().unwrap().project.meta.duct_depth = Some(0.0);
        app.run(Action::ProjectProps);
        let Some(Dialog::ProjectProps { name, .. }) = &mut app.dialog else {
            unreachable!("the dialog is open")
        };
        *name = "Renamed".into();
        for _ in 0..3 {
            app_frame(&mut app, &ctx, Vec::new(), false);
        }
        click_button(&mut app, &ctx, "OK");
        app_frame(&mut app, &ctx, Vec::new(), false);
        let meta = &app.open.as_ref().unwrap().project.meta;
        assert_eq!(meta.name, "Renamed");
        assert_eq!(meta.duct_depth, Some(0.0));
        assert_eq!(meta.duct_depth(), 60.0);
    }

    /// Project properties' duct depth: empty for 60 mm, above 0 mm, one undo step.
    #[test]
    fn project_properties_keep_the_duct_depth() {
        assert_eq!(parse_depth(""), Ok(None));
        assert_eq!(parse_depth(" 80 "), Ok(Some(80.0)));
        assert_eq!(parse_depth("72,5"), Ok(Some(72.5)));
        for bad in ["0", "-5", "deep", "inf"] {
            assert!(parse_depth(bad).is_err(), "{bad}");
        }
        let Err(why) = parse_depth("80mm") else { unreachable!() };
        assert!(why.contains("is no number (invalid float literal)"), "{why}");
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let o = app.open.as_mut().unwrap();
        let before = o.project.clone();
        let name = o.project.meta.name.clone();
        let fields = form_fields(&o.project.meta.title_block);
        let depth = |d: Option<f64>| state::PanelSettings {
            duct_depth: Some(d),
            ..Default::default()
        };
        o.set_project_props_with(&name, &fields, None, None, None, depth(Some(80.0)))
            .unwrap();
        assert_eq!(o.project.meta.duct_depth(), 80.0);
        assert!(
            o.set_project_props_with(&name, &fields, None, None, None, depth(Some(0.0)))
                .is_err()
        );
        o.set_project_props(&name, &fields, None, None).unwrap();
        assert_eq!(o.project.meta.duct_depth, Some(80.0));
        o.set_project_props_with(&name, &fields, None, None, None, depth(None))
            .unwrap();
        assert_eq!(o.project.meta.duct_depth(), 60.0);
        assert!(o.undo());
        assert!(o.undo());
        assert_eq!(o.project, before);
    }

    /// Door layout adds an empty door and shows it; Arrange devices puts the door-mounted
    /// devices on it and says so, leaving the others to a mounting plate.
    #[test]
    fn a_door_layout_takes_the_door_mounted_devices() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let Some(o) = app.open.as_mut() else { unreachable!() };
        o.project.panels.clear();
        for (id, mounting) in [("pb", Some("Door")), ("c", None)] {
            let mut part = wc_core::part::Part {
                id: id.into(),
                ..Default::default()
            };
            if let Some(m) = mounting {
                part.properties.insert("Mounting".into(), m.into());
            }
            o.parts.insert(id.into(), part);
        }
        for (t, part) in [("-S1", "pb"), ("-K9", "c")] {
            let Ok(tag) = wc_core::tag::DeviceTag::parse(t) else {
                unreachable!()
            };
            o.project.devices.insert(
                tag,
                wc_core::project::Device {
                    part: Some(part.into()),
                    ..Default::default()
                },
            );
        }
        app.run(Action::NewDoorPanel);
        let Some(o) = app.open.as_ref() else { unreachable!() };
        let Some(door) = o.project.panels.first() else {
            unreachable!()
        };
        assert!(door.door && door.items.is_empty(), "{door:?}");
        assert_eq!(door.name, "Door 1");
        assert_eq!(app.ed.panel, Some(0));
        app.run(Action::ArrangePanel);
        let Some(o) = app.open.as_ref() else { unreachable!() };
        let tags: Vec<String> = o.project.panels[0]
            .device_tags()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(tags, ["-S1"]);
        let Some(Dialog::Message(m)) = &app.dialog else {
            unreachable!("Arrange devices says what it did")
        };
        assert!(m.starts_with("Placed 1 device(s) on the door."), "{m}");
        assert!(m.contains("drawn 30 x 30 mm"), "{m}");
    }

    /// Copy panel layout waits a frame while a field has the keyboard, so a location typed in
    /// the layout's properties is entered before the copy takes it.
    #[test]
    fn copy_panel_layout_waits_for_a_typed_value() {
        let ctx = egui::Context::default();
        let mut actions = vec![Action::ZoomIn, Action::CopyPanel];
        assert!(
            wait_for_typed_value(&ctx, &mut actions, false).is_empty(),
            "no field has the keyboard"
        );
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("location")));
        let waits = wait_for_typed_value(&ctx, &mut actions, false);
        assert_eq!(waits, [Action::CopyPanel]);
        assert_eq!(actions, [Action::ZoomIn]);
    }

    /// Insert > Picture is refused, before any picker opens or file is copied, while a panel
    /// layout is shown, while the Drawings layer is hidden or locked, and while another file
    /// dialog waits to open (#2104).
    #[test]
    fn insert_picture_is_refused_where_the_picture_could_not_be_placed() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let Some(o) = app.open.as_ref() else { unreachable!() };
        let pictures = o.dir.join("pictures");
        let graphics = |app: &App| {
            app.open
                .as_ref()
                .map(|o| o.project.pages.iter().map(|p| p.graphics.len()).sum::<usize>())
        };
        let before = graphics(&app);
        let mark = o.undo_mark();

        app.ed.panel = Some(0);
        app.run(Action::InsertPicture);
        assert!(
            app.ed.message.contains("close the panel layout first"),
            "{}",
            app.ed.message
        );
        app.ed.panel = None;

        app.prefs.layers.set_shown(layers::Layer::Drawings, false);
        app.run(Action::InsertPicture);
        assert!(app.ed.message.contains("hidden or locked"), "{}", app.ed.message);
        app.prefs.layers.set_shown(layers::Layer::Drawings, true);
        app.prefs.layers.set_locked(layers::Layer::Drawings, true);
        app.run(Action::InsertPicture);
        assert!(app.ed.message.contains("hidden or locked"), "{}", app.ed.message);
        app.prefs.layers.set_locked(layers::Layer::Drawings, false);

        app.pending = Some(Pending::Open);
        app.run(Action::InsertPicture);
        assert!(
            app.ed.message.contains("another file dialog is waiting"),
            "{}",
            app.ed.message
        );
        assert!(matches!(app.pending, Some(Pending::Open)), "the waiting dialog stays");

        assert_eq!(graphics(&app), before);
        assert_eq!(app.open.as_ref().map(|o| o.undo_mark()), Some(mark));
        assert!(!pictures.exists(), "nothing copied");
    }

    /// Copy panel layout adds a layout with the shown one's plate and location but none of its
    /// devices, shows it, and is one undo step.
    #[test]
    fn copy_panel_layout_leaves_the_devices_off_the_copy() {
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let Some(o) = app.open.as_mut() else { unreachable!() };
        let mut from = wc_core::panel::Panel::with_rails("panel1", "Main", 600.0, 800.0);
        from.location = Some("CAB1".into());
        let Ok(tag) = wc_core::DeviceTag::parse("-K1") else {
            unreachable!()
        };
        let Ok(()) = from.place_device(
            tag,
            wc_core::geom::Point::new(50.0, 100.0),
            (20.0, 80.0),
            Default::default(),
        ) else {
            unreachable!()
        };
        o.project.panels = vec![from];
        let mark = o.undo_mark();
        app.ed.panel = Some(0);
        app.run(Action::CopyPanel);
        let Some(o) = app.open.as_ref() else { unreachable!() };
        assert_eq!(o.project.panels.len(), 2);
        let Some(copy) = o.project.panels.get(1) else {
            unreachable!()
        };
        assert_eq!((copy.id.as_str(), copy.name.as_str()), ("panel2", "Main (copy)"));
        assert_eq!(copy.location.as_deref(), Some("CAB1"));
        assert!(copy.device_tags().is_empty());
        assert_eq!(app.ed.panel, Some(1), "the copy is shown");
        assert_eq!(o.undo_mark(), mark + 1);
    }

    /// Project properties' rail reserve: empty for none, 0 to below 100 %, and Arrange devices
    /// keeps that share of each rail free.
    #[test]
    fn arrange_devices_keeps_the_project_s_rail_reserve_free() {
        assert_eq!(parse_rail_reserve(""), Ok(None));
        assert_eq!(parse_rail_reserve(" 30 "), Ok(Some(30.0)));
        assert_eq!(parse_rail_reserve("12,5"), Ok(Some(12.5)));
        for bad in ["100", "-1", "lots", "inf", "NaN"] {
            assert!(parse_rail_reserve(bad).is_err(), "{bad}");
        }
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let o = app.open.as_mut().unwrap();
        let name = o.project.meta.name.clone();
        let fields = form_fields(&o.project.meta.title_block);
        let rail = |r: Option<f64>| state::PanelSettings {
            rail_reserve: Some(r),
            ..Default::default()
        };
        assert!(
            o.set_project_props_with(&name, &fields, None, None, None, rail(Some(100.0)))
                .is_err()
        );
        o.set_project_props_with(&name, &fields, None, None, None, rail(Some(30.0)))
            .unwrap();
        assert_eq!(o.project.meta.rail_reserve, Some(30.0));
        // Eight 100 mm drives on two 510 mm rails: four fit on each, three with 30 % kept free.
        let mut drive = wc_core::part::Part {
            id: "drive".into(),
            ..Default::default()
        };
        drive.properties.insert("Width".into(), "100".into());
        drive.properties.insert("Height".into(), "90".into());
        o.parts.insert("drive".into(), drive);
        for n in 1..=8 {
            o.project.devices.insert(
                wc_core::tag::DeviceTag::parse(&format!("-T{n}")).unwrap(),
                wc_core::project::Device {
                    part: Some("drive".into()),
                    ..Default::default()
                },
            );
        }
        let placed = |app: &mut App| {
            let o = app.open.as_mut().unwrap();
            o.project.panels = vec![wc_core::panel::Panel::with_rails("main", "Main", 600.0, 400.0)];
            app.ed.panel = Some(0);
            app.run(Action::ArrangePanel);
            app.open.as_ref().unwrap().project.panels[0].device_tags().len()
        };
        assert_eq!(placed(&mut app), 6);
        let o = app.open.as_mut().unwrap();
        o.set_project_props_with(&name, &fields, None, None, None, rail(None))
            .unwrap();
        assert_eq!(placed(&mut app), 8);
    }

    /// Project properties' report choice: Export PDF prints those reports in their order,
    /// every report without one, and the choice is one undo step (#1882).
    #[test]
    fn the_project_s_report_choice_picks_the_reports_export_pdf_prints() {
        use wc_report::Kind;
        let (_tmp, mut app, _ctx) = app(Point::new(55.0, 60.0), false);
        let o = app.open.as_mut().unwrap();
        // Every report but the cut list, the duct and rail fill, the panel devices, the power loss
        // and the mounting material, which print only when named.
        let unnamed: Vec<Kind> = Kind::ALL.into_iter().filter(|k| k.printed_unnamed()).collect();
        assert_eq!(unnamed.len(), Kind::ALL.len() - 6);
        assert_eq!(pdf_report_kinds(&o.project.meta), unnamed);
        let before = o.project.clone();
        let name = o.project.meta.name.clone();
        let fields = form_fields(&o.project.meta.title_block);
        let chosen = vec![
            "terminals".to_owned(),
            "parts".to_owned(),
            "terminals".to_owned(),
            "nonsense".to_owned(),
        ];
        o.set_project_props_with(
            &name,
            &fields,
            None,
            None,
            Some(Some(chosen)),
            state::PanelSettings::default(),
        )
        .unwrap();
        assert_eq!(pdf_report_kinds(&o.project.meta), [Kind::Terminals, Kind::Parts]);
        // The name that is no report is what Export PDF refuses.
        let (_, unknown) = pdf_report_choice(&o.project.meta);
        assert_eq!(unknown, ["\"nonsense\""]);
        o.project.meta.pdf_reports = Some(vec!["all".into()]);
        assert_eq!(pdf_report_kinds(&o.project.meta), unnamed);
        o.project.meta.pdf_reports = Some(vec![
            "all".into(),
            "cut-list".into(),
            "duct-fill".into(),
            "rail-fill".into(),
            "panel-devices".into(),
            "power-loss".into(),
            "mounting".into(),
        ]);
        assert_eq!(pdf_report_kinds(&o.project.meta), Kind::ALL.to_vec());
        o.project.meta.pdf_reports = Some(Vec::new());
        assert!(pdf_report_kinds(&o.project.meta).is_empty());
        assert!(o.undo());
        assert_eq!(o.project, before);
        // Left out, the choice stays as it is.
        o.project.meta.pdf_reports = Some(vec!["parts".into()]);
        o.set_project_props(&name, &fields, None, None).unwrap();
        assert_eq!(o.project.meta.pdf_reports, Some(vec!["parts".into()]));

        // Export PDF prints a network's topology page only with the network list, and refuses
        // a choice naming no report before writing anything.
        o.project.meta.networks.push(wc_core::network::Network {
            name: "Bus".into(),
            ..Default::default()
        });
        let pdf = o.dir.join("out.pdf");
        let pages = |o: &state::Open| {
            let _ = std::fs::remove_file(&pdf);
            let msg = export_pdf_to(o, &[], &pdf);
            let n = msg
                .strip_prefix("Exported ")
                .and_then(|m| m.split(' ').next())
                .and_then(|n| n.parse::<usize>().ok());
            (msg.clone(), n.unwrap_or(0), pdf.exists())
        };
        o.project.meta.pdf_reports = Some(vec!["networks".into()]);
        let (_, with, _) = pages(o);
        o.project.meta.pdf_reports = Some(Vec::new());
        let (_, without, _) = pages(o);
        // No report chosen: the schematic pages alone, no topology page.
        assert_eq!(without, o.project.pages.len());
        assert!(with > without, "the topology page goes with the list: {with} {without}");
        o.project.meta.pdf_reports = Some(vec!["nonsense".into()]);
        let (msg, _, written) = pages(o);
        assert!(msg.contains("pdf_reports") && !written, "{msg}");

        // The dialog names the stored names that are no report.
        app.run(Action::ProjectProps);
        let Some(Dialog::ProjectProps {
            pdf_reports_unknown, ..
        }) = &app.dialog
        else {
            unreachable!("the dialog is open");
        };
        assert_eq!(pdf_reports_unknown, &["\"nonsense\""]);

        // OK with the choice left as it shows replaces the stored names with the valid ones,
        // in one undo step; a valid choice left alone is not written.
        let o = app.open.as_mut().unwrap();
        o.project.meta.pdf_reports = Some(vec!["parts".into(), "nonsense".into()]);
        let before = o.project.clone();
        let (shown, unknown) = pdf_report_choice(&o.project.meta);
        let shown = Some(shown);
        let change = pdf_choice_change(&shown, &shown, &unknown);
        assert_eq!(change, Some(Some(vec!["parts".to_owned()])));
        o.set_project_props_with(&name, &fields, None, None, change, state::PanelSettings::default())
            .unwrap();
        assert_eq!(o.project.meta.pdf_reports, Some(vec!["parts".into()]));
        assert!(o.undo());
        assert_eq!(o.project.meta.pdf_reports, before.meta.pdf_reports);
        assert_eq!(pdf_choice_change(&shown, &shown, &[]), None);
    }

    /// A project with nothing unsaved still does not close over a dialog holding work of its
    /// own (Project properties): the close is called off and the dialog stays (#1019).
    #[test]
    fn closing_waits_for_a_dialog_that_holds_work() {
        use egui::ViewportCommand::{CancelClose, Close};
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app.run(Action::ProjectProps);
        assert!(matches!(app.dialog, Some(Dialog::ProjectProps { .. })));
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(sent.contains(&CancelClose), "the close is called off");
        assert!(!sent.contains(&Close));
        assert!(
            matches!(app.dialog, Some(Dialog::ProjectProps { .. })),
            "the dialog stays"
        );
        assert_eq!(app.ed.message, DIALOG_HOLDS_CLOSE);
        // A message box holds nothing: the window closes.
        app.dialog = Some(Dialog::Message("Note".into()));
        let sent = app_frame(&mut app, &ctx, Vec::new(), true);
        assert!(!sent.contains(&CancelClose));
    }

    /// Close project on a project with nothing unsaved stops, as the window's close button
    /// does, while a dialog holds work of its own (Project properties with a name typed): the
    /// dialog and its work stay (#2029). Opening another project closes the old project's
    /// forms on purpose (`opening_another_project_closes_the_forms_of_the_old_one`).
    #[test]
    fn close_project_waits_for_a_dialog_that_holds_work() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let dir = app.open.as_ref().unwrap().dir.clone();
        app.run(Action::ProjectProps);
        assert!(matches!(app.dialog, Some(Dialog::ProjectProps { .. })));
        let held = |app: &App| {
            app.open.as_ref().is_some_and(|o| o.dir == dir)
                && matches!(app.dialog, Some(Dialog::ProjectProps { .. }))
                && app.ed.message.contains("finish or close the open dialog first")
        };
        app.run(Action::CloseProject);
        assert!(held(&app), "Close project: {}", app.ed.message);
        // A message box holds nothing: the project closes.
        app.dialog = Some(Dialog::Message("Note".into()));
        app.run(Action::CloseProject);
        assert!(app.open.is_none(), "closed");
    }

    /// An Exit waiting a frame for a typed value is not lost to a recent project picked in
    /// that frame: the window closes and the project picked does not open (#2029).
    #[test]
    fn a_waiting_exit_wins_over_a_recent_project_picked_meanwhile() {
        use egui::ViewportCommand::Close;
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let dir = app.open.as_ref().unwrap().dir.clone();
        let (_other_tmp, mut other) = state::tests::project();
        other.save().unwrap();
        app.after_typed = vec![Action::Exit];
        app.chrome.open_recent = Some(other.dir.clone());
        let sent = app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(sent.contains(&Close), "the Exit ran: {}", app.ed.message);
        assert!(
            app.open.as_ref().is_some_and(|o| o.dir == dir),
            "the other did not open"
        );
    }

    /// A project taken off File > Recent projects or the ribbon's list leaves the recent
    /// projects, as the start screen's "Remove from recent projects" does (#2050).
    #[test]
    fn a_recent_project_removed_from_the_menu_is_forgotten() {
        let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let gone = PathBuf::from("wc-forget-recent-test-project");
        let kept = PathBuf::from("wc-keep-recent-test-project");
        app.prefs.recent = vec![gone.clone(), kept.clone()];
        app.chrome.forget_recent = Some(gone);
        let _ = app_frame(&mut app, &ctx, Vec::new(), false);
        assert_eq!(app.prefs.recent, vec![kept]);
        assert_eq!(app.chrome.forget_recent, None, "handled once");
    }

    /// Save as while another file dialog waits to open is refused before it applies the black
    /// box form: a refused Save as changes nothing (#1019).
    #[test]
    fn save_as_refused_for_a_waiting_picker_leaves_the_black_box_form() {
        use wc_core::{BoxPin, BoxSide};
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let page = app.ed.page;
        let pins = [BoxPin {
            name: "1".into(),
            side: BoxSide::Left,
            offset: 5.0,
        }];
        let id = app
            .open
            .as_mut()
            .unwrap()
            .add_black_box(page, Point::new(120.0, 40.0), Point::new(140.0, 60.0), &pins, None)
            .unwrap();
        app.ed.select_only(Selection::Symbol(id));
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        app_frame(&mut app, &ctx, Vec::new(), false);
        panels::black_box_form_mut(&mut app.panels).unwrap().rows[0].name = "A".into();
        app.pending = Some(Pending::Open);
        let steps = app.open.as_ref().unwrap().undo_steps();
        app.run(Action::SaveAs);
        assert!(matches!(app.pending, Some(Pending::Open)), "the waiting picker stays");
        assert!(app.ed.message.contains("was not done"), "{}", app.ed.message);
        assert_eq!(
            app.open.as_ref().unwrap().undo_steps(),
            steps,
            "the project is not changed"
        );
        assert!(
            panels::black_box_form_mut(&mut app.panels).is_some_and(|f| f.changed()),
            "the form keeps the change"
        );
    }

    /// A fetched base project does not replace the open one while an Open waits for its file
    /// dialog, and is taken up again once that dialog has run or was cancelled (#1019).
    #[test]
    fn a_fetch_waits_while_an_open_waits_for_its_file_dialog() {
        let (_tmp, mut app, _ctx) = changed_app();
        assert!(app.fetch_may_open());
        app.run(Action::Open);
        assert!(matches!(app.pending, Some(Pending::Open)));
        assert!(!app.fetch_may_open(), "the Open asks first");
        // The file dialog ran, or was cancelled: the pending Open is gone.
        PICKED_OPEN.set(Some(Picked::Cancelled));
        app.ask_pending();
        assert!(PICKED_OPEN.take().is_none(), "the Open file dialog was shown");
        assert!(app.fetch_may_open(), "the fetch is taken up again");
    }

    /// The same through whole frames, with the folder picker answered by the test: a base
    /// project fetched while Open waits for its folder picker is not opened in that frame; once
    /// the picker is cancelled, the next frame opens it (#1092).
    #[test]
    fn a_fetched_project_opens_after_the_open_folder_picker_is_cancelled() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        // A first frame lays the window out, so the frames below each run their work once.
        app_frame(&mut app, &ctx, Vec::new(), false);
        let was_open = app.open.as_ref().unwrap().dir.clone();
        let new_dir = tmp.path().join("fetched");
        wc_core::store::create(&new_dir, "Fetched").unwrap();
        let (tx, done) = std::sync::mpsc::channel();
        tx.send(Ok(())).unwrap();
        app.fetch = Some(BaseFetch {
            dir: new_dir.clone(),
            source: "https://example.invalid/base.git".into(),
            was_open: Some(was_open.clone()),
            made: false,
            cancel: std::sync::Arc::default(),
            done,
        });
        app.run(Action::Open);
        assert!(matches!(app.pending, Some(Pending::Open)));
        PICKED_OPEN.set(Some(Picked::Cancelled));
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(PICKED_OPEN.take().is_none(), "the Open file dialog was shown");
        assert!(app.pending.is_none(), "and cancelled");
        assert!(app.fetch.is_some(), "the fetch waited");
        assert_eq!(
            app.open.as_ref().unwrap().dir,
            was_open,
            "not replaced while the picker waited"
        );
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(app.fetch.is_none(), "the fetch is taken up");
        assert_eq!(app.open.as_ref().unwrap().dir, new_dir, "the fetched project is open");
    }

    /// As above, with a project picked in the folder picker: the picked project opens, and the
    /// base project fetched meanwhile does not replace it. It is recorded, remembered in the
    /// recent projects, and the person is told it is ready to open from File, Open (#1111).
    #[test]
    fn a_fetched_project_waits_when_the_open_folder_picker_picks_a_project() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().save().unwrap();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        // A first frame lays the window out, so the frames below each run their work once.
        app_frame(&mut app, &ctx, Vec::new(), false);
        let was_open = app.open.as_ref().unwrap().dir.clone();
        let new_dir = tmp.path().join("fetched");
        wc_core::store::create(&new_dir, "Fetched").unwrap();
        let picked = tmp.path().join("picked");
        wc_core::store::create(&picked, "Picked").unwrap();
        let (tx, done) = std::sync::mpsc::channel();
        tx.send(Ok(())).unwrap();
        app.fetch = Some(BaseFetch {
            dir: new_dir.clone(),
            source: "https://example.invalid/base.git".into(),
            was_open: Some(was_open.clone()),
            made: false,
            cancel: std::sync::Arc::default(),
            done,
        });
        app.run(Action::Open);
        assert!(matches!(app.pending, Some(Pending::Open)));
        PICKED_OPEN.set(Some(Picked::Path(picked.join(wc_core::store::PROJECT_FILE))));
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(PICKED_OPEN.take().is_none(), "the Open file dialog was shown");
        assert!(app.pending.is_none(), "and answered");
        assert!(app.fetch.is_some(), "the fetch waited");
        assert_eq!(app.open.as_ref().unwrap().dir, picked, "the picked project is open");
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(app.fetch.is_none(), "the fetch is taken up");
        assert_eq!(app.open.as_ref().unwrap().dir, picked, "the picked project stays open");
        let Some(Dialog::Message(m)) = &app.dialog else {
            unreachable!("the person is told about the fetched project")
        };
        assert!(
            m.contains("is ready in") && m.contains(&new_dir.display().to_string()),
            "{m}"
        );
        assert!(
            app.prefs.recent.contains(&new_dir),
            "the fetched project is in the recent ones"
        );
        assert!(new_dir.join(".git").is_dir(), "its first version is recorded");
    }

    /// File > Open's file dialog lists the types it opens, "All openable files" first, under a
    /// title that says what it opens (#2054).
    #[test]
    fn the_open_dialog_lists_the_file_types_it_opens() {
        let labels: Vec<&str> = OPEN_FILTERS.iter().map(|(l, _)| *l).collect();
        assert_eq!(
            labels,
            [
                "All openable files",
                "WiringCraft project (project.toml)",
                "SolidWorks Electrical archive (*.tewzip)",
                "EPLAN project (*.elk, *.zip)",
            ]
        );
        let all: Vec<&str> = OPEN_FILTERS[1..].iter().flat_map(|(_, e)| e.iter().copied()).collect();
        assert_eq!(OPEN_FILTERS[0].1, all.as_slice(), "the first combines the others");
        assert_eq!(OPEN_TITLE, "Open a WiringCraft project or another tool's project file");
    }

    /// What File > Open does with a picked path, without a window (#2054): a project.toml
    /// opens its folder, another tool's project file goes to Open archive, anything else is
    /// refused with the types listed.
    #[test]
    fn open_tells_what_to_do_with_the_picked_file() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let project = tmp.path().join("Panel A");
        std::fs::create_dir(&project)?;
        std::fs::write(project.join(wc_core::store::PROJECT_FILE), "")?;
        assert_eq!(
            open_target(&project.join(wc_core::store::PROJECT_FILE)),
            OpenTarget::Project(project.clone())
        );
        assert_eq!(
            open_target(&project.join("PROJECT.TOML")),
            OpenTarget::Project(project.clone()),
            "the name in any case"
        );
        assert_eq!(
            open_target(&project),
            OpenTarget::Project(project.clone()),
            "a project folder"
        );
        for name in ["plant.tewzip", "plant.elk", "plant.zip", "PLANT.TEWZIP"] {
            let f = tmp.path().join(name);
            assert_eq!(open_target(&f), OpenTarget::Archive(f.clone()), "{name}");
        }
        for name in ["notes.txt", "Cargo.toml", "plant"] {
            let OpenTarget::Refused(why) = open_target(&tmp.path().join(name)) else {
                unreachable!("{name} is refused")
            };
            for listed in ["project.toml", ".tewzip", ".elk", ".zip", name] {
                assert!(why.contains(listed), "{name}: {why}");
            }
        }
        let empty = tmp.path().join("empty");
        std::fs::create_dir(&empty)?;
        assert!(
            matches!(open_target(&empty), OpenTarget::Refused(_)),
            "a folder without a project"
        );
        Ok(())
    }

    /// File > Open through its file dialog: an archive picked gets Open archive's options
    /// dialog for a new project, an unknown file a message listing the types (#2054).
    #[test]
    fn open_takes_an_archive_and_refuses_another_file() {
        let (tmp, mut app, _ctx) = app(Point::new(80.0, 60.0), false);
        let archive = tmp.path().join("plant.tewzip");
        app.run(Action::Open);
        PICKED_OPEN.set(Some(Picked::Path(archive.clone())));
        app.ask_pending();
        assert!(PICKED_OPEN.take().is_none(), "the Open file dialog was shown");
        let Some(Dialog::ImportOptions { file, new_project, .. }) = &app.dialog else {
            unreachable!("Open archive's options dialog: {:?}", app.dialog.is_some())
        };
        assert_eq!(file, &archive);
        assert!(*new_project, "imported as a new project");
        app.dialog = None;
        app.run(Action::Open);
        PICKED_OPEN.set(Some(Picked::Path(tmp.path().join("notes.txt"))));
        app.ask_pending();
        let Some(Dialog::Message(m)) = &app.dialog else {
            unreachable!("a message")
        };
        assert!(m.contains("notes.txt") && m.contains(".tewzip"), "{m}");
    }

    /// Wait for the Archive project or Unarchive that runs to end, taking its result in each
    /// frame as the window does ([`App::poll_zip`], #2093).
    fn finish_zip(app: &mut App, ctx: &egui::Context) {
        assert!(app.zipping.is_some(), "an archive or unarchive runs");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while app.zipping.is_some() {
            assert!(std::time::Instant::now() < until, "the worker ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.poll_zip(ctx);
        }
    }

    /// File > Archive project writes the project to the zip the save dialog names and says
    /// when unsaved changes are not in it; Unarchive unpacks it next to the zip, and
    /// Unarchive and open asks about the open project's unsaved changes first (#2036). Both
    /// run on a worker thread and say so when they end (#2093).
    #[test]
    fn archive_project_and_unarchive_it_again() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.run(Action::ArchiveProject);
        assert!(matches!(app.pending, Some(Pending::ArchiveProject)));
        app.pending = None;
        let zip = tmp.path().join("archives").join("Plant.zip");
        let to = zip.clone();
        let pick = move |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Path(to.clone());
        app.archive_project(&pick);
        assert!(app.dialog.is_none(), "nothing said until it ends");
        finish_zip(&mut app, &ctx);
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        assert!(m.contains("Archived the project") && m.contains("not saved yet"), "{m}");
        assert!(zip.is_file());

        let cancel = |_: &str, _: &Path, _: &str, _: Option<(&str, &[&str])>| Picked::Cancelled;
        app.archive_project(&cancel);
        assert!(app.dialog.is_none(), "nothing said on Cancel");
        assert!(app.zipping.is_none(), "nothing runs on Cancel");

        app.unarchive(&zip, false);
        finish_zip(&mut app, &ctx);
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        let unpacked = tmp.path().join("archives").join("Plant");
        assert!(m.contains("Unarchived"), "{m}");
        assert!(unpacked.join(wc_core::store::PROJECT_FILE).is_file());

        let before = app.open.as_ref().map(|o| o.dir.clone());
        app.unarchive(&zip, true);
        finish_zip(&mut app, &ctx);
        app.poll_unarchived(&ctx);
        assert!(tmp.path().join("archives").join("Plant-2").is_dir());
        assert!(
            matches!(app.dialog, Some(Dialog::Unsaved(_))),
            "asks about the unsaved changes first"
        );
        assert_eq!(app.open.as_ref().map(|o| o.dir.clone()), before);

        app.dialog = None;
        app.unarchive(&tmp.path().join("missing.zip"), true);
        finish_zip(&mut app, &ctx);
        let Some(Dialog::Message(m)) = &app.dialog else {
            unreachable!("a message")
        };
        assert!(m.starts_with("Nothing was unarchived"), "{m}");
    }

    /// Cancel in the status bar (#2108) tells the worker to stop and is not offered again;
    /// the archive that then ends says it was cancelled, and Archive project works again.
    #[test]
    fn cancel_stops_a_running_archive() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let (tx, done) = std::sync::mpsc::channel();
        let work = ZipWork::Archive {
            file: tmp.path().join("Plant.zip"),
            note: String::new(),
            unsaved: false,
        };
        app.zipping = Some(Zipping {
            work,
            done,
            cancel: Default::default(),
        });
        let Some((text, can)) = app.zipping.as_ref().map(Zipping::status) else {
            unreachable!("it runs")
        };
        assert!(can && text.starts_with("Archiving"), "{text}");
        app.cancel_zip();
        let Some(z) = app.zipping.as_ref() else {
            unreachable!("it runs until the worker ends")
        };
        assert!(z.cancelled());
        let (text, can) = z.status();
        assert!(!can && text.starts_with("Cancelling"), "{text}");
        tx.send(ZipDone::Archived(Err(project_zip::CANCELLED.into()))).unwrap();
        app.poll_zip(&ctx);
        assert!(app.zipping.is_none());
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        assert_eq!(m, "The project was not archived: it was cancelled.");
        app.ed.message.clear();
        app.run(Action::ArchiveProject);
        assert!(!app.ed.message.contains(ZIP_RUNNING), "{}", app.ed.message);
    }

    /// Cancel in the status bar reaches the worker (#2108): the flag [`App::cancel_zip`] sets is
    /// the one the archive worker asks, so a real archive ends cancelled, leaving the zip
    /// already at the target as it was and no temporary file.
    #[test]
    fn cancel_zip_reaches_the_archive_worker() {
        let (tmp, mut app, _ctx) = app(Point::new(80.0, 60.0), false);
        let dir = app.open.as_ref().unwrap().dir.clone();
        let out = tmp.path().join("archives");
        std::fs::create_dir_all(&out).unwrap();
        let zip = out.join("Plant.zip");
        std::fs::write(&zip, "old").unwrap();
        let work = ZipWork::Archive {
            file: zip.clone(),
            note: String::new(),
            unsaved: false,
        };
        // Cancel is pressed on the running archive, then its worker asks the flag.
        let (_tx, done) = std::sync::mpsc::channel();
        app.zipping = Some(Zipping {
            work: work.clone(),
            done,
            cancel: Default::default(),
        });
        app.cancel_zip();
        let Some(flag) = app.zipping.as_ref().map(|z| z.cancel.clone()) else {
            unreachable!("it runs")
        };
        let job = Zipping::start_with(work, Some(dir), flag.clone());
        // The running job holds the flag its worker asks, so Cancel on it reaches the worker.
        assert!(std::sync::Arc::ptr_eq(&job.cancel, &flag));
        app.zipping = Some(job);
        let Some(z) = app.zipping.as_ref() else { unreachable!() };
        let done = z.done.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        let ZipDone::Archived(r) = &done else {
            unreachable!("an archive")
        };
        assert_eq!(r.as_ref().err().map(String::as_str), Some(project_zip::CANCELLED));
        let Some(z) = app.zipping.take() else { unreachable!() };
        app.end_zip(z.work, done);
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        assert_eq!(m, "The project was not archived: it was cancelled.");
        assert_eq!(std::fs::read_to_string(&zip).unwrap(), "old");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "no temporary file is left");
    }

    /// A real Unarchive cancelled before its worker reads the zip removes the folder it made
    /// and says so (#2108).
    #[test]
    fn a_cancelled_unarchive_leaves_no_folder() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let dir = app.open.as_ref().unwrap().dir.clone();
        let zip = tmp.path().join("archives").join("Plant.zip");
        project_zip::archive(&dir, &zip, &|| false).unwrap();
        let work = ZipWork::Unarchive {
            file: zip.clone(),
            and_open: false,
        };
        let (tx, done) = std::sync::mpsc::channel();
        let cancel: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let stop = || cancel.load(std::sync::atomic::Ordering::Relaxed);
        tx.send(ZipDone::Unarchived(project_zip::unarchive(&zip, &stop)))
            .unwrap();
        app.zipping = Some(Zipping {
            work,
            done,
            cancel: cancel.clone(),
        });
        app.poll_zip(&ctx);
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        assert_eq!(m, "Nothing was unarchived: it was cancelled.");
        assert!(!tmp.path().join("archives").join("Plant").exists());
    }

    /// An archive that ends while a form is open leaves the form and its edits, telling on the
    /// status line, and says edits made while it ran are not in it. A fetched base project
    /// waits for it (#2093).
    #[test]
    fn an_archive_that_ends_keeps_an_open_form_and_tells_of_edits_made_meanwhile() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        app.open.as_mut().unwrap().dirty = false;
        let (tx, done) = std::sync::mpsc::channel();
        let work = ZipWork::Archive {
            file: tmp.path().join("Plant.zip"),
            note: String::new(),
            unsaved: false,
        };
        app.zipping = Some(Zipping {
            work,
            done,
            cancel: Default::default(),
        });
        assert!(
            app.open_project_busy(),
            "a fetched base project is not opened meanwhile"
        );
        app.dialog = Some(Dialog::Commit("half typed".into(), false));
        app.open.as_mut().unwrap().dirty = true;
        tx.send(ZipDone::Archived(Ok(project_zip::Archived {
            files: 3,
            links: Vec::new(),
        })))
        .unwrap();
        app.poll_zip(&ctx);
        assert!(app.zipping.is_none());
        assert!(
            matches!(&app.dialog, Some(Dialog::Commit(m, _)) if m == "half typed"),
            "the form stays"
        );
        let m = &app.ed.message;
        assert!(m.contains("Archived the project") && m.contains("not saved yet"), "{m}");
    }

    /// Unarchive and open that ends while a form is open waits for it to close, then asks
    /// about the open project's unsaved changes as before (#2093).
    #[test]
    fn unarchive_and_open_waits_for_an_open_form() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let dir = app.open.as_ref().unwrap().dir.clone();
        let zip = tmp.path().join("archives").join("Plant.zip");
        project_zip::archive(&dir, &zip, &|| false).unwrap();
        app.open.as_mut().unwrap().dirty = false;
        app.unarchive(&zip, true);
        app.dialog = Some(Dialog::Commit("half typed".into(), false));
        finish_zip(&mut app, &ctx);
        app.poll_unarchived(&ctx);
        assert_eq!(
            app.open.as_ref().map(|o| o.dir.clone()),
            Some(dir.clone()),
            "not opened yet"
        );
        assert!(matches!(&app.dialog, Some(Dialog::Commit(m, _)) if m == "half typed"));
        assert!(app.ed.message.contains("opens once"), "{}", app.ed.message);
        app.dialog = None;
        app.poll_unarchived(&ctx);
        assert!(app.unarchived.is_none());
        let opened = app.open.as_ref().map(|o| o.dir.clone()).unwrap();
        assert_ne!(opened, dir);
        assert_eq!(opened.file_name(), Some(std::ffi::OsStr::new("Plant")));
    }

    /// While Archive project or Unarchive runs on its worker (#2093), the status bar says so,
    /// the file actions and a second archive wait, the view and edits go on, and the window
    /// is not closed; once it ends they work again.
    #[test]
    fn file_actions_wait_while_an_archive_runs() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let zip = tmp.path().join("Plant.zip");
        // Held until the test lets it go, so the archive is seen running.
        let (tx, done) = std::sync::mpsc::channel();
        let work = ZipWork::Archive {
            file: zip.clone(),
            note: String::new(),
            unsaved: false,
        };
        assert!(work.running().contains("Plant.zip"), "{}", work.running());
        app.zipping = Some(Zipping {
            work,
            done,
            cancel: Default::default(),
        });

        for a in [
            Action::Save,
            Action::Open,
            Action::NewProject,
            Action::ImportPdf,
            Action::ArchiveProject,
            Action::Commit,
        ] {
            app.ed.message.clear();
            app.run(a);
            assert!(app.ed.message.contains(ZIP_RUNNING), "{a:?}: {}", app.ed.message);
            assert!(app.pending.is_none(), "{a:?} asks for no file");
        }
        assert!(waits_for_zip(Action::ImportWagoConfigurator) && waits_for_zip(Action::Exit));
        assert!(!waits_for_zip(Action::ExportPdf) && !waits_for_zip(Action::ZoomIn));
        app.ed.message.clear();
        app.run(Action::ZoomIn);
        assert!(app.ed.message.is_empty(), "{}", app.ed.message);
        assert_eq!(app.import_refused(), Some(ZIP_RUNNING));
        assert_eq!(app.save_as_refused(), Some(ZIP_RUNNING));
        app.unarchive(&zip, false);
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        assert!(m.contains(ZIP_RUNNING), "{m}");
        let other = tmp.path().join("other");
        wc_core::store::create(&other, "Other").unwrap();
        let before = app.open.as_ref().map(|o| o.dir.clone());
        let mut prefs = std::mem::take(&mut app.prefs);
        app.replace_project(&other, &mut prefs);
        app.prefs = prefs;
        assert_eq!(app.open.as_ref().map(|o| o.dir.clone()), before, "not opened");
        app.dialog = None;

        let mut close = egui::RawInput::default();
        close
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .events
            .push(egui::ViewportEvent::Close);
        let out = egui::Context::default().run(close, |ctx| app.hold_close_while_importing(ctx));
        let cancelled = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|v| v.commands.contains(&egui::ViewportCommand::CancelClose));
        assert!(cancelled, "the window stays open");
        assert!(app.ed.message.contains(ZIP_RUNNING), "{}", app.ed.message);

        // Still running: polling leaves it.
        app.poll_zip(&ctx);
        assert!(app.zipping.is_some());
        tx.send(ZipDone::Archived(Ok(project_zip::Archived {
            files: 3,
            links: Vec::new(),
        })))
        .unwrap();
        app.poll_zip(&ctx);
        assert!(app.zipping.is_none());
        let Some(Dialog::Message(m)) = app.dialog.take() else {
            unreachable!("a message")
        };
        assert!(m.contains("Archived the project") && m.contains("3 files"), "{m}");
        app.ed.message.clear();
        app.run(Action::ArchiveProject);
        assert!(
            matches!(app.pending, Some(Pending::ArchiveProject)),
            "{}",
            app.ed.message
        );
    }

    /// A close asked for while a field has the keyboard waits a frame for the typed value; a
    /// fetched base project or a session join does not replace the open project in that frame
    /// (#1019).
    #[test]
    fn a_fetched_project_or_a_join_waits_while_a_close_waits_for_a_typed_value() {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let field = egui::Id::new(panels::TAG_FIELD);
        app_frame(&mut app, &ctx, Vec::new(), false);
        ctx.memory_mut(|m| m.request_focus(field));
        app_frame(&mut app, &ctx, Vec::new(), false);
        assert!(
            ctx.memory(|m| m.has_focus(field)),
            "the device tag field has the keyboard"
        );
        let was_open = app.open.as_ref().unwrap().dir.clone();
        let new_dir = tmp.path().join("fetched");
        wc_core::store::create(&new_dir, "Fetched").unwrap();
        let (tx, done) = std::sync::mpsc::channel();
        tx.send(Ok(())).unwrap();
        app.fetch = Some(BaseFetch {
            dir: new_dir,
            source: "https://example.invalid/base.git".into(),
            was_open: Some(was_open.clone()),
            made: false,
            cancel: std::sync::Arc::default(),
            done,
        });
        let (_host, guest) = crate::share::tests::let_in_guest(tmp.path()).unwrap();
        app.share = guest;
        let sent = app_frame(&mut app, &ctx, vec![egui::Event::Text("7".into())], true);
        assert!(sent.contains(&egui::ViewportCommand::CancelClose));
        assert_eq!(app.closing, Closing::WaitsForTyped);
        assert!(app.fetch.is_some(), "the fetch waits");
        assert_eq!(app.open.as_ref().unwrap().dir, was_open, "not replaced by the fetch");
        // A sync before the panels of the next frame, as an assistant's Undo makes.
        app.sync_session_now(false);
        assert_eq!(app.open.as_ref().unwrap().dir, was_open, "the join waits for the close");
    }

    /// What to check after a black box form goes in with the save (a wire on a point that
    /// moved, say) stays in the Save message (#932).
    #[test]
    fn ctrl_s_keeps_the_black_box_warnings_in_its_message() {
        use wc_core::{BoxPin, BoxSide, Endpoint};
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let page = app.ed.page;
        let pins = [BoxPin {
            name: "1".into(),
            side: BoxSide::Left,
            offset: 5.0,
        }];
        let open = app.open.as_mut().unwrap();
        let id = open
            .add_black_box(page, Point::new(120.0, 40.0), Point::new(140.0, 50.0), &pins, None)
            .unwrap();
        open.add_wire(
            page,
            Endpoint::Pin {
                item: id.clone(),
                pin: "1".into(),
            },
            Endpoint::Point {
                at: Point::new(100.0, 45.0),
            },
            Vec::new(),
        );
        app.ed.select_only(Selection::Symbol(id));
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            eframe::App::update(&mut app, ctx, &mut frame)
        });
        let form = panels::black_box_form_mut(&mut app.panels).unwrap();
        form.rows[0].offset = 7.5;
        app.carry_out(Action::Save);
        assert!(!app.open.as_ref().unwrap().dirty, "saved");
        assert!(app.ed.message.starts_with("Saved ("), "{}", app.ed.message);
        assert!(app.ed.message.contains("which moved"), "{}", app.ed.message);
        // The point moved again, with the very same words already in the status line (as an
        // Apply leaves them): the Save still says them.
        let warning = app.ed.message.split_once(". ").unwrap().1.to_owned();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            eframe::App::update(&mut app, ctx, &mut frame)
        });
        let form = panels::black_box_form_mut(&mut app.panels).unwrap();
        form.rows[0].offset = 10.0;
        app.ed.message = warning.clone();
        app.carry_out(Action::Save);
        assert!(app.ed.message.starts_with("Saved ("), "{}", app.ed.message);
        assert!(app.ed.message.ends_with(&warning), "{}", app.ed.message);
    }

    #[test]
    fn delete_waits_for_a_panel_device_drag_to_end() {
        use wc_core::panel::{Panel, PanelItem};
        let (_tmp, mut app, _ctx) = app(Point::new(80.0, 60.0), false);
        let open = app.open.as_mut().unwrap();
        open.project.panels.push(Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap(),
                at: Point::new(100.0, 100.0),
                width: 40.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            }],
        });
        let panel = open.project.panels.len() - 1;
        app.ed.panel = Some(panel);
        app.ed.panel_pick = Some(0);
        let items = |app: &App| app.open.as_ref().unwrap().project.panels[panel].items.len();
        app.ed.panel_drag = Some((
            Point::new(100.0, 100.0),
            None,
            app.open.as_ref().unwrap().project.panels[panel].items[0].clone(),
        ));
        app.carry_out(Action::Delete);
        assert_eq!(items(&app), 1, "the held device stays");
        assert_eq!(app.ed.panel_pick, Some(0), "and stays picked");
        assert!(app.ed.message.contains("Let go"), "{}", app.ed.message);
        app.ed.panel_drag = None;
        app.carry_out(Action::Delete);
        assert_eq!(items(&app), 0, "after letting go, Delete removes it");
    }

    #[test]
    fn rotate_waits_for_a_panel_device_drag_to_end() {
        use wc_core::geom::Rotation;
        use wc_core::panel::{Panel, PanelItem};
        let (_tmp, mut app, _ctx) = app(Point::new(80.0, 60.0), false);
        let open = app.open.as_mut().unwrap();
        open.project.panels.push(Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap(),
                at: Point::new(100.0, 100.0),
                width: 40.0,
                height: 60.0,
                rotation: Rotation::R0,
            }],
        });
        let panel = open.project.panels.len() - 1;
        app.ed.panel = Some(panel);
        app.ed.panel_pick = Some(0);
        let turn = |app: &App| match app.open.as_ref().unwrap().project.panels[panel].items[0] {
            PanelItem::Device { rotation, .. } => rotation,
            _ => unreachable!("the device is there"),
        };
        let steps = app.open.as_ref().unwrap().undo_steps();
        app.ed.panel_drag = Some((
            Point::new(100.0, 100.0),
            None,
            app.open.as_ref().unwrap().project.panels[panel].items[0].clone(),
        ));
        app.carry_out(Action::Rotate);
        assert_eq!(turn(&app), Rotation::R0, "the held device is not turned");
        assert_eq!(
            app.open.as_ref().unwrap().undo_steps(),
            steps,
            "and no undo step is made"
        );
        assert!(app.ed.panel_drag.is_some(), "the drag goes on");
        assert!(app.ed.message.contains("Let go"), "{}", app.ed.message);
        app.ed.panel_drag = None;
        app.carry_out(Action::Rotate);
        assert_eq!(turn(&app), Rotation::R90, "after letting go, Rotate turns it");
    }

    #[test]
    fn an_arrow_press_through_the_app_frame_leaves_the_panel_device_alone_behind_a_dialog() {
        use wc_core::panel::{Panel, PanelItem};
        let (_tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let open = app.open.as_mut().unwrap();
        open.project.panels.push(Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: vec![PanelItem::Device {
                tag: wc_core::DeviceTag::parse("-K1").unwrap(),
                at: Point::new(100.0, 100.0),
                width: 40.0,
                height: 60.0,
                rotation: wc_core::geom::Rotation::R0,
            }],
        });
        let panel = open.project.panels.len() - 1;
        app.ed.panel = Some(panel);
        app.ed.panel_pick = Some(0);
        let mut frame = eframe::Frame::_new_kittest();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            eframe::App::update(&mut app, ctx, &mut frame)
        });
        let device_at = |app: &App| {
            let open = app.open.as_ref().unwrap();
            match open.project.panels[panel].items.first() {
                Some(PanelItem::Device { at, .. }) => *at,
                _ => unreachable!("the device is there"),
            }
        };
        let undo_steps = |app: &App| app.open.as_ref().unwrap().undo_steps();
        let right = || egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };

        // A message box is open: the press leaves the device and the undo history alone.
        app.dialog = Some(Dialog::Message("Something to read.".into()));
        let steps = undo_steps(&app);
        let _ = ctx.run(right(), |ctx| eframe::App::update(&mut app, ctx, &mut frame));
        assert!(app.dialog.is_some(), "the message box is still open");
        assert_eq!(device_at(&app), Point::new(100.0, 100.0));
        assert_eq!(undo_steps(&app), steps);

        // With the message box closed, the same press moves the device one step.
        app.dialog = None;
        let _ = ctx.run(right(), |ctx| eframe::App::update(&mut app, ctx, &mut frame));
        assert_eq!(device_at(&app), Point::new(105.0, 100.0));
        assert_eq!(undo_steps(&app), steps + 1);
        assert_eq!(
            coil_at(&app),
            Point::new(80.0, 60.0),
            "the page behind the panel stays put"
        );
    }

    /// An app showing a 400 x 300 panel with a 40 x 60 device at each of `devices`, the first
    /// picked, after one frame; with what a test needs to run more frames.
    fn panel_app(devices: &[Point]) -> (tempfile::TempDir, App, egui::Context, usize) {
        use wc_core::panel::{Panel, PanelItem};
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let open = app.open.as_mut().unwrap();
        open.project.panels.push(Panel {
            id: "panel1".into(),
            name: "Panel 1".into(),
            width: 400.0,
            height: 300.0,
            enclosure: None,
            location: None,
            door: false,
            items: devices
                .iter()
                .map(|at| PanelItem::Device {
                    tag: wc_core::DeviceTag::parse("-K1").unwrap(),
                    at: *at,
                    width: 40.0,
                    height: 60.0,
                    rotation: wc_core::geom::Rotation::R0,
                })
                .collect(),
        });
        let panel = open.project.panels.len() - 1;
        app.ed.panel = Some(panel);
        app.ed.panel_pick = Some(0);
        theme::install_fonts(&ctx);
        theme::apply(&ctx, app.prefs.theme);
        run_frame(&mut app, &ctx, Vec::new());
        (tmp, app, ctx, panel)
    }

    fn run_frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let mut frame = eframe::Frame::_new_kittest();
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| eframe::App::update(app, ctx, &mut frame));
    }

    fn panel_device_at(app: &App, panel: usize, i: usize) -> Point {
        match app.open.as_ref().unwrap().project.panels[panel].items.get(i) {
            Some(wc_core::panel::PanelItem::Device { at, .. }) => *at,
            _ => unreachable!("the device is there"),
        }
    }

    fn key_event(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// An arrow press and Ctrl+Z in one frame apply in the order they came, either way (#975).
    #[test]
    fn panel_arrow_presses_and_undo_in_one_frame_apply_in_order() {
        let (_tmp, mut app, ctx, panel) = panel_app(&[Point::new(100.0, 100.0)]);
        let device_at = |app: &App| panel_device_at(app, panel, 0);
        let right = key_event(Key::ArrowRight, Modifiers::NONE);
        let undo = key_event(Key::Z, Modifiers::COMMAND);
        // An earlier edit: the device one step down.
        run_frame(&mut app, &ctx, vec![key_event(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(device_at(&app), Point::new(100.0, 105.0));
        let steps = app.open.as_ref().unwrap().undo_steps();

        // Right, then Ctrl+Z: the move is made and then taken back; the earlier edit stays.
        run_frame(&mut app, &ctx, vec![right.clone(), undo.clone()]);
        assert_eq!(device_at(&app), Point::new(100.0, 105.0));
        assert_eq!(app.open.as_ref().unwrap().undo_steps(), steps);
        assert!(app.open.as_ref().unwrap().can_redo(), "the move can be redone");

        // Ctrl+Z, then Right: the earlier edit is taken back, then the device moves.
        run_frame(&mut app, &ctx, vec![undo, right]);
        assert_eq!(device_at(&app), Point::new(105.0, 100.0));
        assert_eq!(app.open.as_ref().unwrap().undo_steps(), steps);
        assert!(app.open.as_mut().unwrap().undo());
        assert_eq!(device_at(&app), Point::new(100.0, 100.0), "the move is one undo step");
    }

    /// A shortcut that opens a dialog in the same frame as an arrow press takes the keyboard:
    /// the device behind the dialog stays where it is.
    #[test]
    fn a_panel_arrow_press_with_a_shortcut_that_opens_a_dialog_moves_nothing() {
        let (_tmp, mut app, ctx, panel) = panel_app(&[Point::new(100.0, 100.0)]);
        let steps = app.open.as_ref().unwrap().undo_steps();
        run_frame(
            &mut app,
            &ctx,
            vec![
                key_event(Key::R, Modifiers::COMMAND),
                key_event(Key::ArrowRight, Modifiers::NONE),
            ],
        );
        assert!(matches!(app.dialog, Some(Dialog::Reports(_))), "Reports opened");
        assert_eq!(panel_device_at(&app, panel, 0), Point::new(100.0, 100.0));
        assert_eq!(app.open.as_ref().unwrap().undo_steps(), steps);
    }

    /// A click on another device and an arrow press in one frame move the device clicked, not
    /// the one picked before.
    #[test]
    fn a_click_on_another_device_and_an_arrow_press_in_one_frame_move_the_clicked_one() {
        let (_tmp, mut app, ctx, panel) = panel_app(&[Point::new(100.0, 100.0), Point::new(200.0, 100.0)]);
        // Where a screen point lands on the plate: the panel view notes the pointer's spot.
        let probe = egui::pos2(3000.0, 3000.0);
        run_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(probe)]);
        let Some(seen) = app.ed.cursor else {
            unreachable!("the pointer is over the panel view")
        };
        let zoom = app.ed.view.zoom;
        // The middle of the second device.
        let target = probe + egui::vec2(((220.0 - seen.x) as f32) * zoom, ((130.0 - seen.y) as f32) * zoom);
        let button = |pressed| egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run_frame(&mut app, &ctx, vec![egui::Event::PointerMoved(target)]);
        run_frame(
            &mut app,
            &ctx,
            vec![button(true), button(false), key_event(Key::ArrowRight, Modifiers::NONE)],
        );
        assert_eq!(app.ed.panel_pick, Some(1), "the click picked the second device");
        assert_eq!(
            panel_device_at(&app, panel, 0),
            Point::new(100.0, 100.0),
            "the first stays"
        );
        assert_eq!(
            panel_device_at(&app, panel, 1),
            Point::new(205.0, 100.0),
            "the second moves"
        );
    }

    /// What the open path dialog's field holds; None when no path dialog is open.
    fn typed_path(app: &App) -> Option<&str> {
        match &app.dialog {
            Some(Dialog::OpenPath(p, _) | Dialog::SaveAsPath(p, _)) => Some(&p.text),
            _ => None,
        }
    }

    /// Open project and Save as take typing at once: the path field has the cursor.
    #[test]
    fn the_path_dialogs_open_with_the_cursor_in_the_path_field() {
        let dialogs: [fn() -> Dialog; 2] = [
            || Dialog::OpenPath(prefs::FolderField::typed(""), None),
            || Dialog::SaveAsPath(prefs::FolderField::typed(""), None),
        ];
        for make in dialogs {
            let (_tmp, mut app, ctx) = app(Point::new(55.0, 60.0), false);
            theme::install_fonts(&ctx);
            app.dialog = Some(make());
            app_frame(&mut app, &ctx, Vec::new(), false);
            app_frame(&mut app, &ctx, vec![egui::Event::Text("x".into())], false);
            assert_eq!(typed_path(&app), Some("x"));
            // Focus taken away stays away: the field asks for it only when the dialog opens.
            ctx.memory_mut(|m| m.stop_text_input());
            app_frame(&mut app, &ctx, vec![egui::Event::Text("y".into())], false);
            assert_eq!(typed_path(&app), Some("x"));
        }
    }

    /// Type `path` into the Open form (shown when no file dialog can open) and press Enter.
    fn open_typed(app: &mut App, ctx: &egui::Context, path: &Path) {
        theme::install_fonts(ctx);
        app.dialog = Some(Dialog::OpenPath(
            prefs::FolderField::typed(path.to_string_lossy()),
            None,
        ));
        // A frame with the field focused, so Enter makes it lose the focus.
        app_frame(app, ctx, Vec::new(), false);
        app_frame(app, ctx, vec![key(Key::Enter, Modifiers::NONE)], false);
        app_frame(app, ctx, Vec::new(), false);
    }

    /// A project.toml typed into the Open form opens its project, as when picked in File >
    /// Open's dialog (#2054).
    #[test]
    fn the_open_form_opens_a_typed_project_toml() -> std::io::Result<()> {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let other = tmp.path().join("Panel B");
        wc_core::store::create(&other, "Panel B").map_err(std::io::Error::other)?;
        // Saved first, so no unsaved-changes question comes between.
        let Some(open) = app.open.as_mut() else {
            unreachable!("the test project is open")
        };
        open.save().map_err(std::io::Error::other)?;
        open_typed(&mut app, &ctx, &other.join(wc_core::store::PROJECT_FILE));
        let Some(open) = &app.open else {
            unreachable!("a project is open")
        };
        assert_eq!(open.dir, other, "the typed project is open");
        assert!(!matches!(app.dialog, Some(Dialog::Message(_))), "not refused");
        Ok(())
    }

    /// A typed file the Open form does not take gets the message listing what it takes,
    /// project.toml among them, as when picked in File > Open's dialog (#2054).
    #[test]
    fn the_open_form_lists_project_toml_for_an_unknown_typed_file() -> std::io::Result<()> {
        let (tmp, mut app, ctx) = app(Point::new(80.0, 60.0), false);
        let notes = tmp.path().join("notes.txt");
        std::fs::write(&notes, "")?;
        open_typed(&mut app, &ctx, &notes);
        let Some(Dialog::Message(m)) = &app.dialog else {
            unreachable!("a message")
        };
        for listed in ["notes.txt", "project.toml", ".tewzip", ".elk", ".zip"] {
            assert!(m.contains(listed), "{listed}: {m}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod held_tests {
    use super::*;

    #[test]
    fn escape_cancels_what_is_in_progress_then_clears_the_selection() {
        let sym = || Selection::Symbol("s1".into());
        // Another tool: Escape goes back to Select and keeps the selection.
        let mut ed = Editor::default();
        ed.tool = Tool::Line;
        ed.selection = vec![sym()];
        assert!(ed.escape());
        assert_eq!(ed.selection, [sym()]);
        // A shape in progress is cancelled first, nothing else changes.
        ed.shape_points = vec![wc_core::Point::new(0.0, 0.0)];
        assert!(!ed.escape());
        assert!(ed.shape_points.is_empty());
        assert_eq!(ed.selection, [sym()]);
        // The Select tool with a selection: Escape clears it; once more, nothing is left to do.
        ed.tool = Tool::Select;
        assert!(!ed.escape());
        assert!(ed.selection.is_empty());
        assert!(ed.escape());
    }

    #[test]
    fn rotate_on_a_panel_is_not_held_by_the_page_under_it() {
        let mut project = wc_core::Project::new("x");
        project.pages.push(wc_core::Page::new("p1", "1", "Mains"));
        let mut ed = Editor::default();
        ed.page = project.pages.len() - 1;
        ed.held_by.insert("p1".into(), "Kim".into());
        // On the page itself, Rotate turns its symbols: held.
        assert_eq!(held_for(Action::Rotate, &ed, &project).as_deref(), Some("Kim"));
        // With a panel shown, Rotate turns the picked panel device: not held; Mirror still is.
        ed.panel = Some(0);
        ed.panel_pick = Some(0);
        assert_eq!(held_for(Action::Rotate, &ed, &project), None);
        assert_eq!(held_for(Action::Mirror, &ed, &project).as_deref(), Some("Kim"));
    }

    #[test]
    fn insert_picture_is_refused_on_a_page_someone_else_holds() {
        let mut project = wc_core::Project::new("x");
        project.pages.push(wc_core::Page::new("p1", "1", "Mains"));
        let mut ed = Editor::default();
        ed.page = project.pages.len() - 1;
        assert_eq!(held_for(Action::InsertPicture, &ed, &project), None);
        ed.held_by.insert("p1".into(), "Kim".into());
        assert_eq!(held_for(Action::InsertPicture, &ed, &project).as_deref(), Some("Kim"));
    }

    #[test]
    fn the_panel_pick_follows_its_device_after_a_sync() {
        use wc_core::panel::{Panel, PanelItem};
        let device = |tag: &str, x: f64| PanelItem::Device {
            tag: wc_core::DeviceTag::parse(tag).unwrap_or_default(),
            at: wc_core::Point::new(x, 0.0),
            width: 10.0,
            height: 10.0,
            rotation: wc_core::geom::Rotation::R0,
        };
        let mut project = wc_core::Project::new("x");
        let mut a = Panel::new("a", "A", 100.0, 100.0);
        a.items = vec![device("-K2", 30.0), device("-K1", 0.0)];
        project.panels = vec![Panel::new("0", "first", 10.0, 10.0), a];
        let mut ed = Editor::default();
        // Picked at place 0 before the sync.
        let k1 = Some((0, device("-K1", 0.0)));
        // Another panel came first and the devices were reordered: still panel "a", still -K1.
        follow_panel_pick(&mut ed, &project, "a", k1.as_ref());
        assert_eq!((ed.panel, ed.panel_pick), (Some(1), Some(1)));
        // The device was taken off the plate: nothing picked, so Rotate and Delete do nothing.
        project.panels[1].items.remove(1);
        follow_panel_pick(&mut ed, &project, "a", k1.as_ref());
        assert_eq!((ed.panel, ed.panel_pick), (Some(1), None));
        // The panel was removed.
        follow_panel_pick(&mut ed, &project, "gone", k1.as_ref());
        assert_eq!((ed.panel, ed.panel_pick), (None, None));
    }

    /// A check result picked while a panel layout is shown is shown on its page: the panel view
    /// closes (#1212).
    #[test]
    fn a_check_result_picked_over_a_panel_shows_its_page() {
        let (_tmp, mut o) = crate::state::tests::project();
        let Ok(id) = o.place(1, "wc.coil", wc_core::Point::new(100.0, 100.0)) else {
            unreachable!("the starter library has a coil")
        };
        let mut ed = Editor::default();
        ed.panel = Some(0);
        ed.panel_pick = Some(2);
        show_check_result(&mut ed, &o.project.pages[1], 1, Some(id.clone()));
        assert_eq!(ed.page, 1);
        assert_eq!(ed.panel, None, "the panel view closes");
        assert_eq!(ed.panel_pick, None);
        assert_eq!(ed.selection, vec![Selection::Symbol(id)]);
        // A result naming nothing on the page selects nothing.
        show_check_result(&mut ed, &o.project.pages[1], 1, Some("gone".into()));
        assert_eq!((ed.page, ed.panel), (1, None));
        assert!(ed.selection.is_empty());
    }

    #[test]
    fn a_picked_rail_or_duct_stays_picked_after_a_sync_and_delete_takes_it() {
        use wc_core::panel::{Panel, PanelItem};
        let rail = |y: f64| PanelItem::Rail {
            at: wc_core::Point::new(20.0, y),
            length: 560.0,
        };
        let duct = PanelItem::Duct {
            min: wc_core::Point::new(0.0, 0.0),
            max: wc_core::Point::new(600.0, 60.0),
        };
        let (_tmp, mut o) = crate::state::tests::project();
        let mut panel = Panel::new("panel1", "Panel 1", 600.0, 800.0);
        panel.items = vec![duct.clone(), rail(150.0), rail(300.0)];
        o.project.panels.push(panel);
        let mut ed = Editor::default();
        ed.panel = Some(0);
        for picked in [1, 0] {
            ed.panel_pick = Some(picked);
            // A sync that changed nothing keeps the pick.
            let Some((id, pick)) = panel_pick_before(&ed, &o.project) else {
                unreachable!("a panel is shown")
            };
            follow_panel_pick(&mut ed, &o.project, &id, pick.as_ref());
            assert_eq!((ed.panel, ed.panel_pick), (Some(0), Some(picked)));
        }
        // Delete then takes the picked item off in one undo step.
        let steps = o.undo_steps();
        let (Some(pi), Some(item)) = (ed.panel, ed.panel_pick.take()) else {
            unreachable!("the duct is picked")
        };
        assert!(o.delete_panel_item(pi, item));
        assert_eq!(o.undo_steps(), steps + 1);
        assert_eq!(o.project.panels[0].items, vec![rail(150.0), rail(300.0)]);

        // Another person put a duct first: the same rail is found at its new place.
        ed.panel_pick = Some(1);
        let pick = panel_pick_before(&ed, &o.project).and_then(|(_, p)| p);
        o.project.panels[0].items.insert(0, duct.clone());
        follow_panel_pick(&mut ed, &o.project, "panel1", pick.as_ref());
        assert_eq!(ed.panel_pick, Some(2));
        // The rail was moved or removed by the other person: nothing picked.
        o.project.panels[0].items[2] = rail(310.0);
        follow_panel_pick(&mut ed, &o.project, "panel1", pick.as_ref());
        assert_eq!(ed.panel_pick, None);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod menu_action_tests {
    use super::*;

    /// An app on a test project with one symbol placed and selected on the first page.
    fn app() -> (tempfile::TempDir, App, String) {
        let (tmp, mut open) = crate::state::tests::project();
        let id = open.place(0, "wc.coil", wc_core::Point::new(90.0, 60.0)).unwrap();
        let mut ed = Editor::default();
        ed.selection = vec![Selection::Symbol(id.clone())];
        let app = App {
            prefs: Prefs::default(),
            open: Some(open),
            ed,
            chrome: Default::default(),
            panels: Default::default(),
            dialog: None,
            clipboard: Default::default(),
            copied_text: None,
            applied_theme: crate::theme::Mode::Light,
            assistant: Default::default(),
            open_url: Vec::new(),
            logged: Default::default(),
            log_instead: None,
            share: Default::default(),
            symbol_editor: None,
            find: None,
            project_manager: None,
            pending: None,
            pending_for: None,
            strip_editor: None,
            library_manager: None,
            library_syncs: Default::default(),
            show_layers: false,
            live: Default::default(),
            check_follows_live: false,
            fetch: None,
            importing: None,
            printing: None,
            printer_lookup: None,
            zipping: None,
            unarchived: None,
            after_typed: Vec::new(),
            closing: Closing::No,
            title: String::new(),
            after_open: None,
            preview_behind: None,
            dock_gen: 0,
            float_unsaved: None,
            float_moved: Default::default(),
            float_place: Default::default(),
            float_opened: Default::default(),
            float_typing: false,
            float_keys: Vec::new(),
            editing: Default::default(),
        };
        (tmp, app, id)
    }

    fn rotation(a: &App, id: &str) -> wc_core::geom::Rotation {
        let open = a.open.as_ref().unwrap();
        open.project.pages[0]
            .symbols
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .rotation
    }

    /// Runs one frame of the dialogs with these events.
    fn dialog_frame(a: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| a.dialogs(ctx),
        );
    }

    #[test]
    fn the_library_manager_opens_for_the_open_project_and_closes_with_it() {
        let (_tmp, mut a, _) = app();
        a.ed.menu_action = Some(Action::LibraryManager);
        a.run_menu_action();
        let dir = a.open.as_ref().map(|o| o.dir.clone());
        assert!(dir.is_some());
        assert_eq!(a.library_manager.as_ref().and_then(|m| m.owner.clone()), dir);
        // Another project in its place closes the window.
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        if let Some(m) = a.library_manager.as_mut() {
            m.owner = Some(std::path::PathBuf::from("elsewhere"));
        }
        let _ = ctx.run(egui::RawInput::default(), |ctx| a.library_manager_window(ctx));
        assert!(a.library_manager.is_none());
    }

    /// Runs frames of the library sync polling until a sync finished (or 5 s went by).
    fn wait_for_library_syncs(a: &mut App, ctx: &egui::Context) {
        for _ in 0..500 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| a.poll_library_syncs(ctx));
            if !a.library_syncs.any() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn a_sync_survives_the_library_manager_closing_and_its_outcome_is_reported() {
        let (_tmp, mut a, _) = app();
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let Some(open) = a.open.as_mut() else { unreachable!() };
        open.project.meta.libraries.push(wc_core::project::LibrarySource {
            name: "shop".into(),
            kind: "git".into(),
            location: "https://example.com/shop.git".into(),
            reference: None,
        });
        let dir = open.dir.clone();
        let k = open.project.meta.libraries.len() - 1;
        a.ed.menu_action = Some(Action::LibraryManager);
        a.run_menu_action();
        // A sync of shop runs (held until `go`), started from the window.
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let started = a.library_syncs.start_with("shop", dir.clone(), move || {
            let _ = wait.recv();
            Err("the server said no".into())
        });
        assert!(started.is_ok());
        // Closed and opened again, the window still knows it runs: Sync is refused.
        a.library_manager = None;
        a.ed.menu_action = Some(Action::LibraryManager);
        a.run_menu_action();
        let (Some(m), Some(open)) = (a.library_manager.as_mut(), a.open.as_ref()) else {
            unreachable!()
        };
        m.start_sync(open, k, &mut a.library_syncs);
        assert!(m.message.contains("syncing already"), "{}", m.message);

        // Closed while it runs: its outcome reaches the main window's message line.
        a.library_manager = None;
        let _ = go.send(());
        wait_for_library_syncs(&mut a, &ctx);
        assert_eq!(a.ed.message, "shop was not synced: the server said no");

        // With the window open for the project, the outcome shows there.
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let started = a.library_syncs.start_with("shop", dir, move || {
            let _ = wait.recv();
            Ok("shop: updated".into())
        });
        assert!(started.is_ok());
        a.ed.menu_action = Some(Action::LibraryManager);
        a.run_menu_action();
        let _ = go.send(());
        wait_for_library_syncs(&mut a, &ctx);
        assert_eq!(
            a.library_manager.as_ref().map(|m| m.message.as_str()),
            Some("Synced: shop: updated")
        );
    }

    #[test]
    fn escape_cancels_the_racks_form_once_and_is_the_symbol_editors_while_it_draws() {
        let (_tmp, mut a, _) = app();
        let ctx = egui::Context::default();
        a.ed.menu_action = Some(Action::PlcRacks);
        a.run_menu_action();
        assert!(matches!(a.dialog, Some(Dialog::Racks { .. })));
        // The symbol editor drawing a shape takes the Escape: the form stays.
        let mut ed = symbol_editor::SymbolEditor::new(Vec::new());
        ed.set_tool(symbol_editor::Tool::Line);
        ed.click(wc_core::Point::new(0.0, 0.0));
        assert!(ed.drawing_shape());
        a.symbol_editor = Some(ed);
        dialog_frame(&mut a, &ctx, vec![super::escape_tests::key(false)]);
        assert!(matches!(a.dialog, Some(Dialog::Racks { .. })));
        // Escape still held: its key repeat does not cancel the form either.
        a.symbol_editor = None;
        dialog_frame(&mut a, &ctx, vec![super::escape_tests::key(true)]);
        assert!(matches!(a.dialog, Some(Dialog::Racks { .. })));
        // Released and pressed again, with nothing half drawn, Escape cancels the form.
        let release = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        dialog_frame(&mut a, &ctx, vec![release]);
        assert!(matches!(a.dialog, Some(Dialog::Racks { .. })));
        dialog_frame(&mut a, &ctx, vec![super::escape_tests::key(false)]);
        assert!(a.dialog.is_none());
    }

    #[test]
    fn rotate_picked_in_the_menu_turns_the_selected_symbol() {
        let (_tmp, mut a, id) = app();
        assert_eq!(rotation(&a, &id), wc_core::geom::Rotation::R0);
        a.ed.menu_action = Some(Action::Rotate);
        a.run_menu_action();
        assert_eq!(rotation(&a, &id), wc_core::geom::Rotation::R90);
        assert!(a.ed.menu_action.is_none(), "run once");
        assert!(a.open.as_ref().unwrap().can_undo());
    }

    #[test]
    fn duplicate_picked_in_the_menu_copies_the_selected_symbol() {
        let (_tmp, mut a, id) = app();
        a.ed.menu_action = Some(Action::Duplicate);
        a.run_menu_action();
        let symbols = &a.open.as_ref().unwrap().project.pages[0].symbols;
        assert_eq!(symbols.len(), 2, "{symbols:?}");
        assert_eq!(a.ed.message, "Duplicated 1 item.");
        assert!(!a.ed.selection.contains(&Selection::Symbol(id)), "the copy is selected");
        assert!(a.open.as_mut().unwrap().undo());
        assert_eq!(a.open.as_ref().unwrap().project.pages[0].symbols.len(), 1);
    }

    #[test]
    fn undo_and_redo_keep_the_panel_and_its_picked_device() {
        use wc_core::panel::{Panel, PanelItem};
        let device = |tag: &str, x: f64| PanelItem::Device {
            tag: wc_core::DeviceTag::parse(tag).unwrap(),
            at: wc_core::Point::new(x, 0.0),
            width: 10.0,
            height: 10.0,
            rotation: wc_core::geom::Rotation::R0,
        };
        let (_tmp, mut a, _) = app();
        let mut panel = Panel::new("panel2", "Panel 2", 600.0, 800.0);
        panel.items = vec![device("-A1", 0.0), device("-B1", 30.0)];
        a.open.as_mut().unwrap().project.panels.push(panel);
        a.ed.selection.clear();
        a.ed.panel = Some(0);
        // Delete device A, then pick device B.
        a.ed.panel_pick = Some(0);
        a.ed.menu_action = Some(Action::Delete);
        a.run_menu_action();
        assert_eq!(
            a.open.as_ref().unwrap().project.panels[0].items,
            vec![device("-B1", 30.0)]
        );
        a.ed.panel_pick = Some(0);
        // A new panel sorted first, so the shown one moves in the list after Undo and Redo.
        a.open
            .as_mut()
            .unwrap()
            .project
            .panels
            .insert(0, Panel::new("panel1", "Panel 1", 10.0, 10.0));
        a.ed.panel = Some(1);
        // Undo brings A back in front of B: B stays picked, on the same panel.
        a.ed.menu_action = Some(Action::Undo);
        a.run_menu_action();
        let o = a.open.as_ref().unwrap();
        assert_eq!(o.project.panels.len(), 1);
        assert_eq!((a.ed.panel, a.ed.panel_pick), (Some(0), Some(1)));
        // Redo takes A off again and brings back the first panel: still panel 2, still B.
        a.ed.menu_action = Some(Action::Redo);
        a.run_menu_action();
        assert_eq!((a.ed.panel, a.ed.panel_pick), (Some(1), Some(0)));
        assert_eq!(
            a.open.as_ref().unwrap().project.panels[1].items,
            vec![device("-B1", 30.0)]
        );
    }

    #[test]
    fn undo_and_redo_keep_showing_the_same_page() {
        let (_tmp, mut a, _) = app();
        let id = |a: &App| a.open.as_ref().unwrap().project.pages[a.ed.page].id.clone();
        // Two ordinary pages: the cover page stays first and nothing moves past it.
        a.open.as_mut().unwrap().project.pages[0].cover = false;
        // Page 2 moves up to first place, and stays shown.
        a.ed.page = 1;
        let moved = id(&a);
        a.ed.menu_action = Some(Action::PageUp);
        a.run_menu_action();
        assert_eq!((a.ed.page, id(&a)), (0, moved.clone()));
        // Undo puts it back in second place: it is still the page shown.
        a.ed.menu_action = Some(Action::Undo);
        a.run_menu_action();
        assert_eq!((a.ed.page, id(&a)), (1, moved.clone()));
        a.ed.menu_action = Some(Action::Redo);
        a.run_menu_action();
        assert_eq!((a.ed.page, id(&a)), (0, moved));
        // A page the undo takes away is no longer shown: a page that is there is.
        a.ed.menu_action = Some(Action::AddPage);
        a.run_menu_action();
        assert_eq!(a.ed.page, 2);
        a.ed.menu_action = Some(Action::Undo);
        a.run_menu_action();
        assert_eq!(a.ed.page, 1);
    }

    /// Page > Save page as macro saves the whole page, kept where it is (#1912); an empty page
    /// says why nothing opens.
    #[test]
    fn save_page_as_macro_saves_every_item_on_the_page() {
        let (_tmp, mut a, id) = app();
        a.ed.selection.clear();
        a.ed.page = 0;
        a.ed.menu_action = Some(Action::SavePageMacro);
        a.run_menu_action();
        let shown = match &a.dialog {
            Some(Dialog::SaveMacro { clip, page, .. }) => Some((clip.symbols.len(), page.clone())),
            _ => None,
        };
        let page_id = a.open.as_ref().unwrap().project.pages[0].id.clone();
        assert_eq!(shown, Some((1, Some(page_id))), "{}", a.ed.message);
        let path = a.open.as_mut().unwrap().save_page_macro(0, "Whole page", "").unwrap();
        let m = wc_core::macros::read_macro(&path).unwrap();
        assert_eq!(m.anchor, wc_core::Point::new(0.0, 0.0));
        let open = a.open.as_ref().unwrap();
        let on_page = open.project.pages[0].symbols.iter().find(|s| s.id == id).unwrap().at;
        assert_eq!(m.symbols[0].at, on_page);
        assert!(a.open.as_mut().unwrap().save_page_macro(0, "  ", "").is_err());
        // A page with nothing on it opens no dialog and says why.
        a.dialog = None;
        a.ed.menu_action = Some(Action::AddPage);
        a.run_menu_action();
        a.ed.menu_action = Some(Action::SavePageMacro);
        a.run_menu_action();
        assert!(a.dialog.is_none());
        assert!(
            a.ed.message.contains("has no symbols, wires or drawings"),
            "{}",
            a.ed.message
        );
    }

    #[test]
    fn new_and_duplicate_page_show_the_page_not_the_panel() {
        let (_tmp, mut a, _) = app();
        a.open
            .as_mut()
            .unwrap()
            .project
            .panels
            .push(wc_core::panel::Panel::new("panel1", "Panel 1", 600.0, 800.0));
        for action in [Action::AddPage, Action::DuplicatePage] {
            a.ed.panel = Some(0);
            a.ed.panel_pick = Some(0);
            // A device drag still held in the panel view ends with it.
            a.ed.panel_drag = Some((
                wc_core::geom::Point::new(0.0, 0.0),
                None,
                wc_core::panel::PanelItem::Rail {
                    at: wc_core::geom::Point::new(0.0, 0.0),
                    length: 10.0,
                },
            ));
            let pages = a.open.as_ref().unwrap().project.pages.len();
            a.ed.menu_action = Some(action);
            a.run_menu_action();
            assert_eq!(
                a.open.as_ref().unwrap().project.pages.len(),
                pages + 1,
                "{action:?} adds a page"
            );
            assert_eq!(
                (a.ed.panel, a.ed.panel_pick),
                (None, None),
                "{action:?} closes the panel view"
            );
            assert!(a.ed.panel_drag.is_none(), "{action:?} ends a panel drag");
            assert_eq!(
                a.open.as_ref().unwrap().project.pages[a.ed.page].number,
                (pages + 1).to_string()
            );
        }
    }

    #[test]
    fn rotate_picked_in_the_menu_on_a_held_page_changes_nothing() {
        let (_tmp, mut a, id) = app();
        let page_id = a.open.as_ref().unwrap().project.pages[0].id.clone();
        a.ed.held_by.insert(page_id, "Kim".into());
        let before = a.open.as_ref().unwrap().project.pages[0].clone();
        a.ed.menu_action = Some(Action::Rotate);
        a.run_menu_action();
        assert_eq!(rotation(&a, &id), wc_core::geom::Rotation::R0);
        assert_eq!(a.open.as_ref().unwrap().project.pages[0], before);
        assert!(a.ed.message.contains("Kim has this page open"), "{}", a.ed.message);
        assert!(a.ed.menu_action.is_none());
    }

    /// The status the menus and the ribbon show for `a`: (pressed, usable).
    fn shows(app: &App, a: Action) -> (bool, bool) {
        use chrome::Status;
        let status = StatusView {
            open: app.open.as_ref(),
            ed: &app.ed,
            prefs: &app.prefs,
            clipboard: &app.clipboard,
            sharing: false,
            share_undo: false,
            share_redo: false,
            show_layers: app.show_layers,
            symbol_editor: None,
        };
        (status.active(a), status.enabled(a))
    }

    /// View > Dockable panels shows and hides each side panel; a hidden one keeps its side and
    /// width, and its toggle shows whether it is shown (#2034).
    #[test]
    fn each_side_panel_is_shown_and_hidden_from_the_view_menu() {
        let (_tmp, mut a, _) = app();
        for (act, pane) in [
            (Action::PanePages, dock::Pane::Pages),
            (Action::PanePanels, dock::Pane::Panels),
            (Action::PaneDevices, dock::Pane::Devices),
            (Action::PaneSymbols, dock::Pane::Symbols),
            (Action::PaneProperties, dock::Pane::Properties),
            (Action::PaneComments, dock::Pane::Comments),
        ] {
            let before = *a.prefs.dock.pane(pane);
            assert!(before.shown);
            assert_eq!(shows(&a, act), (true, true), "{act:?}");
            a.run(act);
            assert!(!a.prefs.dock.pane(pane).shown, "{act:?}");
            assert!(!a.prefs.dock.column(before.side).contains(&pane), "{act:?}");
            assert_eq!(shows(&a, act), (false, true), "{act:?}");
            a.run(act);
            assert_eq!(*a.prefs.dock.pane(pane), before, "{act:?} keeps its side and width");
        }
        // The layer list and the assistant are toggled there too.
        a.run(Action::Layers);
        a.run(Action::Assistant);
        assert!(a.show_layers && a.prefs.show_layers && a.prefs.show_assistant);
    }

    /// A panel header's menu moves a panel to the other side or hides it; the assistant moves
    /// from its own (#2034).
    #[test]
    fn a_panel_header_moves_a_panel_to_the_other_side() {
        let (_tmp, mut a, _) = app();
        let before = a.dock_gen;
        a.apply_dock_cmd(dock::DockCmd::MoveTo(dock::Pane::Symbols, dock::Side::Left));
        assert_eq!(a.prefs.dock.symbols.side, dock::Side::Left);
        assert!(a.prefs.dock.column(dock::Side::Left).contains(&dock::Pane::Symbols));
        assert_ne!(a.dock_gen, before, "the columns open at their kept widths");
        a.apply_dock_cmd(dock::DockCmd::Hide(dock::Pane::Pages));
        assert!(!a.prefs.dock.pages.shown);
        a.apply_dock_cmd(dock::DockCmd::MoveAssistant(dock::Side::Left));
        assert_eq!(a.prefs.dock.assistant_side, dock::Side::Left);
    }

    /// Float in own window takes a panel out of its column into a window of its own (inside the
    /// main one where only one window can open, as here), and Dock puts it back (#2135).
    #[test]
    fn a_panel_floats_in_a_window_of_its_own_and_docks_again() -> Result<(), String> {
        let (_tmp, mut a, _) = app();
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let frame = |a: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 700.0))),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                let plan = a.dock_plan(ctx);
                let mut actions = Vec::new();
                a.dock_columns(ctx, &plan, &mut actions);
                a.float_windows(ctx, &mut actions);
            });
            // Where the Symbols heading is painted, and in which layer.
            out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "SYMBOLS" => Some(c.clip_rect.center().x),
                _ => None,
            })
        };
        let docked = frame(&mut a).ok_or("the Symbols panel is not drawn")?;
        assert!(docked > 1200.0, "docked on the right: {docked}");
        let before = a.dock_gen;
        a.apply_dock_cmd(dock::DockCmd::Float(dock::Pane::Symbols));
        assert!(a.prefs.dock.symbols.floating);
        assert_ne!(a.dock_gen, before, "the column opens without it");
        assert!(a.ed.message.contains("window of its own"), "{}", a.ed.message);
        assert!(!a.prefs.dock.column(dock::Side::Right).contains(&dock::Pane::Symbols));
        let _ = frame(&mut a);
        let floating = frame(&mut a).ok_or("the floating Symbols panel is not drawn")?;
        assert!(
            floating < 1200.0,
            "in a window of its own, not the right column: {floating}"
        );
        // Its menu docks it on either side.
        a.apply_dock_cmd(dock::DockCmd::MoveTo(dock::Pane::Symbols, dock::Side::Left));
        assert!(!a.prefs.dock.symbols.floating);
        assert!(a.prefs.dock.column(dock::Side::Left).contains(&dock::Pane::Symbols));
        let _ = frame(&mut a);
        let left = frame(&mut a).ok_or("not drawn docked again")?;
        assert!(left < 400.0, "docked on the left: {left}");
        // Floating again; Restore panel layout puts an open window at the layout's place.
        a.apply_dock_cmd(dock::DockCmd::Float(dock::Pane::Symbols));
        let _ = frame(&mut a);
        assert!(a.float_opened.contains_key(&dock::Pane::Symbols));
        let mut l = a.prefs.panel_layout();
        l.dock.symbols.keep_float_window(Some([70.0, 80.0]), None);
        a.apply_panel_layout(l);
        assert!(a.float_opened.is_empty(), "built again from the restored place");
        // And told to go there once, even when the builder equals the one it opened with.
        assert_eq!(a.float_place, [dock::Pane::Symbols].into());
        let _ = frame(&mut a);
        assert!(a.float_place.is_empty(), "once");
        assert_eq!(
            float_place_commands(&a.prefs.dock.symbols, 2.0),
            [
                egui::ViewportCommand::InnerSize(egui::vec2(dock::FLOAT_SIZE[0], dock::FLOAT_SIZE[1]) / 2.0),
                egui::ViewportCommand::OuterPosition(egui::pos2(35.0, 40.0)),
            ]
        );
        // While an import runs, the floating window closes; the panel stays floating.
        let (job, _running) = imports::Job::running("plan.edz", _tmp.path());
        a.importing = Some(Importing {
            job,
            kind: imports::Kind::Eplan,
            file: _tmp.path().join("plan.edz"),
            lib: None,
            target: None,
            made: None,
        });
        assert_eq!(frame(&mut a), None, "nothing to edit while importing");
        assert!(a.prefs.dock.symbols.floating);
        a.importing = None;
        assert!(frame(&mut a).is_some());
        // Comments floating on a page without comments opens no window, and stays floating.
        a.apply_dock_cmd(dock::DockCmd::Float(dock::Pane::Comments));
        let _ = frame(&mut a);
        assert!(!a.float_opened.contains_key(&dock::Pane::Comments));
        assert!(a.prefs.dock.comments.floating);
        Ok(())
    }

    /// A terminate from the Dock, a logout or a shutdown restores and focuses the main window
    /// before asking it to close, so the unsaved-changes question is seen (#2154 review).
    #[test]
    fn a_terminate_restores_the_main_window_and_asks_it_to_close() {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), terminate_as_close);
        let commands = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        assert_eq!(
            commands,
            [
                egui::ViewportCommand::Minimized(false),
                egui::ViewportCommand::Focus,
                egui::ViewportCommand::Close,
            ]
        );
    }

    /// A save, close or exit waits a frame for a value typed in a floating panel's own window,
    /// as for one in the main window (#2153 review).
    #[test]
    fn an_exit_waits_for_a_value_typed_in_a_floating_window() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let mut actions = vec![Action::Exit];
            assert!(wait_for_typed_value(ctx, &mut actions, false).is_empty());
            assert_eq!(actions, [Action::Exit]);
            assert_eq!(wait_for_typed_value(ctx, &mut actions, true), [Action::Exit]);
            assert!(actions.is_empty());
        });
    }

    /// Save panel layout keeps the layout, Restore brings it back and Reset goes back to the
    /// built-in one (#2034).
    #[test]
    fn the_panel_layout_is_saved_restored_and_reset() {
        let (_tmp, mut a, _) = app();
        // Nothing saved yet: Restore is greyed out and changes nothing.
        assert_eq!(shows(&a, Action::RestorePanelLayout), (false, false));
        a.run(Action::RestorePanelLayout);
        assert_eq!(a.prefs.dock, dock::Dock::default());
        // A layout of one's own, saved.
        a.prefs.dock.move_to(dock::Pane::Properties, dock::Side::Left);
        a.prefs.dock.set_column_width(dock::Side::Left, 333.0);
        a.apply_dock_cmd(dock::DockCmd::Float(dock::Pane::Comments));
        a.prefs
            .dock
            .comments
            .keep_float_window(Some([50.0, 60.0]), Some([300.0, 400.0]));
        a.run(Action::PaneDevices);
        a.run(Action::Layers);
        a.run(Action::SavePanelLayout);
        let saved = a.prefs.panel_layout();
        assert_eq!(a.prefs.saved_layout, Some(saved));
        assert_eq!(shows(&a, Action::RestorePanelLayout), (false, true));
        // Reset: the built-in layout, the saved one is still kept.
        let before = a.dock_gen;
        a.run(Action::ResetPanelLayout);
        assert_eq!(a.prefs.panel_layout(), dock::PanelLayout::default());
        assert!(!a.show_layers, "the layer list closes with the built-in layout");
        assert_ne!(a.dock_gen, before);
        assert_eq!(a.prefs.saved_layout, Some(saved));
        // Restore: the saved one is back, widths and all.
        a.run(Action::RestorePanelLayout);
        assert_eq!(a.prefs.panel_layout(), saved);
        assert_eq!(a.prefs.dock.properties.side, dock::Side::Left);
        assert_eq!(a.prefs.dock.column_width(dock::Side::Left), Some(333.0));
        assert!(!a.prefs.dock.devices.shown);
        assert!(a.show_layers);
        // The floating window too, with its place and size (#2135).
        assert_eq!(a.prefs.dock.floating(), [dock::Pane::Comments]);
        assert_eq!(a.prefs.dock.comments.float_at, Some([50.0, 60.0]));
        a.run(Action::ResetPanelLayout);
        assert_eq!(a.prefs.dock.floating(), [], "Reset docks every panel");
    }

    /// Picking a comment, adding one or selecting an item while the Properties panel is hidden
    /// shows that panel again, on its side and at its width, so the pick is not lost (#2034).
    #[test]
    fn a_pick_shows_the_hidden_properties_panel_again() {
        let (_tmp, mut a, id) = app();
        a.ed.selection.clear();
        a.prefs.dock.move_to(dock::Pane::Properties, dock::Side::Left);
        a.prefs.dock.set_column_width(dock::Side::Left, 333.0);
        a.run(Action::PaneProperties);
        let hidden = a.prefs.dock.properties;
        assert!(!hidden.shown);
        a.show_hidden_editor();
        assert!(!a.prefs.dock.properties.shown, "nothing picked: stays hidden");
        // A comment picked in the Comments panel, or one just added.
        a.ed.comment = Some("C1".into());
        a.show_hidden_editor();
        let shown = a.prefs.dock.properties;
        assert!(shown.shown);
        assert_eq!((shown.side, shown.width), (hidden.side, hidden.width));
        assert!(a.ed.message.contains("Properties"), "{}", a.ed.message);
        // Hidden again with the same comment picked: it stays hidden.
        a.run(Action::PaneProperties);
        a.show_hidden_editor();
        assert!(!a.prefs.dock.properties.shown);
        // A symbol selected on the sheet.
        a.ed.comment = None;
        a.show_hidden_editor();
        assert!(!a.prefs.dock.properties.shown, "a pick taken away shows nothing");
        a.ed.selection = vec![Selection::Symbol(id)];
        a.show_hidden_editor();
        assert!(a.prefs.dock.properties.shown);
    }

    /// One frame of the side panels in a window `width` points wide; returns the width the
    /// canvas is left.
    fn dock_frame(a: &mut App, ctx: &egui::Context, width: f32) -> f32 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.0))),
            ..Default::default()
        };
        let mut canvas = 0.0;
        let _ = ctx.run(input, |ctx| {
            let plan = a.dock_plan(ctx);
            a.assistant_panel(ctx, plan.widths[0], plan.squeezed[0]);
            let mut actions = Vec::new();
            a.dock_columns(ctx, &plan, &mut actions);
            canvas = ctx.available_rect().width();
        });
        canvas
    }

    /// A narrow window leaves the canvas room by narrowing or leaving out columns for the
    /// frame, and never keeps the narrowed widths: a wide window draws them as kept (#2034).
    #[test]
    fn a_narrow_window_leaves_the_canvas_room_and_keeps_the_widths() {
        let (_tmp, mut a, _) = app();
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        a.prefs.show_assistant = true;
        let kept = a.prefs.dock;
        for _ in 0..3 {
            assert!(dock_frame(&mut a, &ctx, 1600.0) > 600.0);
        }
        for width in [1000.0, 800.0, 640.0, 500.0] {
            for _ in 0..3 {
                let canvas = dock_frame(&mut a, &ctx, width);
                assert!(canvas >= dock::MIN_CANVAS - 1.0, "{width}: canvas {canvas}");
            }
            assert_eq!(a.prefs.dock, kept, "{width}: the kept widths stay");
        }
        // Wide again: the columns are back at their kept widths.
        let canvas = dock_frame(&mut a, &ctx, 1600.0);
        let _ = dock_frame(&mut a, &ctx, 1600.0);
        assert_eq!(a.prefs.dock, kept);
        let want = 1600.0 - kept.assistant_width - dock::LEFT_WIDTH - dock::RIGHT_WIDTH;
        assert!(
            (canvas - want).abs() < 2.0,
            "{canvas}: the columns take their kept room again"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod import_folder_tests {
    use super::*;

    #[test]
    fn a_blank_library_field_is_refused_not_taken_as_the_projects_folder() {
        let blank = prefs::FolderField::typed("  ".to_owned());
        assert!(typed_library(true, &blank).is_err());
        // Not asked: the field is not read at all.
        assert_eq!(typed_library(false, &blank), Ok(None));
        let typed = prefs::FolderField::typed("parts".to_owned());
        assert!(matches!(typed_library(true, &typed), Ok(Some(_))));
    }

    #[test]
    fn a_new_folder_chosen_for_parts_is_declared_and_a_listed_one_is_not() {
        let t = tempfile::tempdir().unwrap();
        let project = t.path().join("proj");
        let listed = project.join("library");
        let other = t.path().join("vendor");
        std::fs::create_dir_all(&listed).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let declared = vec![wc_core::project::LibrarySource {
            name: "vendor".into(),
            kind: "folder".into(),
            location: "library".into(),
            reference: None,
        }];
        // Listed already (relative to the project): nothing to add.
        assert_eq!(new_folder_source(&project, &listed, &declared), None);
        // New: added as a folder source, its name made unique among the declared ones.
        let got = new_folder_source(&project, &other, &declared).unwrap();
        assert_eq!(got.kind, "folder");
        assert_eq!(got.name, "vendor-2");
        assert_eq!(Path::new(&got.location), other.as_path());
    }
}

#[cfg(test)]
mod import_view_control_tests {
    use super::*;

    /// The import window's view controls read as on exactly when their toolbar buttons and menu
    /// items do: a shown grid and the dark theme too, not only an open layer list.
    #[test]
    fn the_import_window_view_controls_show_the_state_the_menu_shows() {
        let ed = Editor::default();
        let clipboard = edit::Clipboard::default();
        for (grid, dark, layers) in [
            (false, false, false),
            (true, true, true),
            (true, false, false),
            (false, true, true),
        ] {
            let prefs = Prefs {
                show_grid: grid,
                theme: if dark { theme::Mode::Dark } else { theme::Mode::Light },
                ..Prefs::default()
            };
            let status = StatusView {
                open: None,
                ed: &ed,
                prefs: &prefs,
                clipboard: &clipboard,
                sharing: false,
                share_undo: false,
                share_redo: false,
                show_layers: layers,
                symbol_editor: None,
            };
            for a in IMPORT_VIEW_CONTROLS {
                assert_eq!(
                    import_view_control_on(*a, &prefs, layers),
                    chrome::Status::active(&status, *a),
                    "{a:?} with grid {grid}, dark {dark}, layers {layers}"
                );
            }
        }
    }
}
