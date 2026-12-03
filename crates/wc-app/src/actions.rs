//! Every command in one registry, so the classic toolbars, the ribbon and the menus all show
//! the same actions with the same icons, labels and shortcuts.

use crate::icons::Icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    NewProject,
    Open,
    /// File > Open archive: a SolidWorks Electrical or EPLAN project file as a new project.
    OpenArchive,
    /// File > Archive project: the open project folder as one zip file (#2036).
    ArchiveProject,
    /// File > Unarchive: a project zip into a new folder next to it (#2036).
    Unarchive,
    /// File > Unarchive and open: as Unarchive, then the project opens (#2036).
    UnarchiveOpen,
    ProjectProps,
    PotentialSpecs,
    Translations,
    Save,
    SaveAs,
    SaveAsTemplate,
    /// File > Recent projects: a list of the projects opened lately to pick one from.
    OpenRecent,
    /// File > Project manager: a table of the recent projects and of every project in the
    /// projects folders, to filter, sort and open from.
    ProjectManager,
    /// File > Close project: back to the start screen.
    CloseProject,
    /// File > Exit: close the window.
    Exit,
    Undo,
    Redo,
    Select,
    PlaceSymbol,
    DrawWire,
    InsertMacro,
    /// Insert > Picture: a PNG or JPEG placed among the page's drawings (#2104).
    InsertPicture,
    SaveMacro,
    TextTool,
    LineTool,
    RectTool,
    CircleTool,
    ArcTool,
    PolylineTool,
    DimensionTool,
    CloudTool,
    RevisionTableTool,
    BlackBoxTool,
    Delete,
    Rotate,
    Mirror,
    Copy,
    Cut,
    Paste,
    Duplicate,
    SelectAll,
    Find,
    AddPage,
    CoverPage,
    PageTemplate,
    DuplicatePage,
    SavePageMacro,
    RenumberPages,
    PageProps,
    PageUp,
    PageDown,
    NewPageFolder,
    MovePageToFolder,
    RenamePageFolder,
    PrevPage,
    NextPage,
    /// View > Go to page: open a page by its number or a part of its title.
    GoToPage,
    DeletePage,
    NewPanel,
    NewDoorPanel,
    ArrangePanel,
    DeletePanel,
    CopyPanel,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    /// View > Zoom to area: drag a rectangle, and the view fits it.
    ZoomArea,
    /// View > Pan: the primary button pans until Escape.
    PanTool,
    ToggleGrid,
    /// View > Snap: clicks and drags snap to the snap step, or not.
    ToggleSnap,
    /// View > Orthomode: lines and other graphics drawn on the canvas go horizontal or vertical.
    ToggleOrtho,
    /// View > Object snap: drawing clicks catch pins and graphic endpoints, midpoints and centres.
    ToggleObjectSnap,
    /// View > Line weights: page lines drawn at their widths, or all thin (the canvas only).
    ToggleLineWeights,
    /// View > Parameters: the snap step, the grid spacing and the object snap kinds.
    Parameters,
    Layers,
    ToggleAutoWire,
    LibraryManager,
    LibraryStatus,
    LibraryUpdate,
    NewSymbol,
    EditSymbol,
    ImportSymbols,
    ExportPdf,
    /// File > Print: the chosen pages to the printer (#2075).
    Print,
    /// File > Page setup: the sheet, its turn and the scale prints use.
    PageSetup,
    /// File > Print setup: the printer prints go to.
    PrintSetup,
    ExportDrawings,
    ExportAml,
    ExportWagoMarking,
    ExportWagoConfigurator,
    ExportCutList,
    ImportWagoConfigurator,
    ImportEplan,
    ImportSwe,
    ImportSweLibrary,
    ImportAml,
    ImportPageDwg,
    ImportPageDxf,
    ImportPlcCsv,
    ImportPdf,
    ImportArchive,
    ImportPartsEdz,
    ImportPartsBmecat,
    ImportPartsCsv,
    TerminalStrips,
    NumberWires,
    Reports,
    PlcRacks,
    Check,
    LiveCheck,
    Commit,
    NewBranch,
    History,
    ShareSession,
    JoinSession,
    CommentTool,
    PageHistory,
    ReportProblem,
    RequestFunction,
    ReportMissing,
    ToggleChrome,
    ToggleTheme,
    Assistant,
    PanePages,
    PanePanels,
    PaneDevices,
    PaneSymbols,
    PaneProperties,
    PaneComments,
    SavePanelLayout,
    RestorePanelLayout,
    ResetPanelLayout,
}

pub struct Info {
    pub label: &'static str,
    pub tip: &'static str,
    pub icon: Icon,
    pub shortcut: &'static str,
}

impl Action {
    /// True for actions that change the page shown: on a page someone else in a shared
    /// session holds they are greyed out and do nothing (see [`Action::edits_page_itself`]).
    pub fn edits_page(self) -> bool {
        matches!(
            self,
            Action::PlaceSymbol
                | Action::DrawWire
                | Action::InsertMacro
                | Action::InsertPicture
                | Action::TextTool
                | Action::LineTool
                | Action::RectTool
                | Action::CircleTool
                | Action::ArcTool
                | Action::PolylineTool
                | Action::DimensionTool
                | Action::CloudTool
                | Action::RevisionTableTool
                | Action::BlackBoxTool
                | Action::Delete
                | Action::Rotate
                | Action::Mirror
                | Action::Cut
                | Action::Paste
                | Action::Duplicate
        ) || self.edits_page_itself()
    }

