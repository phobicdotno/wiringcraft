# Pages and drawing from the command line

These commands make a project, manage its pages and draw on them: symbols, black boxes and
wires. Apart from `new`, they work on the project in the current folder; give another one with
`-C <dir>` (or `--project <dir>`) before the command, e.g. `wiringcraft-cli -C pump place ...`.
Positions and sizes are in millimetres. `wiringcraft-cli <command> --help` shows every option.

The commands change the project's files but do not commit them; use `wiringcraft-cli vcs` for that.

## new

```sh
wiringcraft-cli new pump --name "Pump station"
cd pump
```

Creates the folder `pump` with a project in it and makes it a git repository with a first
commit (`--no-git` skips that). The name defaults to the folder's name. A new project has one
page, `p0001`, number 1, marked as the cover page.

`--template <folder or git URL>` starts from a base project instead. Everything in it is copied
except its review comments, its history and symbolic links: pages, settings, title block, library sources,
pictures, macros (`macros/`), device data (`devices.json`) and the vendored library items
(`vendor/`). `{name}` and `{date}` in its title block and page titles become the new project's
name and today's date. A name that is neither a folder (an ordinary file does not count) nor a URL names a template saved with the
app's File > Save as template (in `templates` in the settings folder: `$XDG_CONFIG_HOME`,
`%APPDATA%` or `~/.config`, then `wiringcraft`), as in `--template "Panel standard"`.

A new project has no library sources, so `place` finds no symbols until one is added, e.g.
`wiringcraft-cli lib add builtin folder <path to the library folder>`.

## page

Pages are named by their id (`p2`). The commands below that take `<ID>` also take the page
number. Only `page add` takes the id alone, and `place`, `box`, `box-edit`, `wire` and
`delete` take the page id, not the number.

| Command | What it does |
|---|---|
| `page add <ID> --number <N>` | Add a page. `--title`, `--size` (default `A3`), `--overview`, `--cover`, `--graphic` |
| `page list` | List the pages: id, number, title, symbol and wire counts, the `cover`, `overview` or `graphic` mark, and `folder <name>` for a page in a folder |
| `page folder <ID> <FOLDER>` | Put the page in a folder (book), as the app's Pages panel groups them; `--off` takes it out again. The name is trimmed; a blank name, a line break or another control character, and `/` or `\` (kept for folders inside folders later) are refused, and so is `Other sheets`, the table of contents' heading for the sheets after the pages. A name that differs from a folder's only in letter case is that folder (`power` joins `Power`, `æbler` joins `Æbler`). A page joining a folder that has pages moves directly after the folder's last page, and a page leaving a folder from its middle moves after the folder's pages, so a folder's pages stay together; the numbers stay in their places, as with the app's Page up / Page down. The folder the page is in already changes nothing (the command says so). The cover page is refused, and so is a move that would pass over the cover page and give it another number |
| `page folder-rename <FROM> <TO>` | Rename a folder on every page in it. A name another folder already has (letter case aside) merges the two: the pages go after that folder's pages and the command prints `merged into folder <name>`. A merge that would move a page past the cover page is refused |
| `page edit <ID>` | Change the `--number` and `--title`. A number another page has is refused |
| `page copy <ID>` | Copy a page, as the app's Duplicate page does: the copy's devices get the next free tags like theirs (with their description, part and other data) and its wire numbers are cleared. `--id` (the first free `p0001`, ... if left out), `--number` (one more than the largest plain number), `--title` (the title and ` (copy)`). Prints the new page's id |
| `page renumber` | Number the pages again in their order: `--prefix` (such as `=A1/`), then `--start` (1), `--start` + `--step` (1), ... `--from <ID>` starts at that page, and the pages before it keep their numbers. New numbers that would change the page order or repeat a kept number are refused. Prints how many pages changed |
| `page size <ID> <SIZE>` | Change the sheet size. What is drawn stays where it is |
| `page overview <ID>` | Mark it as an overview (line diagram); `--off` makes it a normal page |
| `page report <ID> <REPORT>` | Make it a report page: the PDF prints that report (`parts`, `terminals`, ... as `pdf --report` names them) in the page's place among the pages, and not again after them. A page with symbols or wires, and the cover page, are refused; `--off` makes it a normal page. `page list` marks it `report <name>` |
| `page graphic <ID>` | Mark it as a graphic page (drawings only; symbols and wires are refused on it). A page that has symbols or wires is refused; `--off` makes it a normal page |
| `page cover <ID>` | Make it the cover page (any other page loses the mark); `--off` takes the mark off |
| `page fields <ID> [key=value]...` | List the page's title-block fields, or set the page's own values |
| `page remove <ID>` | Delete the page and everything drawn on it |

