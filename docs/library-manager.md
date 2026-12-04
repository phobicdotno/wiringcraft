# Library manager

The Library manager is one window over the project's library sources and its own copies of
library items. Open it with **Library > Library manager** in the classic menus, or **Library
manager** on the ribbon's Library tab. It belongs to the project it was opened in: opening or
closing a project closes it.

Every change made in the window is one undo step of the project (Edit > Undo takes it back).
The sources, the lock and the pages are written with the project's next save, like any other
edit. A renamed symbol copy's file is written at once under its new id; the file of the id a
rename replaces, or of a deleted copy, stays until the next save. A new category reaches the
copy's file only with the next save. So a project closed without saving still finds every
symbol its saved lock pins, in the version it pins.

The window has a tab per kind of item. Today it has nine: **Library sources**, **Symbols**,
**Manufacturer parts**, **Macros**, **Wire terminations**, **Cable types**, **Terminal types**,
**Classification** and **Title blocks** (issue #2035).

## Library sources

The project's library sources are the `[[library]]` tables in `project.toml` (see
[library-format.md](library-format.md)). The tab lists them in order, with their name, kind
(`folder` or `git`), location and, for a git source, the branch, tag or commit used. A git URL
is shown without a user name, password or query.

**The order decides which source wins.** When two sources hold a symbol or part with the same
id, the project takes it from the one listed first. The project's own copies (the `vendor/`
folder) are used before any source, so changing the order changes what a symbol is taken from
the next time it is placed or updated, not what the pages already draw.

- **Up** and **Down** move a source one place.
- **Remove** takes a source off the list. The project keeps its copies of the items it uses.
- **Sync** (git sources only) clones the repository into the local cache, or fetches it again,
  as `wiringcraft-cli lib sync` does for every source. It runs in the background; the window
  says when it is done, or, when the window was closed meanwhile, the main window's message
  line does. While a source syncs, its Sync button stays off, also after the window is closed
  and opened again. A sync holds a lock file in the cache (`locks/<name>.lock` beside
  `git/<name>`), so a `lib sync` of the same source at the same time (or the app's, while
  `lib sync` runs) waits a moment and then stops with "another sync of this source is
  running" instead of writing into the same folder. The lock goes with the program that
  holds it, also when that program ends without letting go.
- **Add a source**: a name, the kind, and the folder (relative to the project or absolute) or
  the git URL, plus an optional reference for git. The checks are those of
  `wiringcraft-cli lib add`: the name must be a valid id that no other source has (ignoring
  case), the kind `folder` or `git`; the window also asks for a location. The new source goes last, so it loses to the others; move
  it up when it should win. A new git source has to be synced once before its items show.

## Symbols

The tab lists every symbol of the project's own copies and of each library source, grouped by
category (a symbol without one is under "(no category)"). The search box keeps the symbols whose
id, name, category or description hold every word typed; while searching, every group is open.

Each row shows the id, the name and where it comes from: **project copy** (the project's own
copy in `vendor/symbols`, pinned in `library.lock`) or **library** and the source's name. When an
earlier source or the project's copy has the same id, the row says which one wins.

Pick a symbol to work on it:

- **Open in symbol editor** opens it in the symbol editor, where it is saved into a library
  folder as Edit symbol does.