    /// True for actions on the current page as a whole (its properties, deleting it, moving it
    /// up or down), which a panel shown in its place does not change.
    pub fn edits_page_itself(self) -> bool {
        matches!(
            self,
            Action::PageProps | Action::DeletePage | Action::PageUp | Action::PageDown
        )
    }

    /// Every action, for the assistant's `run_action` tool.
    pub const ALL: &'static [Action] = &[
        Action::NewProject,
        Action::Open,
        Action::OpenArchive,
        Action::ArchiveProject,
        Action::Unarchive,
        Action::UnarchiveOpen,
        Action::ProjectProps,
        Action::Translations,
        Action::Save,
        Action::SaveAs,
        Action::SaveAsTemplate,
        Action::OpenRecent,
        Action::ProjectManager,
        Action::CloseProject,
        Action::Exit,
        Action::Undo,
        Action::Redo,
        Action::Select,
        Action::PlaceSymbol,
        Action::DrawWire,
        Action::InsertMacro,
        Action::InsertPicture,
        Action::SaveMacro,
        Action::TextTool,
        Action::LineTool,
        Action::RectTool,
        Action::CircleTool,
        Action::ArcTool,
        Action::PolylineTool,
        Action::DimensionTool,
        Action::CloudTool,
        Action::RevisionTableTool,
        Action::BlackBoxTool,
        Action::Delete,
        Action::Rotate,
        Action::Mirror,
        Action::Copy,
        Action::Cut,
        Action::Paste,
        Action::Duplicate,
        Action::SelectAll,
        Action::Find,
        Action::AddPage,
        Action::CoverPage,
        Action::PageTemplate,
        Action::DuplicatePage,
        Action::SavePageMacro,
        Action::PageProps,
        Action::RenumberPages,
        Action::PageUp,
        Action::PageDown,
        Action::NewPageFolder,
        Action::MovePageToFolder,
        Action::RenamePageFolder,
        Action::PrevPage,
        Action::NextPage,
        Action::GoToPage,
        Action::DeletePage,
        Action::NewPanel,
        Action::NewDoorPanel,
        Action::ArrangePanel,
        Action::DeletePanel,
        Action::CopyPanel,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomFit,
        Action::ZoomArea,
        Action::PanTool,
        Action::ToggleGrid,
        Action::ToggleSnap,
        Action::ToggleOrtho,
        Action::ToggleObjectSnap,
        Action::ToggleLineWeights,
        Action::Parameters,
        Action::Layers,
        Action::ToggleAutoWire,
        Action::LibraryManager,
        Action::LibraryStatus,
        Action::LibraryUpdate,
        Action::NewSymbol,
        Action::EditSymbol,
        Action::ImportSymbols,
        Action::ExportPdf,
        Action::Print,
        Action::PageSetup,
        Action::PrintSetup,
        Action::ExportDrawings,
        Action::ExportAml,
        Action::ExportWagoMarking,
        Action::ExportWagoConfigurator,
        Action::ExportCutList,
        Action::ImportWagoConfigurator,
        Action::ImportEplan,
        Action::ImportSwe,
        Action::ImportSweLibrary,
        Action::ImportAml,
        Action::ImportPageDwg,
        Action::ImportPageDxf,
        Action::ImportPlcCsv,
        Action::ImportPdf,
        Action::ImportArchive,
        Action::ImportPartsEdz,
        Action::ImportPartsBmecat,
        Action::ImportPartsCsv,
        Action::TerminalStrips,
        Action::NumberWires,
        Action::PotentialSpecs,
        Action::Reports,
        Action::PlcRacks,
        Action::Check,
        Action::LiveCheck,
        Action::Commit,
        Action::NewBranch,
        Action::History,
        Action::ShareSession,
        Action::JoinSession,
        Action::CommentTool,
        Action::PageHistory,
        Action::ToggleChrome,
        Action::ToggleTheme,
        Action::Assistant,
        Action::PanePages,
        Action::PanePanels,
        Action::PaneDevices,
        Action::PaneSymbols,
        Action::PaneProperties,
        Action::PaneComments,
        Action::SavePanelLayout,
        Action::RestorePanelLayout,
        Action::ResetPanelLayout,
        Action::ReportProblem,
        Action::RequestFunction,
        Action::ReportMissing,
    ];

    /// The action's name as the assistant uses it, e.g. `AddPage`.
    pub fn name(self) -> String {
        format!("{self:?}")
    }

    pub fn info(self) -> Info {
        let i = |label, tip, icon, shortcut| Info {
            label,
            tip,
            icon,
            shortcut,
        };
        match self {
            Action::NewProject => i(
                "New project",
                "Create a new project folder (also a git repository)",
                Icon::NewProject,
                "Ctrl+N",
            ),
            Action::Open => i(
                "Open",
                "Open a WiringCraft project (its project.toml), a SolidWorks Electrical archive (.tewzip) or an EPLAN project (.elk, .zip)",
                Icon::Open,
                "Ctrl+O",
            ),
            Action::OpenArchive => i(
                "Open archive",
                "Open a SolidWorks Electrical archive (.tewzip) or an EPLAN project (.elk, or a zip of it) as a new project next to the file",
                Icon::Open,
                "",
            ),
            Action::ArchiveProject => i(
                "Archive project",
                "Save the project as one zip file, without its history, exports and temporary files, to pass on or keep",
                Icon::Archive,
                "",
            ),
            Action::Unarchive => i(
                "Unarchive",
                "Unpack a project zip made with Archive project into a new folder next to the zip",
                Icon::Unarchive,
                "",
            ),
            Action::UnarchiveOpen => i(
                "Unarchive and open",
                "Unpack a project zip made with Archive project into a new folder next to the zip and open it",
                Icon::Unarchive,
                "",
            ),
            Action::ProjectProps => i(
                "Project properties",
                "Edit the project's name, title-block fields, locations and revisions",
                Icon::Properties,
                "",
            ),
            Action::Translations => i(
                "Translations",
                "Translate the project's texts into other languages (translations.toml)",
                Icon::Properties,
                "",
            ),
            Action::Save => i("Save", "Save all changed pages", Icon::Save, "Ctrl+S"),
            Action::SaveAs => i(
                "Save as",
                "Save the project as a copy in a new folder and go on working in the copy",
                Icon::Save,
                "Ctrl+Shift+S",
            ),
            Action::SaveAsTemplate => i(
                "Save as template",
                "Keep the saved project as a template that New project can start from (without its comments, history and exports)",
                Icon::Save,
                "",
            ),
            Action::OpenRecent => i(
                "Recent projects",
                "Open one of the projects opened lately (a folder that is gone shows muted)",
                Icon::History,
                "",
            ),
            Action::ProjectManager => i(
                "Project manager",
                "A table of projects (the recent ones, or all in the projects folders) to filter, sort and open from",
                Icon::Library,
                "",
            ),
            Action::CloseProject => i(
                "Close project",
                "Close the open project and show the start screen; asks first about unsaved changes",
                Icon::CloseProject,
                "Ctrl+W",
            ),
            Action::Exit => i(
                "Exit",
                "Close WiringCraft, as the window's close button does; asks first about unsaved changes",
                Icon::Exit,
                "Ctrl+Q",
            ),
            Action::Undo => i("Undo", "Undo the last change", Icon::Undo, "Ctrl+Z"),
            Action::Redo => i(
                "Redo",
                "Redo the last change you undid (Ctrl+Shift+Z works too)",
                Icon::Redo,
                "Ctrl+Y",
            ),
            Action::Select => i("Select", "Select and move", Icon::Select, "Esc"),
            Action::PlaceSymbol => i(
                "Symbol",
                "Place the symbol chosen in the library picker",
                Icon::Symbol,
                "S",
            ),
            Action::DrawWire => i(
                "Wire",
                "Draw a wire: click a pin or point, then the other end",
                Icon::Wire,
                "W",
            ),
            Action::InsertMacro => i(
                "Macro",
                "Insert a saved group of symbols and wires from the project or the library",
                Icon::Macro,
                "",
            ),
            Action::InsertPicture => i(
                "Picture",
                "Place a PNG or JPEG picture on the page; it is copied into the project",
                Icon::Picture,
                "",
            ),
            Action::SaveMacro => i(
                "Save as macro",
                "Save the selected symbols, wires and drawings as a macro to insert again",
                Icon::Macro,
                "",
            ),
            Action::TextTool => i(
                "Text",
                "Write a text on the sheet: click where it goes",
                Icon::Text,
                "T",
            ),
            Action::CommentTool => i(
                "Comment",
                "Pin a review comment on the sheet: click where it goes",
                Icon::Comment,
                "C",
            ),
            Action::ReportProblem => i(
                "Report a problem…",
                "Something broke or gave a wrong result: write it up on GitHub, where it goes on the todo list",
                Icon::Check,
                "",
            ),
            Action::RequestFunction => i(
                "Request a function…",
                "Ask for something WiringCraft should do: it goes on the todo list on GitHub",
                Icon::Comment,
                "",
            ),
            Action::ReportMissing => i(
                "Something is missing…",
                "A symbol, part, report or setting you expected: it goes on the todo list on GitHub",
                Icon::Library,
                "",
            ),
            Action::PageHistory => i(
                "Page history",
                "Who changed this page, when, and what they changed",
                Icon::PageHistory,
                "",
            ),
            Action::LineTool => i("Line", "Draw a line: click both ends", Icon::Line, "L"),
            Action::RectTool => i("Rectangle", "Draw a rectangle: click two corners", Icon::Rect, ""),
            Action::CircleTool => i(
                "Circle",
                "Draw a circle: click the centre, then a point on it",
                Icon::Circle,
                "",
            ),
            Action::ArcTool => i(
                "Arc",
                "Draw an arc: click the centre, the start and the end (it runs clockwise)",
                Icon::Arc,
                "",
            ),
            Action::PolylineTool => i(
                "Polyline",
                "Draw a polyline: click each point; double-click or Enter ends it, a click on the first point closes it",
                Icon::Polyline,
                "",
            ),
            Action::DimensionTool => i(
                "Dimension",
                "Draw a dimension: click both points to measure, then where the dimension line goes",
                Icon::Dimension,
                "",
            ),
            Action::CloudTool => i(
                "Revision cloud",
                "Draw a revision cloud with the latest revision: click two corners",
                Icon::Cloud,
                "",
            ),
            Action::RevisionTableTool => i(
                "Revision table",
                "Place the page's revision table: click its top-left corner (Delete takes it off)",
                Icon::RevisionTable,
                "",
            ),
            Action::BlackBoxTool => i(
                "Black box",
                "Draw a black box for a device without a symbol: drag its rectangle, click its edges to add connection points, then click inside it (or press Enter) to tag it",
                Icon::BlackBox,
                "",
            ),
            Action::Delete => i("Delete", "Delete the selection", Icon::Delete, "Del"),
            Action::Rotate => i(
                "Rotate",
                "Rotate the selected symbols 90°, the symbol being placed, or the device picked on a panel layout",
                Icon::Rotate,
                "R",
            ),
            Action::Mirror => i(
                "Mirror",
                "Mirror the selected symbols left to right, or the symbol being placed",
                Icon::Mirror,
                "M",
            ),
            Action::Copy => i("Copy", "Copy the selection", Icon::Copy, "Ctrl+C"),
            Action::Cut => i("Cut", "Cut the selection", Icon::Cut, "Ctrl+X"),
            Action::Paste => i(
                "Paste",
                "Paste at the pointer; devices get the next free tags",
                Icon::Paste,
                "Ctrl+V",
            ),
            Action::Duplicate => i(
                "Duplicate",
                "Put a copy of the selection one grid step down and right, selected so it can be moved; devices get the next free tags",
                Icon::Copy,
                "Ctrl+D",
            ),
            Action::SelectAll => i("Select all", "Select everything on this page", Icon::Select, "Ctrl+A"),
            Action::Find => i(
                "Find",
                "Find and replace texts, device tags, wire numbers, potentials and descriptions on every page",
                Icon::Select,
                "Ctrl+F",
            ),
            Action::AddPage => i("New page", "Add a schematic page", Icon::PageAdd, "Ctrl+Shift+N"),
            Action::CoverPage => i(
                "Cover page",
                "Open the cover page and edit the project's name and fields; they show on the cover and every title block",
                Icon::Cover,
                "",
            ),
            Action::PageTemplate => i(
                "Page template",
                "Edit the frame's reference columns and the title block's boxes, shared by every page",
                Icon::Properties,
                "",
            ),
            Action::DuplicatePage => i(
                "Duplicate page",
                "Copy this page; its devices get the next free tags",
                Icon::PageCopy,
                "",
            ),
            Action::SavePageMacro => i(
                "Save page as macro",
                "Save everything on this page as a macro that places it where it is on another page",
                Icon::Macro,
                "",
            ),
            Action::RenumberPages => i(
                "Renumber pages",
                "Number the pages again in their order, with a prefix, start and step of your choice",
                Icon::Properties,
                "",
            ),
            Action::PageProps => i(
                "Page properties",
                "Edit this page's number, title, sheet size and its own title-block values",
                Icon::PageProps,
                "",
            ),
            Action::PageUp => i(
                "Move page up",
                "Swap this page's number with the one before",
                Icon::PageUp,
                "",
            ),
            Action::PageDown => i(
                "Move page down",
                "Swap this page's number with the one after",
                Icon::PageDown,
                "",
            ),
            Action::NewPageFolder => i(
                "New folder...",
                "Put this page in a new folder (book) of the Pages panel",
                Icon::PageAdd,
                "",
            ),
            Action::MovePageToFolder => i(
                "Move to folder",
                "Put this page in one of the folders, or out of every folder",
                Icon::PageProps,
                "",
            ),
            Action::RenamePageFolder => i(
                "Rename folder...",
                "Rename the folder this page is in, on every page in it",
                Icon::Properties,
                "",
            ),
            Action::PrevPage => i("Previous page", "Open the page before this one", Icon::PagePrev, "PgUp"),
            Action::NextPage => i("Next page", "Open the page after this one", Icon::PageNext, "PgDn"),
            Action::GoToPage => i(
                "Go to page",
                "Open a page by its number or a part of its title",
                Icon::PageProps,
                "Ctrl+G",
            ),
            Action::DeletePage => i("Delete page", "Delete this page (asks first)", Icon::PageDelete, ""),
            Action::NewPanel => i(
                "Panel layout",
                "Add a cabinet panel layout: a 600 x 800 mm mounting plate with wire ducts and DIN rails",
                Icon::Panel,
                "",
            ),
            Action::NewDoorPanel => i(
                "Door layout",
                "Add a cabinet door layout: Arrange devices puts the door-mounted parts (push buttons, pilot lights) on it in rows",
                Icon::Panel,
                "",
            ),
            Action::ArrangePanel => i(
                "Arrange devices",
                "Put the devices that have a part and are not on the plate yet onto its DIN rails",
                Icon::Panel,
                "",
            ),
            Action::DeletePanel => i(
                "Delete panel layout",
                "Delete the panel layout shown",
                Icon::PageDelete,
                "",
            ),
            Action::CopyPanel => i(
                "Copy panel layout",
                "A new panel layout with the shown one's plate, rails, ducts, enclosure and location, without its devices",
                Icon::Panel,
                "",
            ),
            Action::ZoomIn => i("Zoom in", "Show the page larger", Icon::ZoomIn, "+"),
            Action::ZoomOut => i("Zoom out", "Show the page smaller", Icon::ZoomOut, "-"),
            Action::ZoomFit => i("Fit page", "Show the whole page", Icon::ZoomFit, "F"),
            Action::ZoomArea => i(
                "Zoom to area",
                "Drag a rectangle round the part of the page to show; the view fits it (Esc cancels)",
                Icon::ZoomArea,
                "Z",
            ),
            Action::PanTool => i(
                "Pan",
                "Drag with the left button to move the view, until Esc (the middle and right buttons always pan)",
                Icon::Pan,
                "P",
            ),
            Action::ToggleGrid => i("Grid", "Show or hide the grid", Icon::Grid, "G"),
            Action::ToggleSnap => i(
                "Snap",
                "Snap clicks and drags to the snap step (set in Parameters), or let them land where the pointer is",
                Icon::Snap,
                "F9",
            ),
            Action::ToggleOrtho => i(
                "Orthomode",
                "Keep lines, polylines and dimensions drawn on the canvas horizontal or vertical (wires are always)",
                Icon::Polyline,
                "F8",
            ),
            Action::ToggleObjectSnap => i(
                "Object snap",
                "Let drawing clicks catch pins and graphic endpoints, midpoints and circle centres (the kinds are set in Parameters)",
                Icon::Circle,
                "F3",
            ),
            Action::ToggleLineWeights => i(
                "Line weights",
                "Show lines at their weights on the canvas, or draw every line thin (PDF and other exports are not changed)",
                Icon::Line,
                "",
            ),
            Action::Parameters => i(
                "Parameters",
                "Set the snap step, the grid spacing and what object snap catches",
                Icon::Properties,
                "",
            ),
            Action::Layers => i(
                "Layers",
                "Show, hide and lock drawings, wire numbers, cross-references, comments and scanned sheets on the canvas",
                Icon::Layers,
                "",
            ),
            Action::ToggleAutoWire => i(
                "Auto-wire",
                "Draw wires between pins that line up when a symbol is placed or moved (hold Alt to skip once)",
                Icon::Wire,
                "",
            ),
            Action::LibraryManager => i(
                "Library manager",
                "Manage the project's library sources (add, remove, reorder, sync) and browse, rename, recategorise and delete its symbols",
                Icon::Library,
                "",
            ),
            Action::LibraryStatus => i(
                "Library",
                "Compare the project's library items with the library",
                Icon::Library,
                "",
            ),
            Action::LibraryUpdate => i(
                "Update",
                "Take the newer library versions of the project's symbols and parts, then show the library status",
                Icon::Update,
                "",
            ),
            Action::NewSymbol => i(
                "New symbol",
                "Draw a new symbol and save it into a library folder",
                Icon::SymbolNew,
                "",
            ),
            Action::EditSymbol => i(
                "Edit symbol",
                "Change a library symbol (the selected one, or pick one)",
                Icon::SymbolEdit,
                "",
            ),
            Action::ImportSymbols => i(
                "Import symbols",
                "Import DXF, SVG, KiCad (.kicad_sym) and QElectroTech (.elmt) files into a library folder",
                Icon::Library,
                "",
            ),
            Action::ExportPdf => i(
                "PDF",
                "Export all pages and the reports to PDF",
                Icon::Pdf,
                "Ctrl+Shift+P",
            ),
            Action::Print => i(
                "Print",
                "Print all pages and the reports, or the page shown, on the printer chosen in Print setup",
                Icon::Pdf,
                "Ctrl+P",
            ),
            Action::PageSetup => i(
                "Page setup",
                "Choose the sheet prints go on, which way it is turned, and fit or scale",
                Icon::Properties,
                "",
            ),
            Action::PrintSetup => i("Print setup", "Choose the printer prints go to", Icon::Properties, ""),
            Action::ExportAml => i(
                "AutomationML",
                "Export devices, part data and connections as AutomationML for other engineering tools",
                Icon::Reports,
                "",
            ),
            Action::ExportWagoMarking => i(
                "WAGO marking",
                "Export terminal, wire, device and cable markers for WAGO smartScript (CSV)",
                Icon::Reports,
                "",
            ),
            Action::ExportWagoConfigurator => i(
                "WAGO configurator",
                "Export terminal strips with jumpers, accessories and rails for the WAGO configurator (CSV)",
                Icon::Reports,
                "",
            ),
            Action::ExportCutList => i(
                "Cut list",
                "Export the wires with their lengths from the panel layout, grouped by section, colour and type, for wire processing (CSV)",
                Icon::Reports,
                "",
            ),
            Action::ImportEplan => i(
                "EPLAN project",
                "Import an EPLAN Electric P8 project (.elk or a zip of it): its pages, devices, parts and connections",
                Icon::Open,
                "",
            ),
            Action::ImportSwe => i(
                "SolidWorks Electrical project",
                "Import a SolidWorks Electrical project archive (.tewzip): its pages, symbols, wires and devices",
                Icon::Open,
                "",
            ),
            Action::ImportSweLibrary => i(
                "SolidWorks Electrical libraries",
                "Import the parts, cable types and symbols of a SolidWorks Electrical archive into the project",
                Icon::Library,
                "",
            ),
            Action::ImportAml => i(
                "AutomationML",
                "Import AutomationML devices and connections as overview pages",
                Icon::Open,
                "",
            ),
            Action::ImportPageDwg => i(
                "DWG drawing",
                "Import a DWG drawing onto the current page (read by WiringCraft's own DWG reader; a DWG to DXF converter is used only when the reader refuses the file)",
                Icon::Open,
                "",
            ),
            Action::ImportPageDxf => i(
                "DXF drawing",
                "Import a DXF drawing onto the current page; blocks named like library symbols become symbols",
                Icon::Open,
                "",
            ),
            Action::ImportPlcCsv => i(
                "PLC addresses",
                "Import PLC addresses from a CSV or Excel list (device and address columns) onto the project's devices",
                Icon::Open,
                "",
            ),
            Action::ImportPdf => i("PDF pages", "Import PDF pages as trace pages", Icon::Pdf, ""),
            Action::ImportArchive => i(
                "Project archive",
                "Import the PDF, DXF, AutomationML, CSV and Excel files of another tool's project archive",
                Icon::Open,
                "",
            ),
            Action::ImportPartsEdz => i(
                "Parts from EDZ",
                "Import the parts of an EPLAN Data Exchange file (.edz) into a library folder",
                Icon::Library,
                "",
            ),
            Action::ImportPartsBmecat => i(
                "Parts from BMEcat",
                "Import the parts of a BMEcat catalogue (XML) into a library folder",
                Icon::Library,
                "",
            ),
            Action::ImportPartsCsv => i(
                "Parts from CSV",
                "Import parts from a CSV or Excel list into a library folder",
                Icon::Library,
                "",
            ),
            Action::ImportWagoConfigurator => i(
                "WAGO articles back",
                "Read a WAGO configurator list with the chosen articles back onto the terminals and strips",
                Icon::Reports,
                "",
            ),
            Action::TerminalStrips => i(
                "Terminal strips",
                "Edit terminal strips: order the terminals on the rail, add spares, set levels; the terminal plan and WAGO export follow",
                Icon::Reports,
                "",
            ),
            Action::PotentialSpecs => i(
                "Wire values by potential",
                "Give the wires of each potential their cross-section, colour, type and end treatments (24V blue, PE green-yellow)",
                Icon::Wire,
                "",
            ),
            Action::NumberWires => i(
                "Number wires",
                "Give every connection without a number one, from its page and column (3.4)",
                Icon::Wire,
                "",
            ),
            Action::ExportDrawings => i(
                "SVG/DXF",
                "Export every page as an SVG and a DXF drawing for other tools",
                Icon::Drawing,
                "",
            ),
            Action::Check => i(
                "Check",
                "Check the project for problems such as devices drawn twice, contacts without a coil, shorts and open pins",
                Icon::Check,
                "Ctrl+E",
            ),
            Action::LiveCheck => i(
                "Check while drawing",
                "Check the project again shortly after each edit and mark problems on the canvas",
                Icon::Check,
                "",
            ),
            Action::Reports => i(
                "Reports",
                "Show the contents, parts, devices, wires, nets, terminals, cables, PLC I/O, PLC cards, locations and networks as tables",
                Icon::Reports,
                "Ctrl+R",
            ),
            Action::PlcRacks => i(
                "PLC racks",
                "Add and edit the PLC racks and the I/O cards in their slots, laid out on the PLC card overview",
                Icon::Reports,
                "",
            ),
            Action::Commit => i("Commit", "Record a version of the project", Icon::Commit, "Ctrl+K"),
            Action::NewBranch => i("Branch", "Start a branch from this version", Icon::Branch, ""),
            Action::History => i("History", "Show the version history as a subway map", Icon::History, ""),
            Action::ShareSession => i(
                "Share session",
                "Let colleagues on the network work in this project with you; you let each one in",
                Icon::Share,
                "",
            ),
            Action::JoinSession => i(
                "Join session",
                "Work in a colleague's shared project: pick their session and ask to join",
                Icon::Join,
                "",
            ),
            Action::ToggleChrome => i(
                "Layout",
                "Switch between classic toolbars and the ribbon",
                Icon::Layout,
                "",
            ),
            Action::ToggleTheme => i(
                "Dark mode",
                "Switch between the light and dark interface",
                Icon::Theme,
                "",
            ),
            Action::Assistant => i(
                "Assistant",
                "Show or hide the AI assistant: tell it what to draw or change and it works in the open project",
                Icon::Assistant,
                "Ctrl+J",
            ),
            Action::PanePages => i(
                "Pages",
                "Show or hide the panel that lists the pages and their folders",
                Icon::PageProps,
                "",
            ),
            Action::PanePanels => i(
                "Panels",
                "Show or hide the panel that lists the panel layouts (shown once the project has one)",
                Icon::Panel,
                "",
            ),
            Action::PaneDevices => i(
                "Devices",
                "Show or hide the panel that lists every device tag and the pages it is on",
                Icon::Reports,
                "",
            ),
            Action::PaneSymbols => i(
                "Symbols",
                "Show or hide the panel to search the symbol library and pick a symbol to place",
                Icon::Symbol,
                "",
            ),
            Action::PaneProperties => i(
                "Properties",
                "Show or hide the panel that edits the selected item",
                Icon::Properties,
                "",
            ),
            Action::PaneComments => i(
                "Comments",
                "Show or hide the panel that lists the review comments on the page shown (shown while the page has comments)",
                Icon::Comment,
                "",
            ),
            Action::SavePanelLayout => i(
                "Save panel layout",
                "Keep which panels show, their sides and widths, to bring back later with Restore panel layout",
                Icon::Save,
                "",
            ),
            Action::RestorePanelLayout => i(
                "Restore panel layout",
                "Bring back the panel layout kept with Save panel layout",
                Icon::Undo,
                "",
            ),
            Action::ResetPanelLayout => i(
                "Reset panel layout",
                "Go back to the built-in panel layout: Pages, Panels and Devices on the left, Symbols, Properties and Comments on the right",
                Icon::Layout,
                "",
            ),
        }
    }
}

