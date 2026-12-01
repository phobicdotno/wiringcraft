# Library manager

The Library manager is one window over the project's library sources and its own copies of
library items. Open it with **Library > Library manager** in the classic menus, or **Library
manager** on the ribbon's Library tab. It belongs to the project it was opened in: opening or
closing a project closes it.

Every change made in the window is one undo step of the project (Edit > Undo takes it back).
The sources, the lock and the pages are written with the project's next save, like any other
edit. A symbol copy's file is written at once when it is renamed or its category is set; the
file of the id a rename replaces, or of a deleted copy, stays until the next save, so a project
closed without saving still finds every symbol its saved lock pins.

The window has a tab per kind of item. Today it has two: **Library sources** and **Symbols**.
Manufacturer parts, macros, title blocks, cable types, wire termination types, terminal types
and the classification tree follow as their own tabs (issue #2035).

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
  says when it is done.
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
  - **Set category** moves the copy to another category.
  - **Delete** removes the copy. It is refused while a page places the symbol, and the message
    names those pages.
  - Rename and Delete are also refused while one of the project's macros (its `macros` folder)
    or its own part copies names the symbol by its id; the message names them.

In a shared session the window shows everything but changes nothing (sources and symbols
alike): stop sharing, or leave the session, first. Sync still works.