- **Rename**, **Set category** and **Delete** change the **project's own copies only**. A library
  source's files are not written from the Library manager: to change a library symbol, open it
  in the symbol editor.
  - **Rename** gives the copy a new id; every placed symbol that uses it follows. An id that the
    project or a library source already has (ignoring case) is refused, and a black box's own
    symbol is not renamed. A new id that differs from the old one only in letter case is
    refused too: on Windows and macOS both name the same file.
  - **Set category** moves the copy to another category. When the project lists categories
    (Classification tab), the **▾** next to the field lists them as full paths
    (`Motors/AC motors`): picking one fills the field, so the same path is used instead of
    typed. Typing a category stays possible.
  - **Delete** removes the copy. It is refused while a page places the symbol, and the message
    names those pages.
  - Rename and Delete are also refused while one of the project's macros (its `macros` folder)
    or its own part copies names the symbol by its id; the message names them. When no library
    source has a symbol with that id (only the project's copy does), a library source's part
    that names it refuses them too ("part X of library Y"): once the copy is renamed or gone,
    placing that part would take a symbol id nothing has.

## Manufacturer parts

The tab lists every part of the project's own copies and of each library source. **Group by**
picks the grouping: **Maker** (a part without one is under "(no maker)") or **Category**. A
part's category is its `Category` property when it has one (in any letter case), else the
category of the symbol it is drawn with, else "(no category)". The search box keeps the parts
whose id, maker, order number, description, or a property's name or value hold every word
typed; while searching, every group is open.

Each row shows the order number, the description and where the part comes from (**project
copy** in `vendor/parts`, pinned in `library.lock`, or **library** and the source's name), with
the id as its tooltip. When an earlier source or the project's copy has the same id, the row
says which one wins.

- **New part** empties the form below: a maker, an order number, a description, the symbol the
  part is drawn with (a symbol id, optional) and its properties, one `Name = value` a line.
  **Create** makes the part in the project: its id is made from the maker and order number
  (lower case, other characters as `-`, for example `acme.r-1`), it is pinned in the lock to
  the source `project`, since no library has it (Library > Update leaves it alone while no
  library has that id), and its file in `vendor/parts` is written by the project's next save.
  It is offered at once in a device's part picker; undone and saved, it leaves no file. A part
  without a maker or an order number is refused, and so is an id the project or a library
  source already has (ignoring letter case, as file names on Windows and macOS do): give the
  device that library part instead.
- Pick a part to fill the form with its fields. Above the form the tab says whether the part
  has a footprint drawing and a 3D model, and their sizes, so it is clear whether Attach adds
  or replaces one. For a **project copy**:
  - **Save changes** gives the copy the form's maker, order number, description, symbol and
    properties. Its id, contacts, footprint and 3D model stay; the id is not renamed. A value
    changed since the part was picked (on the Cable types tab, elsewhere, or by Undo) is kept
    for each field, and each property by name, left as it was in the form; one changed in both
    places is refused, naming it. Spaces around a value do not count, and a category rename
    (or its Undo) counts as a change made elsewhere.
  - **Delete** removes the copy. It is refused while a device (as its part or an accessory) or
    a terminal-strip jumper uses it, and the message names them.
- A **library source's** part is shown but not changed here: Save changes and Delete are
  refused.
- **Attach footprint drawing** and **Attach 3D model** (any part) are the panel layout's
  buttons of the same name: the same file picker (or a typed path where no picker opens), and
  the same import as `wiringcraft-cli import footprint-dxf` and `import model-step`. As there,
  the drawing or model size is stored with the part **in the library source the project takes
  it from**, and the project's copy follows as one undo step. A part only the project has (one
  made with New part) is in no library, so attaching to it is refused with that reason. A
  part from a **git** source is refused too: the next sync resets that source's local copy,
  so the attachment would be lost; the message says to add it in the source's repository and
  sync (#2081).

A new copy and Save changes are written to the copy's file by the project's next save, like the
lock that pins them (Undo and Redo change them in the project only until then). A deleted
copy's file stays until the next save, as for symbols. So a project closed without saving keeps
every part file as its saved lock pins it: no thrown-away edit comes back as a local change,
and no unpinned file is left behind.

## Macros

The tab lists the project's own macros (its `macros` folder) first, then each library
source's, in the sources' order, each group by name. A row shows the macro's name, its file id
and how many variants (value sets) it has; its description is the tooltip, and a file that
cannot be read says so. **Search** looks for every word typed in the name, file id and
description. Insert a macro from Insert > Macro as before.

For a **project macro**:

- **Rename** gives it the name typed. Its file takes the name's id (`Motor starter` becomes
  `macros/motor-starter.json`), so a From table… rule naming the old id must be changed too.
  A name whose id another project macro has (in any letter case) is refused.
- **Delete** removes its file.
- **Move to library** writes it into a library source's `macros` folder and deletes the
  project's file. Refused when that source has a macro of the same id, and for a **git**
  source, whose local copy the next sync resets (add it in that repository instead).

A **library source's** macro is not changed here; **Copy to project** copies it into the
project's `macros` folder under its own id (refused when the project has one), where it can be
renamed and its placeholders edited.

Unlike symbols and parts, macro files are written at once: each change is one undo step that
puts the files back as they were (Redo does it again). Undo of Move to library brings the
project's file back; the library's copy stays.

## Wire terminations

The project's wire termination types: the end treatments (`ferrule 1.5 mm² 8 mm`, `ring lug
M5`) that a wire's **From end** and **To end** fields in the Properties panel offer on their
**▾** button, so the same text is picked each time instead of typed. The list is kept in
`project.toml` (`terminations`) and saved with the project.

A wire end keeps its treatment as text, so one the list does not have still works. The tab
lists the project's types in their order, then those only wire ends or the wire values by
potential use, marked **not listed**. Each row says how many wire ends and rows by potential
use it. Pick a row to work on it; letter case and spaces around a name do not count.

- **Add to list** adds the name typed at the end of the list. A name already listed is refused.
- **Rename** gives the picked type the name typed, in the list and on every wire end and row by
  potential that uses it. A name another listed type has is refused.
- **Remove from list** takes the picked type off the list. The wire ends that use it keep it.

Each change is one undo step of the project.

## Cable types

A cable type is a manufacturer part whose `Kind` property is `Cable` (see
[cables.md](cables.md)). The tab lists the cable types of the project's own copies and of each
library source, grouped by maker, with their core count and cross-section; the search box
works as on the parts tab. The same parts show on the **Manufacturer parts** tab too.

Pick a cable type, or press **New cable type**, to fill the form:

- **Maker**, **Order number** and **Description**, as for any part. The id is made from the
  maker and order number.
- **Core cross-section**, such as `1.5 mm²` or `18 AWG`. A size that is not above 0 is refused.
- **Outer diameter**, such as `8.4 mm`: what a wire duct's fill counts for a cable of this
  type. A size that is not above 0 and up to 200 mm is refused.
- **Cores**, one a line: the core's name (a number or a colour code, as a wire's **Core** field
  names it), then optionally a space and its colour: `1 BN`, `2 BU`, `PE GNYE`. Two cores with
  the same name (ignoring letter case), or a comma in a name or colour, are refused.

The values are kept as the part's properties `Kind = Cable`, `Cores` (the count), `Core colours`
(`1 BN, 2 BU, PE GNYE`; left out when the cores are just numbered without colours),
`Core cross-section` and `Outer diameter`: the names `import swe-library` writes, so an imported
cable type opens here as it is. **Save changes** keeps the part's symbol and every other
property. A value changed since the cable type was picked (on the parts tab, or
by Undo) is kept for each field left as it was, and a field changed in both places is refused.
A stored `Cores` count that gives no cores (not a number, or above 500) is not saved over:
type the cores first. **Create**, **Save changes** and **Delete** change the project's own copies only, as on
the parts tab (Delete is refused while a device uses the part); a library source's cable type
is changed in its library.

## Terminal types

The project's terminal types: the kinds of terminal block (`feed-through 2.5 mm²`, `PE`,
`fuse`, `disconnect`) that a terminal's **Terminal type** row in the Properties panel offers on
its **▾** button, so the same text is picked each time instead of typed. The list is kept in
`project.toml` (`terminal_types`) and saved with the project.

A terminal keeps its type as text, in its device's `Terminal type` property (beside `Level`
for a multi-level terminal, see [terminal-strips.md](terminal-strips.md)), so one the list does
not have still works: type it in the device properties, where it can also be cleared. The row
shows for a terminal (a placed symbol with the terminal role) while the list has any type. The
tab lists the project's types in their order, then those only terminals have, marked **not
listed**. Each row says how many terminals have it. Pick a row to work on it; letter case and
spaces around a name do not count.

- **Add to list** adds the name typed at the end of the list. A name already listed is refused.
- **Rename** gives the picked type the name typed, in the list and on every terminal that has
  it. A name another listed type has is refused.
- **Remove from list** takes the picked type off the list. The terminals that have it keep it.

Each change is one undo step of the project.

## Classification

The project's category tree, to file symbols and parts under. A category is a path of names
joined by `/`: `Motors/AC motors` is **AC motors** one level below **Motors**. The list is kept
in `project.toml` (`classification`) and saved with the project.

A symbol keeps its category as text (Set category on the Symbols tab), and a part as its
`Category` property, else its symbol's (as the Manufacturer parts tab groups them), so a
category the list does not have still works. The tab shows the tree in name order: the listed
categories, the ones the project's symbols and parts (those it takes, not those an earlier
source hides) are filed under, marked **not listed**, and every level above them. Each row says
how many symbols and parts are filed right under it; its tooltip is the whole path. Pick a row
to work on it; letter case and spaces around a level do not count.

- **Add to list** adds the path typed. A path already listed is refused.
- **Rename** gives the picked category the path typed: in the list, together with every listed
  category below it (`Motors/AC motors` follows `Motors` renamed to `Drives` as
  `Drives/AC motors`), and on the **project's own** symbol and part copies filed under it or
  below it. A library source's symbols and parts keep theirs: change them in their library. A
  path another listed category has is refused. Typing a path with a `/` moves the category
  below another one.
- **Remove from list** takes the picked category off the list. The categories below it, and
  the symbols and parts filed under it, keep theirs.

Each change is one undo step of the project, a rename with every copy it changed. As for Set
category, a copy's new category reaches its file with the project's next save.

## Title blocks

Every page is drawn with the project's page template, unless it names a saved title block of
its own (below): the frame's reference columns and the
title block's boxes (`[template]` in `project.toml`, edited with **Project > Page template**).
The tab keeps page templates under a name (`[[saved_title_block]]` in `project.toml`), so a
project can switch between, say, an A3 and a customer's title block. Each row shows the name,
the column and box count, **in use** when the pages are drawn with it now, and how many pages
are drawn with it as their own (`3 pages`, their numbers on hover, #2174). Pick a row to work
on it; letter case and spaces around a name do not count.

- **Save current as** saves the page template in use under the name typed, at the end of the
  list. A name already saved is refused.
- **Use for project** draws every page with the picked title block, except pages that name
  another saved title block of their own. A saved title block that
  cannot be used (a hand edit left a column count of 0, say) is refused with the reason.
- **Update from current** replaces the picked title block with the page template in use.
- **Rename** gives the picked title block the name typed, on the pages drawn with it too. A
  name another one has is refused.
- **Delete** deletes the picked title block. The page template in use stays as it is, and pages
  drawn with it go back to the project's; the message names those pages.

Each change is one undo step of the project.

A page can also be drawn with a saved title block of its own: **Page properties**, **Title
block** lists the saved ones (shown once one is saved). The page file keeps the name
(`"template": "A3 customer"` in `pages/<id>.page.json`); the page's frame, title block and
the columns its cross-references count then come from that one, on screen and in the PDF. A
name that is not saved (any more), or one a hand edit left unusable, draws the page with the
project's page template (#2166). A report page is drawn with the project's page template, on
screen and in the PDF, as its report's rows are fitted to it.

In a shared session the window shows everything but changes nothing (sources, symbols,
parts, cable types and macros alike, attaching included): stop sharing, or leave the session, first. Sync still works.