/// Classic toolbars: groups separated by a divider.
pub const TOOLBAR: &[&[Action]] = &[
    &[Action::NewProject, Action::Open, Action::Save],
    &[Action::Undo, Action::Redo],
    &[Action::Cut, Action::Copy, Action::Paste],
    &[
        Action::Select,
        Action::PlaceSymbol,
        Action::DrawWire,
        Action::BlackBoxTool,
        Action::Rotate,
        Action::Mirror,
        Action::Delete,
    ],
    &[
        Action::TextTool,
        Action::LineTool,
        Action::RectTool,
        Action::CircleTool,
        Action::ArcTool,
        Action::PolylineTool,
        Action::DimensionTool,
        Action::CloudTool,
        Action::RevisionTableTool,
        Action::InsertPicture,
    ],
    &[
        Action::AddPage,
        Action::CoverPage,
        Action::PageTemplate,
        Action::DuplicatePage,
        Action::PageProps,
        Action::DeletePage,
    ],
    &[
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomFit,
        Action::ToggleGrid,
        Action::Layers,
    ],
    &[
        Action::LibraryStatus,
        Action::LibraryUpdate,
        Action::NewSymbol,
        Action::EditSymbol,
    ],
    &[Action::Commit, Action::NewBranch, Action::History],
    &[Action::ShareSession, Action::JoinSession],
    &[Action::CommentTool, Action::PageHistory],
    &[Action::Check, Action::Reports, Action::ExportPdf],
    &[Action::Assistant],
];

