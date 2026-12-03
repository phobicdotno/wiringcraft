# Menus of the desktop app

This page lists every menu of the WiringCraft desktop app and each item in it, in the order the
app shows them. A line in a list marks a separator in the menu. For the keys of each command see
[app-shortcuts.md](app-shortcuts.md).

The menu bar is shown in both layouts, the classic toolbars and the ribbon. An item that cannot be
used right now is greyed out. A setting that is on (Grid, Auto-wire, Dark mode and the like) is
shown highlighted. Hover over an item to see a longer note on what it does.

## Menu bar

### File

- **New project**: create a new project folder, which is also a git repository.
- **Open**: a file dialog titled "Open a WiringCraft project or another tool's project file", with the file types it opens: **All openable files** (the default), **WiringCraft project (project.toml)**, **SolidWorks Electrical archive (\*.tewzip)** and **EPLAN project (\*.elk, \*.zip)**. Picking a project's `project.toml` opens that project folder. Picking a `.tewzip`, `.elk` or `.zip` does what Open archive does (below), with the same options dialog. Any other file is refused with a message listing these types. The typed form it falls back to (when no file dialog can open) takes a project folder or any file the dialog takes, and does with a typed file what picking it does (a `project.toml` opens its project, an unknown file gets the same message). A file given on the command line is handled the same way. A project folder can also be opened from Recent projects or the start screen's recent list, or given on the command line.
- **Open archive**: the same as picking one of these files in Open, with a file dialog that shows only them. Open a SolidWorks Electrical archive (`.tewzip`) or an EPLAN project (`.elk`, or a zip of its `.edb` folder) as a new project. The import's options dialog asks as File > Import does; when Import is pressed a project folder is made next to the file, named after it without `.proj` (`Plant.proj.tewzip` gives `Plant`, then `Plant-2` when that is taken), the file is imported into it and it opens. Unsaved changes in the open project are asked about first, as for Open. When the import fails the folder is removed again and the project open before opens again. A zip without an EPLAN project's tables is refused. Starting the app with such a file as its argument does the same (with a `project.toml` as the argument it opens that project). In the ribbon it is on the **File** tab.
- **Recent projects**: a submenu with the projects opened lately, the same list the start screen shows; pick one to open it. A folder that is gone shows muted and says why on hover. The ✕ before an entry takes it off the list (as **Remove from recent projects** does on the start screen) and leaves the list open. In the ribbon it is a drop-down on the File tab.
- **Project manager**: a window with a table of projects: title, description, project number, customer, when each was created and last modified and by whom (from the project's git history; without one, the files' dates and no name), and the number of pages. The **Recent** tab lists the recent projects; **All** lists every project in the projects folders (each folder that is a project, and each project folder right inside one; the default projects folder until others are added with **Add** or **Browse…**, and ✕ takes one off again). The **Filter** box keeps the rows that have every typed word in some column, any case. A column heading sorts by it, a second click the other way, a third not at all. **Open** (or a double click) opens the selected project as Recent projects does; a project whose folder is gone or whose `project.toml` cannot be read shows muted with the reason in its Description column, and **Remove from recent projects** takes it off the recent list. A page count that could not be read shows as ?, and a folder that cannot be read is named under the folders with the reason; the dates are looked up in the background, so the table fills in as they come. The last projects folder cannot be taken off (add another one first), and a typed folder is read as in the other dialogs (`~` is the home folder, a bare name is in the default projects folder). **Duplicate…** asks for a name (the folder's name with " copy" after it to start with) and copies the selected project, its git history included, into a folder of that name next to it, as Save as copies; the copy gets that project name, goes on the recent list and is selected. It copies the project as last saved: changes not saved yet in the open project are not in the copy. A name already taken next to it, or one with / or \, is refused. **Delete…** asks whether to move the selected project's folder to the system recycle bin, naming the folder, and does only that (it can be put back from the bin); the project that is open, and a folder that holds it, is refused, and the folder and any recent project inside it come off the recent list. **Properties…** shows the Project properties form (name, title-block fields, locations, revisions, reports in the PDF, panel settings) for the selected project without opening it; OK saves that project's `project.toml` and no other file, and the open project is left as it is. On the open project's own row it is that project's form, as Project > Properties. **New project** and **Open archive** are there too. Also on the start screen and on the ribbon's File tab. **Preview…** shows the selected project's pages read-only, as last saved, without opening it: **◀ Previous**, **Next ▶** and a page list go through them, drawn as the canvas draws them; a drag pans and the wheel zooms, and nothing on a page can be changed. The open project, the recent list and the project's files are left as they are. The preview stays open when the open project is closed; with unsaved changes, the save question is asked first, and the preview shows again after the answer.
- **Save**: save all changed pages.
- **Save as**: save the project as a copy in a new folder and go on working in the copy.
- **Save as template**: keep the project, as last saved, as a template under a name you type (the project's name to start with): a copy in the `templates` folder of the settings folder (`~/.config/wiringcraft/templates`, or `%APPDATA%\wiringcraft\templates` on Windows), without its review comments, git history and `export/` folder. Its `{name}` and `{date}` placeholders stay as they are. **New project** then lists the templates by name under **Templates**; picking one fills in Start from, and the new project is made from it as from any base project (see [Macros and templates](macros-and-templates.md#base-projects)). A project with unsaved changes is refused (save it first), as is a name a template has already (in any letter case) or one that cannot be a folder name. It waits while an assistant command runs.
- **Close project**: close the open project and show the start screen. Unsaved changes are asked about first, as for Open. Not in a shared session.
- **Archive project**: save the open project as one `.zip` file to pass on or keep. A save dialog asks where, starting at `<project folder name>.zip` next to the project folder. The zip holds the project's files under one folder named after the project; its history (`.git`), its `export/` folder, `*.tmp` files and the lock file of a running command are left out, and so are links (they are named in the message). What is saved goes in: when the project has unsaved changes the message says they are not in the zip. In the ribbon it is in the **File** tab's **Archive** group.
- **Unarchive**: pick a project zip (one made with Archive project, or any zip with a `project.toml` at its top or in its one top folder) and unpack it into a new folder next to it, named after the zip (`Plant.zip` gives `Plant`, then `Plant-2` when that is taken). A zip without a project, or with a name that would be written outside the new folder, is refused, as is one that unpacks to more than 8 GB; the folder is removed again then. **Unarchive and open** does the same and opens the project, asking about unsaved changes in the open one first, as Open does. Archive project and Unarchive run in the background: the status bar shows a spinner and what is being archived or unpacked, the editor and the exports keep working, and the other file actions (New, Open, Save, Save as, Close, the imports, another archive, Exit and closing the window) wait until it is done and say so; the result shows in a message when it ends. **Cancel** beside the spinner stops it: a cancelled archive leaves any zip already at the chosen place as it was and no temporary file next to it, a cancelled unarchive removes the folder it was writing, and the message says it was cancelled.
- ---
- **Import**: a submenu, in three groups:
  - *Projects and drawings*:
    - **EPLAN project**: import an EPLAN Electric P8 project (`.elk` or a zip of it).
    - **SolidWorks Electrical project**: import a SolidWorks Electrical project archive (`.tewzip`).
    - **Project archive**: import the PDF, DXF, AutomationML, CSV and Excel files of another tool's project archive.
    - **DWG drawing**: import a DWG drawing onto the current page.
    - **DXF drawing**: import a DXF drawing onto the current page; blocks named like library symbols become symbols.
    - **PDF pages**: import PDF pages as trace pages.
    - **AutomationML**: import AutomationML devices and connections as overview pages.
  - *Libraries and parts*:
    - **SolidWorks Electrical libraries**: import the parts, cable types and symbols of a SolidWorks Electrical archive into the project.
    - **Parts from EDZ**: import the parts of an EPLAN Data Exchange file (`.edz`) into a library folder.
    - **Parts from BMEcat**: import the parts of a BMEcat catalogue (XML) into a library folder.
    - **Parts from CSV**: import parts from a CSV or Excel list into a library folder.
  - *Data*:
    - **PLC addresses**: import PLC addresses from a CSV or Excel list onto the project's devices.
    - **WAGO articles back**: read a WAGO configurator list with the chosen articles back onto the terminals and strips.
- **Export**: a submenu, in two groups:
  - *Documents*:
    - **PDF**: export all pages and the reports to PDF.
    - **SVG/DXF**: export every page as an SVG and a DXF drawing.
  - *Data*:
    - **AutomationML**: export devices, part data and connections as AutomationML.
    - **Cut list**: export the wires with their lengths from the panel layout, grouped by cross-section, colour and type, for wire processing (CSV, with the project's reserve per wire, set in Project properties (Cut list reserve per wire) or with `wiringcraft-cli panel reserve MM`).
    - **WAGO marking**: export terminal, wire, device and cable markers for WAGO smartScript (CSV).
    - **WAGO configurator**: export terminal strips with jumpers, accessories and rails for the WAGO configurator (CSV).
- ---
- **Print** (Ctrl+P): print **All pages and the reports** (what Export PDF writes, always in the drawing's own texts: Print has no language choice) or **The page shown** (a report page with its report; not offered while a panel layout is shown). The dialog says the printer and the sheet it uses. The pages are made as the PDF export makes them, put on the sheet Page setup chooses (asked for as the job's media with CUPS), written to a new file in the temporary folder that only this user can read and handed to the system's print command: `lp` (CUPS) on Linux and macOS, the PDF reader's Print verb on Windows. The print command runs off the window thread: the dialog says **Printing…** until it answers (it can be closed meanwhile; the answer then goes to the status line if another dialog is open), and the editor keeps working while a print server stalls. A printer that refuses says why, and the message names the PDF file so it can be printed by hand. In the ribbon it is in the **File** tab's **Print** group, with the two setups.
- **Page setup**: the sheet prints go on: **As drawn** (each page on a sheet of its own size, the default), **A4**, **A3**, **Letter** or **Legal**, **Landscape** or **Portrait**, and **Fit to the sheet** or **At** a scale from 10 to 400 %. Each page is centred on the sheet. Kept with this user's settings, not in the project; Export PDF is not changed by it.
- **Print setup**: the printer prints go to, by its name; empty is the system's default printer. The printers the system lists (`lpstat -e`, or `Get-Printer` on Windows) can be picked once it answers (the dialog opens at once and says **Looking for printers…** meanwhile); when they cannot be listed the dialog says why. A name can also be typed. Kept with this user's settings.
- ---
- **Project properties**: edit the project's name, title-block fields, locations and revisions, and choose the reports Export PDF prints (every report that has rows unless a choice is made).
- **Translations**: translate the project's texts into other languages (`translations.toml`).
- ---
- **Exit**: close WiringCraft, as the window's close button does; unsaved changes are asked about first. Ctrl+Q (Cmd+Q on macOS) does the same. On macOS the app has no system application menu, so Cmd+Q is not taken by that menu's Quit, which would end the app without asking. Quit from the Dock, logging out and shutting down ask the same question: the app calls off macOS's terminate and closes its window instead (restoring it first when it is minimized, so the question shows), so Cancel keeps it open (a logout or shutdown is then called off too and can be started again).

### Edit

- **Undo**: undo the last change.
- **Redo**: redo the last change you undid (Ctrl+Shift+Z works too).
- ---
- **Cut**: cut the selection.
- **Copy**: copy the selection.
- **Paste**: paste at the pointer; devices get the next free tags.
- **Duplicate**: put a copy of the selection one grid step down and right, selected so it can be moved; devices get the next free tags.
- **Select all**: select everything on this page.
- ---
- **Rotate**: rotate the selected symbols 90°, the symbol being placed, or the device picked on a panel layout.
- **Mirror**: mirror the selected symbols left to right, or the symbol being placed.
- **Delete**: delete the selection.

While the symbol editor is open, Undo, Redo and Delete work on the symbol being drawn, not on
the schematic behind it.

### Insert

- **Select**: the select and move tool.
- **Symbol**: place the symbol chosen in the library picker.
- **Wire**: draw a wire: click a pin or point, then the other end.
- **Auto-wire**: draw wires between pins that line up when a symbol is placed or moved (hold Alt to skip once). Click again to turn it off.
- ---
- **Macro**: insert a saved group of symbols and wires from the project or the library, or place one once per row of a table with **From table…** ([details](macros-and-templates.md#pages-from-a-table)).
- **Save as macro**: save the selected symbols, wires and drawings as a macro.
- ---
- **Picture**: pick a PNG or JPEG file; it is copied into the project's `pictures/` folder (a different file of the same name gets a new name) and placed among the page's drawings, centred on the sheet with its proportions kept and selected, so it can be dragged into place and sized by dragging its bottom-right corner (proportions kept; Shift frees them), or by typing its Width, Height, X and Y in the Properties pane (Keep proportions, on by default, makes Height follow Width and the other way round; no side under 1 mm). One undo step each. Not offered on a page someone else holds in a shared session, nor while a panel layout is shown. Also on the Graphics toolbar.

### Page

- **New page**: add a schematic page.
- **Cover page**: open the cover page and edit the project's name and fields; they show on the cover and every title block.
- **Page template**: edit the frame's reference columns and the title block's boxes, shared by every page.
- **Duplicate page**: copy this page; its devices get the next free tags.
- **Save page as macro**: save everything on this page as a project macro, kept where it is: Insert > Macro places it at the page's top-left corner, so each item lands where it was, with the next free tags. The `{{placeholders}}` its texts use are declared, as `wiringcraft-cli macro save` does.
- **Page properties**: edit this page's number, title, sheet size, page type and its own title-block values. The page type is schematic, line diagram, graphic, or a report page (Report: Parts list, ...), where the PDF prints that report among the pages ([report pages](pdf-output.md#report-pages)); the canvas shows which report it holds.
- **Renumber pages**: number the pages again in their order, with a prefix (such as `=A1/`), a first number and a step, optionally only from the page shown on. New numbers that would change the page order or repeat a kept number are refused. One undo step, like `wiringcraft-cli page renumber`.
- ---
- **Move page up**: swap this page's number with the one before. Not on the page right after the cover page: the cover page stays first.
- **Move page down**: swap this page's number with the one after. Not on the cover page itself.
- **New folder...**: put this page in a new folder (book) of the Pages panel; the page stays where it is. A name another folder has, letter case aside, is that folder: the page joins it and moves directly after that folder's pages, as with Move to folder.
- **Move to folder**: put this page in one of the folders, or take it out of its folder with **No folder**. It moves directly after the folder's last page (leaving a folder from its middle: after that folder's pages), so a folder's pages stay together; the numbers stay in their places, as with Move page up / down. One undo step.
- **Rename folder...**: rename the folder this page is in, on every page in it. A name another folder has merges the two (the pages go after that folder's pages) and the status line says "Merged into folder X".
- Folder names are trimmed; a blank name, a line break or another control character, `/` or `\` (kept for folders inside folders later), and `Other sheets` (the table of contents' heading for the sheets after the pages) are refused with the reason. Letter case aside a name is the folder that has it, also for letters such as Æ/æ and Ø/ø. The cover page stays outside every folder, and a folder change (menu or drag), a Move page up / down or a merge that would move a page past the cover page, and so give the cover another number, is refused.
- ---
- **Delete page**: delete this page (asks first).
- ---
- **Panel layout**: add a cabinet panel layout: a 600 x 800 mm mounting plate with wire ducts and DIN rails.
- **Arrange devices**: put the devices that have a part and are not on the plate yet onto its DIN rails. Devices whose part is door- or front-mounted (push buttons, pilot lights) stay off the plate and are not listed as not fitting.
- **Delete panel layout**: delete the panel layout shown.

### View

Navigation:

- **Previous page**: open the page before this one.
- **Next page**: open the page after this one.
- **Go to page** (Ctrl+G): open a page by its number or a part of its title. The number is matched first (case does not matter), then the first page whose title holds the text; when none does, the dialog stays open and says so.
- ---

Zoom:

- **Zoom to area** (Z): drag a rectangle round the part of the page to show; the view fits the rectangle up to where the button was let go, and the tool ends. Escape cancels it. While it is on, a click selects nothing and opens no cross-reference or comment. In the panel layout view it zooms the same way and moves no device.
- **Fit page**: show the whole page.
- **Zoom in**: show the page larger.
- **Zoom out**: show the page smaller.
- **Pan** (P): while it is on, a drag with the left button moves the view instead of drawing or selecting, and a click opens no cross-reference or comment; Escape (or picking a tool) ends it. In the panel layout view it pans the same way and moves no device. The middle and right buttons pan at any time.
- ---

Drawing options:

- **Grid** (G or F7): show or hide the grid.
- **Snap** (F9): snap clicks and drags to the snap step, or let them land where the pointer is. The arrow keys move by the snap step either way, on a page and in the panel layout view.
- **Orthomode** (F8): while it is on, each new point of a line, polyline or dimension lines up with the point before it, horizontally or vertically (whichever way the pointer is further along). Rectangles, circles and arcs are not changed, and wires are always orthogonal. Kept in the [preferences](preferences.md).
- **Object snap** (F3): while it is on, a click with a drawing tool (line, rectangle, circle, arc, polyline, dimension, cloud) near a pin or a graphic's endpoint, midpoint or circle or arc centre lands exactly on that point, and a small square marks the point under the pointer. Which kinds of graphic points it catches is set in Parameters; hidden drawings are not caught. Kept in the [preferences](preferences.md).
- **Line weights**: show the lines of the page at their weights (thick frame lines, wires heavier than drawings), or draw every line thin, also the device outlines and wire routes of the panel layout view. This changes the canvas only: the PDF and other exports are drawn as before. Kept in the [preferences](preferences.md).
- **Parameters**: set the snap step (any step above 0 up to 100 mm; a step from the preferences is shown and kept as it is) and the grid spacing (mm) and the kinds of point object snap catches (endpoints, midpoints, circle and arc centres), kept in the [preferences](preferences.md).
- ---
- **Dockable panels** (a submenu; on the ribbon the View tab's Dockable panels and Panel layout groups):
  - Show: **Pages**, **Panels**, **Devices**, **Symbols**, **Properties**, **Comments**: show or hide that side panel. A ticked entry is shown. A hidden panel keeps its side and width, and a floating one its window, for when it shows again. A panel heading's **⋯** menu moves it to the other side, floats it in a window of its own or docks a floating one again ([Floating panels](app-window.md#floating-panels)). Kept in the [preferences](preferences.md).
  - **Layers**: show, hide and lock drawings, wire numbers, cross-references, comments and scanned sheets (a window of its own).
  - **Assistant**: show or hide the AI assistant: tell it what to draw or change and it works in the open project.
  - Panel layout: **Save panel layout** keeps which panels show, their sides and widths, which float and where, and whether the layer list and the assistant are shown; **Restore panel layout** brings that back (greyed out until a layout is saved); **Reset panel layout** goes back to the built-in layout (Pages, Panels and Devices on the left, Symbols, Properties and Comments on the right, none floating, the assistant and the layer list hidden). Reset keeps the saved layout.
- ---
- **Layout**: switch between the classic toolbars and the ribbon.
- **Dark mode**: switch between the light and dark interface.

To move a side panel to the other side, or hide it, use the small **⋯** menu on its heading. The assistant's heading has the same menu to move it.

### Library

- **Library manager**: manage the project's library sources (add, remove, reorder, sync) and browse, rename, recategorise and delete its symbols; see [library-manager.md](library-manager.md).
- ---
- **Library**: compare the project's library items with the library.
- **Update**: take the newer library versions of the project's symbols and parts, then show the library status.
- ---
- **New symbol**: draw a new symbol and save it into a library folder.
- **Edit symbol**: change a library symbol (the selected one, or pick one).
- **Import symbols**: import DXF, SVG, KiCad (`.kicad_sym`, and old `.lib` libraries) and QElectroTech (`.elmt`) files into a library folder.

### Tools

- **Check**: check the project for problems such as devices drawn twice, contacts without a coil, shorts and open pins.
- **Check while drawing**: check the project again shortly after each edit and mark problems on the canvas. Click again to turn it off.
- ---
- **Reports**: show the contents, parts, devices, wires, nets, terminals, cables, PLC I/O, PLC cards, locations and networks as tables.
- **PLC racks**: add and edit the PLC racks and the I/O cards in their slots, laid out on the PLC card overview.
- ---
- **Number wires**: give every connection without a number one, from its page and column (for example 3.4).
- **Terminal strips**: edit terminal strips: order the terminals on the rail, add spares, set levels; the terminal plan and WAGO export follow.
- **Wire values by potential**: give the wires of each potential their cross-section, colour, type and end treatments (24V blue, PE green-yellow); Apply to wires fills them.
- ---
- **Find**: find and replace texts, device tags, wire numbers, potentials and descriptions on every page.

### Versions

- **Commit**: record a version of the project.
- **Branch**: start a branch from this version.
- **History**: show the version history as a subway map.
- ---
- **Comment**: pin a review comment on the sheet: click where it goes.
- **Page history**: who changed this page, when, and what they changed.
- ---
- **Share session**: let colleagues on the network work in this project with you; you let each one in.
- **Join session**: work in a colleague's shared project: pick their session and ask to join.

### Help

- **Report a problem…**: something broke or gave a wrong result.
- **Request a function…**: ask for something WiringCraft should do.
- **Something is missing…**: a symbol, part, report or setting you expected.

Request a function and Something is missing open a GitHub issue form in the browser. Report a
problem first shows WiringCraft's recent log, which you can choose to include, then opens the
form. The form's fields are filled in through the link the browser opens, so with the log
included, the end of the log reaches GitHub when the form opens, before you press Submit.
Nothing is published until you press Submit, and what you send goes on the todo list.

## Right-click menus

### On the canvas

Right-click a wire, symbol, free text or drawing. It is selected (a selection it is already part
of is kept) and the menu shows what fits the selection. Nothing opens on a page someone else holds
in a shared session.

With wires selected:

- **Route** (or **Route of N wires**): a heading; the current style is marked.
- **Square corners**, **Sloped middle (45°)**, **Straight line**: set the route style of the selected wires.
- ---
- **Delete**: delete the selected wires. Only shown when nothing but wires is selected.

With symbols selected (after a separator when wires are selected too):

- **Rotate**, **Mirror**, **Copy**, **Cut**, **Duplicate**, **Delete**: as in the Edit menu.

With free text or drawings selected and no symbols (after a separator when wires are selected
too):

- **Copy**, **Cut**, **Duplicate**, **Delete**: as in the Edit menu.

When wires are selected together with symbols, texts or drawings, this Delete removes the whole
selection, wires included.

### On a panel layout

Right-click an item on the mounting plate:

- A device: **Rotate** (turn it 90°) and **Delete** (take it off the plate).
- A DIN rail or wire duct: **Delete**.

### In the pages list

Right-click a page in the left panel. The page is opened first.

- **Cover page**: only on the cover page.
- **Page properties**, **Duplicate page**, **Move page up**, **Move page down**, **New folder...**, **Move to folder** (a submenu of the folders, No folder and New folder...), **Rename folder...**, **Delete page**: as in the Page menu. Move up is greyed out on the first page and the page right after the cover page, Move down on the last page and the cover page, Rename folder on a page in no folder, and Delete when it is the only page.

Right-click a folder's row for **Rename folder...**.

Right-click a panel layout under **Panels**:

- **Arrange devices**, **Delete panel layout**: as in the Page menu, for that layout.

### In the devices list

Right-click a terminal under **Devices**:

- **Export markers of -X1...**: export the WAGO markers of that terminal's strip only (here `-X1`).

## Other menus

- **Insert…** in the Macro window: shown for a macro with variants instead of Insert. It asks which variant to insert and lists them.
- **From table…** in the Macro window: asks for a CSV or Excel table and places the macro once per row on new pages. For a macro with variants it is a menu that first asks which variant rows without a `set` column use. A `macro` column places another macro on its row. **Rules for From table…** at the top of the window take one `column=value:macro` a line, as `macro generate --rule` does: a row with no `macro` cell whose column holds the value places that macro. The rules stay while the project is open. **Join copies side by side** draws a wire between the rails of copies next to each other on a page row, and carries each rail over a row or page break through a pair of interruption points, as `macro generate --join` does. **Feed rails from** takes interruption point tags (`-L1, -L2, -L3`), top to bottom, which start the first copy's rails at the project's own interruption points, as `macro generate --feed` does. **Join copies down a column** draws a wire from each free end on a copy's bottom edge to the copy below it, through a pair of interruption points over a page break, as `macro generate --join-down` does.
