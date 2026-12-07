# Known gaps and where they are tracked

Audit for issue #49 (November 2026): every known limitation, open branch and code marker, and
the todo that covers it, or why it has none. New gaps go straight to the todo list (see
[CONTRIBUTING.md](../CONTRIBUTING.md)); this page is a snapshot, not the list itself.

## How the audit was done

- **Code markers:** searched `crates/` and `tools/` for `TODO`, `FIXME` and `XXX`. None are left
  (the only hits are the `\U+XXXX` escape described in `crates/wc-pdf/src/vector.rs` and
  `crates/wc-import/src/dxf.rs`).
- **Limits in code:** searched for "not supported", "not yet", "left out" and "skipped" in
  `crates/`. Most hits are deliberate, documented behaviour (hostile input is skipped with a
  warning); the real feature gaps are listed below.
- **README and docs:** read `README.md` and `docs/manufacturer-data.md`.
- **Branches:** every remote branch not merged into `main` was checked against its pull request
  (last checked 27 November 2026).

## Branches

There are 697 remote branches besides `main` (27 November 2026, 06:45 UTC). 660 of them belong
to a merged pull request (squash-merged, so git does not see them as merged); they hold no lost
work and can be deleted. `app/file-pickers` (#344), `app/imports` (#349) and
`import/dwg-2013-2018` (#299), open at the last check, are among them now. Three push tests
(`claude/clmssi-pushtest`, `claude/project-thread-1cr96r-pushtest`,
`claude/project-thread-y5me9f-pushtest`) hold nothing `main` lacks and can be deleted. Seven
belong to a pull request closed without merging, whose work reached `main` another way:

| Branch | Pull request |
|---|---|
| `claude/issue-418-pdf-runlength` | #432 (the same work went in with #427, fixing #418) |
| `claude/clmssi-cli-broken-pipe` | #566 (#550 was fixed on `main` another way) |
| `import/follow-ups` | #646 (replaced by #660, #645 and #648) |
| `claude/clmssi-vendorpins623` | #647 (the same fix went in with #660) |
| `claude/fix-main-pdf-panel-field` | #996 (the same change went in with #995) |
| `claude/project-thread-y5me9f-fix-panel-drag-test` | #1037 (the same fix went in with #1036) |
| `claude/issue-1092-unsaved-buttons` | #1112 (#1092 is closed) |

All seven can be deleted. The other 27 are work in progress on 27 November: branches of open
pull requests, or pushed with no pull request yet.

## Import

| Gap | Where it shows | Todo |
|---|---|---|
| EDZ exchange files: only the multi-line representation, variant A, of an EPLAN macro (`.ema`) becomes a symbol; panel layout, overview, single-line and 3D representations and other variants are counted, not imported. Symbols from EPLAN's own libraries (coils, contacts, lamps) are drawn as the WiringCraft symbol of the same kind, not with EPLAN's drawing, and connection points placed from those libraries keep their pin but not their drawing. Text alignment numbers are read as left, centre, right in rows of three (inferred), and only the horizontal part is used. Connection points that only other multi-line variants (or, without those, the overview) hold are added to the symbol as pins in a column to the right of its drawing, without their drawing (#511); symbols from EPLAN's own libraries get one pin per connection point designation (a terminal with 4 designations has 4, in top and bottom pairs a grid step apart, since #512) but their pin positions follow WiringCraft's drawing of the same kind, not EPLAN's; category 502 is drawn as fuses, one per pair of points (inferred from maker macros); connection point designation text placements are not mapped (the device tag and the connection point descriptions, A186, go where the macro shows them, and each description is kept on its pin, also on the pins taken from other variants or the overview, since #1877); a macro whose maker cannot be told (no part names it and the archive holds parts of several makers, or none) keeps the id `eplan.<file name>`, with a warning, and can still be overwritten by another archive's macro of the same name | `crates/wc-import/src/edz/macros.rs` | #1873 |
| EPLAN project import (`.elk`): connection point descriptions are not read, so the imported devices' pins have none. The field that holds them in an `.eod` function record has not been confirmed (EDZ macros keep them in `A186`, which by the importer's numbering would be field `60186`, but no sample here has one), and the import shares one symbol among all devices with the same connection point names, so a description would need a symbol per device. A project from a user with such descriptions is needed to find the field | `crates/wc-import/src/eplan.rs` | #1877 |
| SolidWorks Electrical: symbol and page graphics come from the archive's DWG files (`Block/<name>.dwg`, `Projects/<n>/Drawings/<page id>.ewg`); the file layout is checked on synthetic archives only, texts of a symbol scaled differently along x and y keep their size from the mean scale (its circles and arcs are drawn as ellipses since #307), and a bare database import still draws boxes | `crates/wc-import/src/swe/drawings.rs` | Known limit: no real archive to check against |
| SolidWorks Electrical: page revisions, and the project's revision and checked by from the book's revision rows (since #170), are read from `tew_revision` by column name (the layout is not published), checked on synthetic databases only; with several books the first book's row wins, with a warning when they differ | `crates/wc-import/src/swe.rs` | Known limit: no real database to check against |
| SolidWorks Electrical libraries (`import swe-library`): catalog parts bring their terminals as a text property, not as pins of a symbol; library blocks are drawn from their DWG files (#59), and blocks without a readable DWG file in the archive stay box symbols | `crates/wc-import/src/swe/library.rs` | Known limit: a catalog part names no symbol, so its terminals stay a property |
| PDF trace: pictures in other sample layouts than 1-bit gray, 8- or 16-bit gray and RGB and 8-bit CMYK, are refused ("not supported yet"). LZW, CMYK and 16-bit are read since #171; CCITT fax (G3 and G4), JBIG2 and JPEG 2000 since #271, RunLength since #418, checked on small generated samples only (a JPEG 2000 alpha channel is dropped; JBIG2 symbol dictionaries shared through `JBIG2Globals` are tested since #518, and a picture that refers to a segment neither it nor its `JBIG2Globals` holds in full is refused with a message instead of coming out blank since #523; segments after the end of the file segment are not read). The JBIG2 decoder stops once its bitmaps (regions, pattern and symbol dictionaries, page) go over a 256 MiB limit, half for the shared `JBIG2Globals` segments and half for the page, less what symbol dictionaries keep outside it, their decoder contexts and export lists (counted from their headers); text-like scans with symbol dictionaries are read since #423, with the crates.io `hayro-jbig2` 0.5 release since #517 | `crates/wc-import/src/pdf.rs`, `crates/wc-import/src/pdf_codecs.rs` | Known limit: checked on small generated samples only |
| SolidWorks Electrical cabinet layouts: items are sorted by block name (rail, duct, plate) since the database has no item kind; a footprint without a box size takes the box round its block's DWG drawing, else its catalog part's width and height, else 18 x 90 mm; upright rails are left out (WiringCraft rails run left to right) | `crates/wc-import/src/swe/cabinet.rs` | Known limit: the database has no item kind, so sorting by name stays |
| SVG symbols: the import gives no warning for an element it skips. `<use>`, `<image>` and other elements are skipped; `style` is read only for fill, fill opacity 0, fill rule, font size, text anchor, display and visibility; a filled path whose sub-paths cross each other is filled as if they were nested or apart, not where they overlap; a `<tspan>` moved only with `dx`/`dy` stays on its text's line | `crates/wc-import/src/svg.rs` | None open. Fills (#952), text size and alignment from `style` (#953), ellipses (#900) and filled paths with holes (#1134) are done |
| KiCad symbols: old `.lib` libraries (KiCad 5 and before) are read since #1839, rewritten as `.kicad_sym` first; their descriptions come from the `.dcm` file of the same name beside them (#1853; not from a `.dcm` inside a zip, and its keywords are not read); alternate body styles and hidden pins are left out, with a warning; fields shown on the symbol, such as Value, come in as texts, and hidden ones are left out; units after the 64th are not read | `crates/wc-import/src/kicad.rs` | Known limit for `.dcm` descriptions and the 64 units (real parts have a few) |
| QElectroTech elements: the letter code is taken from the element's `label` information only when it reads as a reference (`-K1`, `PG2`), else it is left empty; a text keeps its centre or right alignment only when the file anchors its place to the alignment (`anchor="alignment"`), else it comes in left-aligned at its left end, and the lines of a multi-line text are not lined up | `crates/wc-import/src/qet.rs` | Known limit: QElectroTech's label is free text, and without the anchor the file gives no point other than the left end |
| Binary DXF | `crates/wc-import/src/dxf.rs` | Not planned: the error tells the user to save as ASCII DXF, which every CAD program can do. |
| DWG | `crates/wc-import/src/dwg.rs` | Read for AutoCAD 2000 to 2018 drawings only (`AC1015` to `AC1032`; AutoCAD releases after 2018 still save in the 2018 format, so their drawings are read too; 2007 checked against one real file, #215; 2013 and 2018 against 143 real files, #292; 2000 written from the specification and read without errors from two real block drawings, what they draw not yet compared, #2028; 2000 polylines, which list only their first and last vertex, follow the chain of next-entity handles between them and fall back to handle order with a warning when it is broken (#2046); the class section is read as the specification gives it: 2007 without the second size field, 2010 and 2013 with it from maintenance release 4, 2018 always with it; the class layout of 2007, 2013 and 2018 has only been checked with drawings the tests write, and a class section that cannot be read gives a warning and the drawing is still read); 2000 and 2004 texts in a code page the reader has no table for (the multi-byte Chinese, Japanese and Korean pages, the DOS pages, ISO 8859 pages other than 8859-1) are read with the legacy decoder, UTF-8 when the bytes are and else as Windows-1252, with a warning; a DWG page import (`import page-dwg`, and the app's File > Import > DWG page, which runs the same code since #600) uses this reader and turns to an installed DWG to DXF converter only for a file it refuses (#600). Multi-line attributes of 2018 drawings are counted and skipped: #300. |
| STEP (3D) | `docs/manufacturer-data.md` | Later: 3D belongs to the one-way export to SolidCraft (phase 5). |

## Editing and app

- **Page folders and older versions (#2033):** a page's folder is saved as a `folder` field in
  its page file. A WiringCraft version from before folders opens such a project, but drops the
  folders when it saves: every page lands outside every folder. There is no format version that
  would stop an older version from saving, by design (the field is optional).
- **Folders inside folders (#2033):** a folder holds pages only. `/` and `\` are refused in
  folder names so they stay free for nested folders later.
- **PDF bookmarks by folder (#2033):** the table of contents groups pages by folder, but the
  PDF writer makes one flat bookmark per page (it has no nested bookmarks), so the bookmarks are
  not grouped.

Fixed since the first audit: wire route styles (#52), Delete in the wire right-click menu (#88),
row letters and grid coordinates (#54), slow assistant tools off the window thread (#67),
editing a page's own title-block fields in the app, CLI and assistant (#169), File > Import
off the window thread with its progress shown (#356), the assistant's `get_report` reading the
plc-cards and networks reports (#537), dimensions and filled polylines in `add_graphic` and
`update_graphic` (#539), `run_command`'s description naming every command (#540), and the
starter library's timer relays, motor protection, process switches, sensors, drives, special
terminals and lamp and button colours (#531 to #536, #538).

## Shared sessions

Shared sessions (#43) are done: the core (#79), the network transport (#74), discovery (#75) and
the app's Share session and Join session (#76) are in. In a session the app sends every change to the open page as one page
edit and project-level changes (devices, comments, panels, pages, project properties) as project
edits. Tools that change pages nobody else has open (wire numbering, a tag renamed on every page)
send those pages together as one change (#77); wire numbering leaves pages other people hold as
they are and says which. Undo takes back your own latest change, and "Undo this change" in the
session's change list takes back any change whose parts were not changed again since (#78).
Updating a symbol or part from the library during a session sends the new version to everyone
as one change, refused when someone else updated it first or when wires in the session end on a
pin the new version drops; undoing it puts the old version back in every copy (#197). An undo
is refused while a wire ends on a pin the version it brings back does not have, for example a
pin the update added that has been wired since: move or remove that wire, then undo again. A
joining copy takes a symbol the session did not send from its own libraries only in the version
the session pinned; otherwise it reports the symbol as missing. A page, device or jumper that uses
a symbol or part the session does not have yet waits in the window until the session takes the
item, however long that takes, and the session window says what it waits for (#198). Other changes
go out and others' changes keep coming in meanwhile. When the session changes that same page,
device or the project properties before it takes the item, the waiting change is dropped and a note
says so; a change of the page's number alone keeps it. Undo while a change waits takes that change
back here only. For the first few seconds after an item is sent, while the session answers,
everything waits, as before. The host refuses a page that places a symbol the project does not lock
(#286); placements a page already had stay editable. It also refuses a change or an undo that
gives a page a number another page has, as when two people renumber at once (#748); pages that
already shared a number stay editable.

Host and guests must run builds with the same session protocol version
(`wc_share::PROTOCOL_VERSION`, raised whenever a message changes). A guest on another version is
turned away when it asks to join (#201). A guest from this build on shows a message naming both
versions in Join session, and marks announced sessions on another version; a guest from before
versions were sent (counted as version 0) only shows that the host declined.

## Planning and integrations

| Gap | Todo |
|---|---|
| Full EPLAN / SolidWorks Electrical feature list with triage | Done (#55): [feature-matrix.md](feature-matrix.md) |