/// A named group of ribbon buttons.
pub type RibbonGroup = (&'static str, &'static [Action]);

/// The ribbon tab the ribbon opens on by default: Home, the drawing tools.
pub const HOME_TAB: usize = 1;

/// Ribbon tabs, each with named groups. The same grouping as the classic menus (#2031, #2055):
/// File holds the project commands and the exports, Tools the project-wide commands; every
/// command is on one tab only.
pub const RIBBON: &[(&str, &[RibbonGroup])] = &[
    (
        "File",
        &[
            (
                "Project",
                &[
                    Action::NewProject,
                    Action::Open,
                    Action::OpenArchive,
                    Action::OpenRecent,
                    Action::ProjectManager,
                    Action::Save,
                    Action::SaveAs,
                    Action::SaveAsTemplate,
                    Action::CloseProject,
                ],
            ),
            (
                "Archive",
                &[Action::ArchiveProject, Action::Unarchive, Action::UnarchiveOpen],
            ),
            (
                "Export",
                &[
                    Action::ExportPdf,
                    Action::ExportDrawings,
                    Action::ExportAml,
                    Action::ExportCutList,
                    Action::ExportWagoMarking,
                    Action::ExportWagoConfigurator,
                ],
            ),
            ("Print", &[Action::Print, Action::PageSetup, Action::PrintSetup]),
            ("Settings", &[Action::ProjectProps, Action::Translations]),
            ("Exit", &[Action::Exit]),
        ],
    ),
    (
        "Home",
        &[
            (
                "Draw",
                &[
                    Action::Select,
                    Action::PlaceSymbol,
                    Action::DrawWire,
                    Action::BlackBoxTool,
                    Action::Rotate,
                    Action::Mirror,
                ],
            ),
            (
                "Insert",
                &[
                    Action::ToggleAutoWire,
                    Action::InsertMacro,
                    Action::InsertPicture,
                    Action::SaveMacro,
                ],
            ),
            (
                "Edit",
                &[
                    Action::Undo,
                    Action::Redo,
                    Action::Cut,
                    Action::Copy,
                    Action::Paste,
                    Action::Duplicate,
                    Action::SelectAll,
                    Action::Delete,
                ],
            ),
            (
                "Graphics",
                &[
                    Action::TextTool,
                    Action::LineTool,
                    Action::RectTool,
                    Action::CircleTool,
                    Action::ArcTool,
                    Action::PolylineTool,
                    Action::DimensionTool,
                    Action::CloudTool,
                    Action::RevisionTableTool,
                ],
            ),
        ],
    ),
    (
        "Pages",
        &[
            (
                "Pages",
                &[
                    Action::AddPage,
                    Action::CoverPage,
                    Action::PageTemplate,
                    Action::DuplicatePage,
                    Action::SavePageMacro,
                    Action::PageProps,
                    Action::RenumberPages,
                    Action::PageUp,
                    Action::PageDown,
                    Action::NewPageFolder,
                    Action::MovePageToFolder,
                    Action::RenamePageFolder,
                    Action::DeletePage,
                ],
            ),
            (
                "Panels",
                &[
                    Action::NewPanel,
                    Action::NewDoorPanel,
                    Action::ArrangePanel,
                    Action::CopyPanel,
                    Action::DeletePanel,
                ],
            ),
        ],
    ),
    (
        "View",
        &[
            ("Navigation", &[Action::PrevPage, Action::NextPage, Action::GoToPage]),
            (
                "Zoom",
                &[
                    Action::ZoomArea,
                    Action::ZoomFit,
                    Action::ZoomIn,
                    Action::ZoomOut,
                    Action::PanTool,
                ],
            ),
            (
                "Drawing options",
                &[
                    Action::ToggleGrid,
                    Action::ToggleSnap,
                    Action::ToggleOrtho,
                    Action::ToggleObjectSnap,
                    Action::ToggleLineWeights,
                    Action::Parameters,
                ],
            ),
            (
                "Dockable panels",
                &[
                    Action::PanePages,
                    Action::PanePanels,
                    Action::PaneDevices,
                    Action::PaneSymbols,
                    Action::PaneProperties,
                    Action::PaneComments,
                    Action::Layers,
                    Action::Assistant,
                ],
            ),
            (
                "Panel layout",
                &[
                    Action::SavePanelLayout,
                    Action::RestorePanelLayout,
                    Action::ResetPanelLayout,
                ],
            ),
            ("Appearance", &[Action::ToggleChrome, Action::ToggleTheme]),
        ],
    ),
    (
        "Import",
        &[
            (
                "Projects and drawings",
                &[
                    Action::ImportEplan,
                    Action::ImportSwe,
                    Action::ImportArchive,
                    Action::ImportPageDwg,
                    Action::ImportPageDxf,
                    Action::ImportPdf,
                    Action::ImportAml,
                ],
            ),
            (
                "Libraries and parts",
                &[
                    Action::ImportSweLibrary,
                    Action::ImportPartsEdz,
                    Action::ImportPartsBmecat,
                    Action::ImportPartsCsv,
                ],
            ),
            ("Data", &[Action::ImportPlcCsv, Action::ImportWagoConfigurator]),
        ],
    ),
    (
        "Library",
        &[
            (
                "Library",
                &[Action::LibraryManager, Action::LibraryStatus, Action::LibraryUpdate],
            ),
            (
                "Symbols",
                &[Action::NewSymbol, Action::EditSymbol, Action::ImportSymbols],
            ),
        ],
    ),
    (
        "Tools",
        &[
            ("Check", &[Action::Check, Action::LiveCheck]),
            ("Documents", &[Action::Reports, Action::PlcRacks]),
            (
                "Wiring",
                &[Action::NumberWires, Action::TerminalStrips, Action::PotentialSpecs],
            ),
            ("Find", &[Action::Find]),
        ],
    ),
    (
        "Versions",
        &[
            ("Versions", &[Action::Commit, Action::NewBranch, Action::History]),
            ("Review", &[Action::CommentTool, Action::PageHistory]),
            ("Session", &[Action::ShareSession, Action::JoinSession]),
        ],
    ),
    (
        "Help",
        &[(
            "Help",
            &[Action::ReportProblem, Action::RequestFunction, Action::ReportMissing],
        )],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_lists_each_action_once() {
        let mut seen = HashSet::new();
        for a in Action::ALL {
            assert!(seen.insert(*a), "{a:?} is listed twice in Action::ALL");
        }
    }

    #[test]
    fn names_are_unique_ignoring_case_and_find_their_action() {
        // The assistant looks actions up by name with `eq_ignore_ascii_case`, so two names
        // that differ only in case would make one of them unreachable.
        let mut seen = HashSet::new();
        for a in Action::ALL {
            let name = a.name();
            assert!(!name.is_empty());
            assert!(seen.insert(name.to_ascii_lowercase()), "{name} clashes");
            let found = Action::ALL
                .iter()
                .find(|b| b.name().eq_ignore_ascii_case(&name.to_ascii_uppercase()));
            assert_eq!(found, Some(a));
        }
        assert_eq!(Action::AddPage.name(), "AddPage");
    }

    #[test]
    fn every_action_has_a_label_and_a_tip() {
        for a in Action::ALL {
            let info = a.info();
            assert!(!info.label.trim().is_empty(), "{a:?} has no label");
            assert_eq!(info.label, info.label.trim(), "{a:?} label has edge spaces");
            assert!(!info.tip.trim().is_empty(), "{a:?} has no tip");
            assert_eq!(info.shortcut, info.shortcut.trim(), "{a:?} shortcut");
        }
    }

    #[test]
    fn shortcuts_are_not_shared() {
        let mut seen = HashSet::new();
        for a in Action::ALL {
            let s = a.info().shortcut;
            if !s.is_empty() {
                assert!(seen.insert(s), "{s} is bound to more than one action ({a:?})");
            }
        }
    }

    /// The View tab's buttons in one group look different: Snap is not drawn as Grid, Pan not as
    /// Select, Zoom to area not as Zoom in (#2069).
    #[test]
    fn view_tab_buttons_in_a_group_have_their_own_icons() {
        let Some((_, groups)) = RIBBON.iter().find(|(name, _)| *name == "View") else {
            unreachable!("the ribbon has a View tab")
        };
        for (group, actions) in groups.iter() {
            let mut seen = HashSet::new();
            for a in *actions {
                assert!(seen.insert(a.info().icon), "{group}: {a:?} shares its icon");
            }
        }
        assert_ne!(Action::PanTool.info().icon, Action::Select.info().icon);
        assert_ne!(Action::ToggleSnap.info().icon, Action::ToggleGrid.info().icon);
    }

    #[test]
    fn page_wide_actions_also_count_as_page_edits() {
        for a in Action::ALL {
            if a.edits_page_itself() {
                assert!(a.edits_page(), "{a:?}");
            }
        }
        for a in [Action::PageProps, Action::DeletePage, Action::PageUp, Action::PageDown] {
            assert!(a.edits_page_itself(), "{a:?}");
        }
    }

    #[test]
    fn drawing_tools_edit_the_page_but_viewing_and_saving_do_not() {
        for a in [
            Action::PlaceSymbol,
            Action::DrawWire,
            Action::TextTool,
            Action::Delete,
            Action::Paste,
            Action::Duplicate,
        ] {
            assert!(a.edits_page(), "{a:?}");
            assert!(!a.edits_page_itself(), "{a:?}");
        }
        for a in [
            Action::Save,
            Action::Open,
            Action::Copy,
            Action::Select,
            Action::ZoomIn,
            Action::ZoomFit,
            Action::ToggleGrid,
            Action::ExportPdf,
            Action::Find,
            Action::NextPage,
            Action::AddPage,
            Action::Undo,
        ] {
            assert!(!a.edits_page(), "{a:?}");
        }
    }

    #[test]
    fn toolbar_and_ribbon_only_show_known_actions_without_empty_groups() {
        let all: HashSet<Action> = Action::ALL.iter().copied().collect();
        for group in TOOLBAR {
            assert!(!group.is_empty());
            for a in *group {
                assert!(all.contains(a), "toolbar shows {a:?}, missing from ALL");
            }
        }
        let mut tabs = HashSet::new();
        for (tab, groups) in RIBBON {
            assert!(tabs.insert(*tab), "ribbon tab {tab} twice");
            assert!(!groups.is_empty(), "ribbon tab {tab} is empty");
            for (name, actions) in *groups {
                assert!(!actions.is_empty(), "ribbon group {tab}/{name} is empty");
                let mut in_group = HashSet::new();
                for a in *actions {
                    assert!(all.contains(a), "ribbon shows {a:?}, missing from ALL");
                    assert!(in_group.insert(*a), "{a:?} twice in {tab}/{name}");
                }
            }
        }
    }
}