A size is `A4`, `A3`, `A2`, `A1` or `A0`, landscape unless followed by `-portrait`
(`A4-portrait`), or `WIDTHxHEIGHT` in millimetres (`500x700`). Pages are kept sorted by number.

```sh
wiringcraft-cli page add p2 --number 2 --title "Control"
wiringcraft-cli page add p3 --number 3 --title "Spare" --size 500x700
wiringcraft-cli page edit 3 --number 2.1
wiringcraft-cli page list
```

```
p0001      1      Cover (0 symbols, 0 wires), cover
p2         2      Control (0 symbols, 0 wires)
p3         2.1    Spare (0 symbols, 0 wires)
```

Folders group pages in the app's Pages panel and in the PDF's table of contents:

```sh
wiringcraft-cli page folder p2 Controls
wiringcraft-cli page list
```

```
p0001      1      Cover (0 symbols, 0 wires), cover
p2         2      Control (0 symbols, 0 wires), folder Controls
p3         2.1    Spare (0 symbols, 0 wires)
```

`page fields` sets the title-block fields it lists (`revision`, `date`, `drawn_by`,
`checked_by`). A page's own value wins over the project's on that page; `key=` clears it, so the
project's value shows again.

```sh
wiringcraft-cli page fields p2 revision=B drawn_by=JS
wiringcraft-cli page fields p2 revision=
```

## place

```sh
wiringcraft-cli place p2 wc.button.no --at 50,40 --tag -S1
wiringcraft-cli place p2 wc.coil --at 50,80 --tag -K1
wiringcraft-cli place p2 wc.contact.no --at 90,40 --tag -K1 --rotate 90 --mirror
```

Places a library symbol (by its id, as `lib search` lists it) with its origin at `--at` and
prints its item id (`s1`, `s2`, ...). `--tag` takes a tag that starts with `-`. `--rotate` is
0, 90, 180 or 270; `--mirror` flips it left to right before turning it. Symbols that share a
tag are one device (here the coil and the contact of `-K1`).

## box

```sh
wiringcraft-cli box p2 --at 150,40 --size 40,30 --tag -A1 \
  --pin L:left:10 --pin N:left:20 --pin OUT:right:15
```

Draws a black box for a device without a symbol: a rectangle with its top-left corner at
`--at`, `--size` wide and high, and prints its item id. Each `--pin name:side:offset` puts a
connection point on the `left`, `right`, `top` or `bottom` edge, `offset` mm from that edge's
left or top end. Wires attach to the points like symbol pins. The box is stored as a symbol of
the project (`box.<page>.<id>`), so it has a device tag and part like any symbol.

## box-edit

```sh
wiringcraft-cli box-edit p2 s4 --size 50,30
wiringcraft-cli box-edit p2 s4 --rename L=L1
wiringcraft-cli box-edit p2 s4 --pin L1:left:10 --pin PE:bottom:25
wiringcraft-cli box-edit p2 s4 --clear-pins
```

Changes a box drawn with `box`, named by page id and item id. Sizes, sides and offsets are in
the box's own frame, and its own top-left corner stays put.

