# The app window

This page describes what you see in the desktop app (`wiringcraft-app`): the toolbar, the
panels on the left and right, the canvas and the status bar. The menus are listed in
[app-menus.md](app-menus.md) and the keys in [app-shortcuts.md](app-shortcuts.md).

## Starting the app

Start `wiringcraft-app` with a project folder to open it at once, or with nothing to get the
start screen. A project made with the CLI opens the same way:

```
$ wiringcraft-cli new /tmp/x/demo --name Demo --no-git
created /tmp/x/demo
$ wiringcraft-app /tmp/x/demo
```

With no project open the window shows the start screen: **New project**, **Open…** (File > Open's file dialog), a
**Project manager** link (File > Project manager) and up to six **Recent projects** (hover one to see its full path). The status bar then says
"No project open".

The window title is the project name followed by "– WiringCraft". A "•" in front of it means
there are unsaved changes.

## From top to bottom

- **Menus**: File, Edit, Insert, Page, View, Library, Tools, Versions and Help.
- **Toolbar or ribbon**: the same commands as the menus, as icons. **Layout** switches between
  the two and the choice is remembered.
- **Left panel**: pages, panel layouts and devices.
- **Canvas**: the page or panel layout you are working on.
- **Right panel**: the symbol library, the properties of what is selected and the page's
  review comments.
- **Assistant** (when shown): on the far right, beside the right panel.
- **Status bar**: along the bottom.

That is the built-in layout. Each side panel can be moved and hidden, see
[Dockable panels](#dockable-panels).

## Dockable panels

The side panels are Pages, Panels, Devices, Symbols, Properties and Comments. Each one is shown
or hidden from View > Dockable panels (on the ribbon: the View tab's Dockable panels group),
next to Layers and Assistant. The small **⋯** menu on a panel's heading moves it to the other
side of the window (**Move to the left side** / **Move to the right side**), floats it in a
window of its own (**Float in own window**) or hides it.

- The panels on one side stack in one column, always in the order Pages, Panels, Devices,
  Symbols, Properties, Comments. A side with no panel shown has no column, and the canvas takes
  the room.
- Drag a column's edge to make it wider or narrower (160 to 620 points). Every panel in the
  column keeps that width; a hidden panel keeps the width it had, and a panel moved to the other
  side takes the width of the column it joins. The width is kept when you let go of the edge.
- The canvas always keeps at least 300 points. In a window too narrow for that, the columns and
  the assistant are drawn narrower, and if that is not enough the right column, then the left
  one, is left out, for as long as the window stays that narrow. Their kept widths do not
  change: widen the window and they are back as they were.
- Panels shows only once the project has a panel layout, and Comments only while the page shown
  has review comments, as before.
- The thread of a review comment and the fields of the selected item are in Properties. With
  Properties hidden, selecting an item on the sheet, or picking or adding a comment, shows
  Properties again, on its side and at its width. Hide it again and it stays hidden until the
  next pick.
- The assistant is a column of its own: its heading's **⋯** menu moves it to the other side,
  and its width is kept too. The layer list stays a small window of its own.
- **Save panel layout**, **Restore panel layout** and **Reset panel layout** (View tab, Panel
  layout group; View > Dockable panels) keep the layout as you have it, bring the kept one
  back, or go back to the built-in layout above.

### Floating panels

**Float in own window** takes a panel out of its column and shows it in a window of its own,
which can go anywhere, a second monitor included. It works on the same open project as the
main window, so a pick there shows in the floating Properties at once.

- The floating window's **⋯** menu has **Dock left** and **Dock right**, which put the panel
  back in the main window on that side. Closing the floating window docks it again on the side
  it had. Hiding it from View > Dockable panels hides the window; shown again, it floats again.
- The window opens where it was and at the size it had last time (320 by 520 points the first
  time). The place and size are kept a second after you stop moving or sizing it. Some systems
  (Wayland, for one) do not tell an app where its windows are; there the system places it.
- Where the system cannot open a second window, the panel floats in a small window inside the
  main one instead.
- With no project open, floating panels show nowhere, as the docked ones. Panels and Comments
  open their window only when they have something to show, as their columns do, and every
  floating window closes while an import runs, back when it is done.
- A value typed in a floating window is entered before a save, close or exit, as one typed in
  the main window is.
- The keyboard shortcuts (Ctrl+S, Ctrl+Z, Delete, the tool keys and the others) work in a
  floating window as in the main one. A text field there keeps its own Ctrl+A, Ctrl+Z, Ctrl+Y
  and typed letters, as in the main window. Enter and Escape, which end or drop a shape being
  drawn, work in the main window only.

Everything here is kept in the [preferences](preferences.md#panel-layout).

## The toolbar

The classic toolbar is the default. Its buttons come in groups, left to right. Hovering a button
shows its name, its key in brackets when it has one, and on a second line what it does. A
button for the tool in use, or a switch that is on, is drawn highlighted. A button that cannot
be used right now (Save with nothing to save, Delete with nothing selected) is greyed out. When
the window is narrow, groups move to a second row rather than being cut off.

| Group | Button | Tooltip |
| --- | --- | --- |
| Project | New project | Create a new project folder (also a git repository) |
| | Open | Open a project folder |
| | Save | Save all changed pages |
| History | Undo | Undo the last change |
| | Redo | Redo the last change you undid (Ctrl+Shift+Z works too) |
| Clipboard | Cut | Cut the selection |
| | Copy | Copy the selection |
| | Paste | Paste at the pointer; devices get the next free tags |
| Draw | Select | Select and move |
| | Symbol | Place the symbol chosen in the library picker |
| | Wire | Draw a wire: click a pin or point, then the other end |
| | Black box | Draw a black box for a device without a symbol: drag its rectangle, click its edges to add connection points, then click inside it (or press Enter) to tag it |
| | Rotate | Rotate the selected symbols 90°, the symbol being placed, or the device picked on a panel layout |
| | Mirror | Mirror the selected symbols left to right, or the symbol being placed |
| | Delete | Delete the selection |
| Graphics | Text | Write a text on the sheet: click where it goes |
| | Line | Draw a line: click both ends |
| | Rectangle | Draw a rectangle: click two corners |
| | Circle | Draw a circle: click the centre, then a point on it |
| | Arc | Draw an arc: click the centre, the start and the end (it runs clockwise) |
| | Polyline | Draw a polyline: click each point; double-click or Enter ends it, a click on the first point closes it |
| | Dimension | Draw a dimension: click both points to measure, then where the dimension line goes |
| | Revision cloud | Draw a revision cloud with the latest revision: click two corners |
| | Revision table | Place the page's revision table: click its top-left corner (Delete takes it off) |
| Pages | New page | Add a schematic page |
| | Cover page | Open the cover page and edit the project's name and fields; they show on the cover and every title block |
| | Page template | Edit the frame's reference columns and the title block's boxes, shared by every page |
| | Duplicate page | Copy this page; its devices get the next free tags |
| | Page properties | Edit this page's number, title, sheet size and its own title-block values |
| | Delete page | Delete this page (asks first) |
| View | Zoom in | Show the page larger |
| | Zoom out | Show the page smaller |
| | Fit page | Show the whole page |
| | Grid | Show or hide the grid |
| | Layers | Show, hide and lock drawings, wire numbers, cross-references, comments and scanned sheets on the canvas |
| Library | Library manager | Manage the project's library sources and symbols ([library-manager.md](library-manager.md)) |
| | Library | Compare the project's library items with the library |
| | Update | Take the newer library versions of the project's symbols and parts, then show the library status |
| | New symbol | Draw a new symbol and save it into a library folder |
| | Edit symbol | Change a library symbol (the selected one, or pick one) |
| Versions | Commit | Record a version of the project |
| | Branch | Start a branch from this version |
| | History | Show the version history as a subway map |
| Session | Share session | Let colleagues on the network work in this project with you; you let each one in |
| | Join session | Work in a colleague's shared project: pick their session and ask to join |
| Review | Comment | Pin a review comment on the sheet: click where it goes |
| | Page history | Who changed this page, when, and what they changed |
| Output | Check | Check the project for problems such as devices drawn twice, contacts without a coil, shorts and open pins |
| | Reports | Show the contents, parts, devices, wires, nets, terminals, cables, PLC I/O, PLC cards, locations and networks as tables |
| | PDF | Export all pages and the reports to PDF |
| Assistant | Assistant | Show or hide the AI assistant: tell it what to draw or change and it works in the open project |

Two switches sit at the right end of the toolbar: **Dark mode** (switch between the light and
dark interface) and, at the very end, **Layout** (switch between classic toolbars and the ribbon).
The group names above are only for this page; the classic toolbar separates groups with a thin
line and shows no names.

## The ribbon

The ribbon shows the same commands as labelled buttons on tabs, with each group's name under
it. The tabs follow the menus: every command of the menus is on one tab, once. The tabs and
their groups are:

- **File**: Project (New project, Open, Open archive, Recent projects, a drop-down list of the
  projects opened lately, Project manager, Save, Save as, Save as template, Close project), Export (PDF, SVG/DXF, AutomationML,
  Cut list, WAGO marking, WAGO configurator), Settings (Project properties, Translations), Exit.
  It is a tab like the others, not a full-window page.
- **Home**: Draw (Select, Symbol, Wire, Black box, Rotate, Mirror), Insert (Auto-wire, Macro,
  Picture, Save as macro), Edit (Undo, Redo, Cut, Copy, Paste, Duplicate, Select all, Delete), Graphics.
  The ribbon opens on this tab. In a window about 1760 points wide or wider its groups fit on
  one row; narrower, they wrap onto more rows.
- **Pages**: Pages (also Move page up or down, New folder, Move to folder, Rename
  folder), Panels (Panel layout, Door layout, Arrange devices, Copy and Delete panel layout).
- **View**: Navigation (Previous page, Next page, Go to page), Zoom (Zoom to area, Fit page,
  Zoom in, Zoom out, Pan), Drawing options (Grid, Snap, Orthomode, Object snap, Line weights,
  Parameters), Dockable panels (Pages, Panels, Devices, Symbols, Properties, Comments,
  Layers, Assistant), Panel layout (Save, Restore and Reset panel layout), Appearance (Layout,
  Dark mode). **Go to page** asks
  for a page number or a part of a page title and opens the page with that number, else the
  first page whose title holds the text (case does not matter). **Zoom to area** fits the view
  to a rectangle dragged on the page (where the button is let go is its far corner); **Pan**
  makes a left-button drag move the view until Escape. Both work in the panel layout view
  too, and while either is on a left click only zooms or pans: it picks or moves nothing and
  opens no cross-reference or comment. **Orthomode** keeps lines, polylines and dimensions
  drawn on the canvas horizontal or vertical. **Object snap** lets a drawing click land exactly on a pin or a graphic's endpoint,
  midpoint or circle centre nearby, marked with a small square. **Line weights** off draws
  every line of the page thin on the canvas, and the device outlines and wire routes of
  the panel layout view (exports are not changed). **Snap**, **Orthomode**,
  **Object snap**, **Line weights** and the grid spacing, snap step and object snap kinds set
  in **Parameters** are kept in the preferences.
- **Import**: Projects and drawings, Libraries and parts, Data (PLC addresses, WAGO articles
  back): the entries of File > Import.
- **Library**: Library (Library manager, see [library-manager.md](library-manager.md), Library,
  Update), Symbols (also Import symbols).
- **Tools**: Check (Check, Check while drawing), Documents (Reports, PLC racks), Wiring (Number
  wires, Terminal strips, Wire values by potential), Find: the entries of the Tools menu.
- **Versions**: Versions, Review, Session.
- **Help**: Report a problem, Request a function, Something is missing.

## Left panel

- **Pages** (with a count): every page as number and title; click one to open it. Double-click
  opens its page properties, or for the cover page the cover page form. Right-click for Page
  properties, Duplicate page, Move page up, Move page down, New folder, Move to folder, Rename
  folder and Delete page. A page a colleague has open in a shared session is shown in italics
  with their name, and is read-only for you. **+ Cover page** shows when the project has no
  cover page.
  - **Folders**: pages in a folder (book) are listed under the folder's row, which shows where
    its first page comes; click the row to close or open it, right-click it for Rename folder.
  - **Dragging pages**: drag a page's row onto another page to give it that page's place (and
    folder), as that many Move page up / down steps would: the numbers stay in their places.
    Drop it on a folder's row to put it in that folder, directly after the folder's last page.
    Each drag is one undo step, and is refused with a message when a colleague has one of the
    pages it renumbers open. The cover page is not dragged, put in a folder or given another
    page's place.
- **Panels** (only when the project has panel layouts): click one to show it on the canvas.
  Hovering shows its size and how many devices it holds. Right-click for Arrange devices and
  Delete panel layout.
- **Devices** (with a count): every device tag in the project. Hovering shows the pages it is
  on; a click opens its first page with it selected. For a terminal, right-click offers to
  export the markers of its strip.

## Right panel

- **Symbols** (with a count): the library, with a search box. Click a symbol to start placing
  it. A filled dot means the symbol is already in the project; a symbol in italics comes from
  the library and is copied into the project when you place it. Hovering shows its id and
  description.
- **Properties**: what is selected. With nothing selected it shows the page number, title and
  how many symbols and wires it has. For one symbol it shows
  its device tag, description, rotation, position and pins, and the device's part,
  accessories and device properties. For a wire it shows its wire number, potential, cable,
  core and bends, and its length when both its devices sit on one panel layout (estimated
  through the ducts, as [`panel lengths`](panel-layouts.md#wire-lengths) does). With several items selected it says how many; for several wires a value you
  type is set on all of them. With a panel layout shown it shows the layout's name and plate
  size. On a page someone else has open the values are shown but cannot be changed.
- **Comments** (with the count of open ones, only while the page has review comments): the
  page's review comments, open ones first; click one to show it.

## Assistant panel

**Assistant** (Ctrl+J) shows or hides it, and the choice is remembered. Its header has
**Settings**, **New** (start a new conversation), **⋯** (move it to the other side) and **×**
(hide it). You type your request at
the bottom: Enter sends, Shift+Enter starts a new line. While it works it says so and offers
**Stop**. See [assistant.md](assistant.md) for setting it up.

## Canvas

The canvas shows the open page or panel layout. On a page a colleague has open it shows
"Read-only: (name) has this page open". **Layers** opens a small window with a Show and a Lock
box for each layer: Drawings and notes, Wire numbers, Cross-references, Review comments and
Scanned sheets. A locked layer is shown, but nothing on it can be picked.

## Status bar

From left to right:

- the tool in use (Select, Place symbol, Draw wire, Text, Line, and so on), as a coloured label;
- the pointer position on the sheet, `X` and `Y` in mm (dashes when the pointer is off the canvas);
- the zoom in percent;
- the last message, such as what a command did or why it was refused.

On the right:

- **Saved** with a green dot, or **Unsaved changes** with an orange dot;
- the current git branch, when the project has one;
- with **Check while drawing** on, the check result, such as "Check: no problems" or
  "Check: 1 error, 2 warnings" (red for errors, orange for warnings, "…" while it runs).
  Click it to list the problems.