- `--size w,h` alone keeps the points, pulled onto the edges of the new size.
- `--pin` replaces every point: a point not named again is taken off, and a wire on it keeps a
  free end where it was (a warning says so).
- `--rename OLD=NEW` renames a point and its wires follow. For a name with `=` in it, use
  `--rename-pair OLD NEW`.
- `--clear-pins` takes every point off.

Every box placing the same symbol changes.

## wire

```sh
wiringcraft-cli wire p2 s1:14 s2:A1 --potential 24V
wiringcraft-cli wire p2 50,20 s1:13 --potential 24V --section "0.75 mm²" --colour BU
wiringcraft-cli wire p2 s2:A2 90,100 --via 50,100
wiringcraft-cli wire p2 s3:14 120,40 --potential 24V
```

Draws a wire and prints its id (`w1`, ...). Each end is `item:pin` (a symbol's or a box's
point) or a point `x,y` on the page. `--via x,y` adds a bend point; repeat it for more. The
wire's data: `--number`, `--potential`, `--section` (with its unit), `--colour`, `--type`
(e.g. `H07V-K`), `--from-end` and `--to-end` (the end treatment at each end, e.g.
`"ferrule 1.5 mm² 8 mm"`), and `--cable` with `--core` when the wire is a core of a cable.

## wire-set

```sh
wiringcraft-cli wire-set p2 w1 w4 --section "1.5 mm²" --colour BU
wiringcraft-cli wire-set p2 w2 --to-end "ring lug M5" --number ""
wiringcraft-cli wire-set p2 w5 w6 --cable -W1 --core BN
```

Changes wires drawn before, by their ids on one page: the same options as `wire` for the
wire's data. Options left out are kept, and an empty value clears one: `--number ""` takes the
number off, `--cable ""` takes the wires out of their cable. `--core` alone renames the core in
each wire's own cable (a wire in no cable is an error then). An id that is not on the page is an
error and nothing changes. Prints `changed N of M wire(s)`.

## delete

```sh
wiringcraft-cli delete p2 s3 w2
```

```
s3
w2
w4
```

Deletes symbols and wires by id and prints each deleted id. Wires that end on a pin of a
deleted symbol go too (here `w4`, which ended on `s3`). The device keeps its data. An id that
is not on the page is an error, and then nothing is deleted.

## number-wires

```sh
wiringcraft-cli number-wires
wiringcraft-cli number-wires --rule sequential --overwrite
```

```
numbered 2 connection(s); 2 wire(s) changed
```

Numbers the wires of the whole project. Every wire of one connection gets the same number.
`--rule` is one of:

- `page-column` (default): the page and column where the connection starts, `2.3`; more
  connections starting in the same column get `2.3.2`, `2.3.3`.
- `sequential`: 1, 2, 3 in drawing order.
- `potential`: the potential's name (`24V`), else sequential. A connection with no potential, or
  with a name another connection already has, gets the next free sequential number.

A connection that already has a number keeps it unless `--overwrite` is given. Wires that touch
no pin, and the wires of overview pages, are left alone. `report wires` lists the result.

## find

```sh
wiringcraft-cli find 24v
wiringcraft-cli find -K1 --replace -K2
```

```
2	Potential	24V
2	Device tag	-K1
replaced 1 value(s)
```

Finds text in free texts, device tags, wire numbers, potentials and device descriptions on
every page and prints one hit per line: page number, kind, value (tab-separated). Case does not
matter unless `--match-case`. A query or replacement that starts with `-` is taken as text.
`--replace` replaces the text in every hit; replacing a device tag renames the device
everywhere. With `--replace`, a hit the replace does not change gets a fourth field with the
reason (`not changed: another tag` for `-K15` found for `-K1`, `not changed: already so`), and
the status line counts them: `replaced 1 value(s); left alone: 1 hit(s) another tag`. A plain
`find` always prints three fields. Status lines (`replaced ...`, `nothing found`) go to stderr, so stdout holds only
hits. Finding nothing is not an error.
