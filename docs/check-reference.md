# Project check findings

Every finding the project check can report, with what causes it and how to fix it. The same
check runs in three places:

- `wiringcraft-cli check` prints errors and warnings, and notes too with `--all`. Each line is the
  severity, the page number when the finding is on a page, and the message. It exits with an
  error when it finds an error, so it can guard a commit or a CI job. `wiringcraft-cli check --help`
  lists every check it runs.
- **Check** (Ctrl+E) in the app lists every finding, notes included. Click a finding that is
  on a page to go to it.
- **Check while drawing** in the app runs the check again shortly after each edit, rings the
  items with errors and warnings on the canvas and counts them in the status bar. Notes are
  not marked.

Severities:

- **error**: the drawing or its reports cannot be trusted until it is fixed.
- **warning**: probably a mistake.
- **note**: worth knowing, often fine.

Findings come sorted: errors first, then by page, then by message. In the messages below,
`<tag>` is a device tag such as `-K1`, `<item>` a placed symbol's id on its page (such as
`s3`), and other `<...>` parts are filled in from the project.

Overview pages (line diagrams, `page add --overview`) show devices and connections again on
purpose, so their symbols and wires do not count for "drawn twice", contact counts, wire
numbers, cable cores or the check rules.

## Drawing

| Severity | Message | Cause | Fix |
|---|---|---|---|
| error | `symbol <symbol> is missing from the project's library copy` | A placed symbol's library id has no copy in the project. | Run `wiringcraft-cli lib lock` to vendor it, add the library source that has it, or replace the symbol. |
| error | `wire ends on <item>:<pin>, which does not exist` | A wire end names a pin the symbol does not have, or a symbol that is not on the page. | Reconnect the wire end to a real pin, or delete the wire. |
| error | `<tag> is drawn <n> times (page <list>)` (or `pages <list>`) | One tag is on two coils (main symbols), or on two copies of the same standalone symbol or terminal. Reported once per copy. Contacts may repeat, and a standalone symbol without connection points (an outline or a black box with no points) is a picture of its device, not a use of it, so it never counts. | Give one copy another tag, or delete the extra copy. |
| warning | `<tag> draws <drawn> contacts, its parts have <has> (<over> too many)` | The contacts drawn for a device are more than its main part and accessories list. Only checked when a part lists its contacts. | Remove the extra contacts, or add an auxiliary contact block as an accessory. |
| warning | `contact <tag> has no coil` | A contact (auxiliary symbol) has a tag that no main symbol carries. | Draw the coil with that tag, or fix the contact's tag. |
| warning | `interruption point <tag> has no partner` | Only one interruption point carries this tag on schematic pages. A copy on an overview page does not count as a partner for one on a schematic page; when such copies exist the message ends with `on a schematic page, only on overview page <n>` (or `overview pages <n>, <m>` when there are several). | Place the partner interruption point with the same tag, or delete this one. |
| warning | `interruption point has no tag, so it joins nothing` | An interruption point without a tag. | Give it the tag of the point it continues to. |
| note | `<tag>: pin <pins> not connected` | No wire reaches these pins. A symbol without a tag is named by its symbol name. | Wire the pins if they should be used; often fine (spare contacts, unused motor pins). |
| warning | `wire <number> ends in the air at <x>, <y>` (no number when the wire has none) | A free wire end that touches no other wire and carries no potential name. | Connect the end to a pin or another wire, or give the wire a potential. |
| warning | `wire <number> starts and ends on <tag>:<pin>` | Both ends of a wire are on the same pin. It connects nothing but shows in the wire list and hides the open-pin note. When several wires on the page share the id, ` (wire <k> of <n> with id <id> on this page)` is added. | Delete the wire, or move one end. |

## Connections, wire numbers and cables

| Severity | Message | Cause | Fix |
|---|---|---|---|
| error | `potentials <A> and <B> are connected to each other` | One connected net carries two potential names (for example L1 and L2): a short. | Find the wire that joins them and delete or reconnect it, or correct a potential name. |
| warning | `one connection has wire numbers <list>` | Wires of one connection carry different numbers. Wire numbering never does this; typed or imported numbers can. Named on the connection's first wire. | Give every wire of the connection the same number, or run `wiringcraft-cli number-wires`. |
| warning | `wire number <number> is on <n> connections` | One wire number is used on wires of separate connections. Named on the second connection, as the first may be the right one. | Renumber one of them by hand. Plain `wiringcraft-cli number-wires` keeps numbers already set, so it leaves this as it is; `wiringcraft-cli number-wires --overwrite` fixes it but renumbers every connection. |
| warning | `cable core <cable>:<core> is on <n> connections` | Wires on separate connections name the same core of one cable. A core is one conductor. | Give the wires different cores, or fix the connection. |
| warning | `cable core <cable>:<core> is not a core of its cable type (cores <list>)` | The cable's part is a cable type (`Kind = Cable`, see [cables.md](cables.md)) and a wire names a core it does not have. Letter case does not count. Named once per core, on its first wire. | Pick one of the listed cores for the wire, or give the cable another part or the part its cores in the Library manager's Cable types tab. |
| warning | `cable <cable> has <n> cores named on its wires, its cable type has <m>` | The cable's wires name more different cores than its cable type has. Named once, on the first wire past the type's count. | Use a cable type with more cores, or move some wires to another cable. |
| warning | `jumper of <strip>: terminal <t> is drawn nowhere` | A jumper names a terminal number that is not drawn, not a spare terminal of the strip and not on an overview page. | Draw the terminal, mark it as a spare in the terminal strip editor, or take it out of the jumper (`wiringcraft-cli jumper remove`). |

## Revisions

| Severity | Message | Cause | Fix |
|---|---|---|---|
| warning | `a cloud carries revision <rev>, which the project does not list` | A revision cloud names a revision that is not in the project's revisions. | Add the revision (`wiringcraft-cli revision add`), or remove the cloud (`wiringcraft-cli revision uncloud`). |
| warning | `revision <letter> has characters the PDF cannot print apart from others; give it plain Latin-1 letters` | A revision letter uses characters outside Latin-1. They print as `?` in the PDF, or as Cyrillic or Greek letters that read like Latin ones. | Rename the revision with plain letters or digits. |

## Panel layouts

All start with `panel <name>: `.

| Severity | Message | Cause | Fix |
|---|---|---|---|
| warning | `panel <name>: rail at <x>,<y> sticks out of the plate` | A DIN rail is partly outside the mounting plate. | Move or remove the rail, or make the plate larger. |
| warning | `panel <name>: duct <x1>,<y1> to <x2>,<y2> sticks out of the plate` | A wire duct is partly outside the plate. | Move or remove the duct, or make the plate larger. |
| warning | `panel <name>: <tag> sticks out of the plate` | A device footprint is partly outside the plate. | Move the device onto the plate (`wiringcraft-cli panel device`). |
| warning | `panel <name>: <tag> and <other> overlap` | Two device footprints cover each other. Outlines that only touch do not overlap. | Move one of them. |
| warning | `panel <name>: <tag> covers duct <n>; move it off the duct, whose cover must come off to wire it` | A device footprint lies over a wire duct (numbered as `panel show` lists ducts). Outlines that only touch do not count. | Move the device off the duct (`wiringcraft-cli panel device <panel> <tag> --at x,y`, or drag it in the panel view), or move the duct. |
| warning | `panel <name>: rail <a> and rail <b> lie over each other; move or remove one of them` (or `duct <a> and duct <b>`) | Two DIN rails, or two wire ducts, cover each other on the plate: one is drawn twice or misplaced. Ducts that only meet at a joint touch and do not count. Numbered as `panel show` lists them. | Move or remove one of them (`wiringcraft-cli panel rail/duct <panel> --remove N`, or in the panel view). |
| warning | `panel <name>: rail <r> runs under duct <d>; move the rail or the duct so that they do not cover each other` | A DIN rail (35 mm tall about its centre line) and a wire duct cover each other, so devices clipped there would sit in the duct. Rails and ducts are numbered as `panel show` lists them. | Move or shorten the rail (`wiringcraft-cli panel rail`, or drag it in the panel view), or move the duct. |
| warning | `panel <name>: <tag> hangs over the end of rail <r>; move it onto the rail or make the rail longer` | A device clipped onto a DIN rail (the rail's centre line runs through it) reaches past the rail's end, so part of it has nothing to hold on to. Rails are numbered as `panel show` lists them. | Move the device along onto the rail, or lengthen the rail (`wiringcraft-cli panel rail`, or drag its end in the panel view). |
| warning | `panel <name>: duct <n> is <p>% full with <k> wire(s), more than 70% (<w> x <d> mm; see panel fill)` | The wires routed along a duct (as `panel lengths` routes them) take more than 70 % of its cross-section, ducts as deep as `panel depth` says, else 60 mm. See [Duct fill](panel-layouts.md#duct-fill). | Use a wider duct, or another way for some of the wires. |
| warning | `panel <name>: its <w> x <h> x <d> mm enclosure gets <r> K warmer inside from <p> W power loss, more than 20 K; use a larger enclosure or a fan of at least <v> m³/h (see panel heat)` | The plate's devices give off so much power (their parts' power loss, as `panel heat` adds it up) that its enclosure, set with `panel enclosure`, gets more than 20 K warmer inside than outside without fans: 55 °C inside a 35 °C room, what most devices are rated for. The fan is the airflow that keeps it at 20 K. See [Power loss](panel-layouts.md#power-loss). | Use a larger enclosure, a filter fan blowing at least that much or a cooling unit, or move devices to another enclosure. |
| warning | `panel <name>: <tag> is <d> mm deep, deeper than its <w> x <h> x <e> mm enclosure; use a deeper enclosure or a flatter part` | A device on the plate has a part deeper (its `Depth` property, else its 3D model) than the enclosure set with `panel enclosure`, so it cannot fit inside. Parts mounted on the door (`Mounting` = `door`) are left out. | Use a deeper enclosure, or a flatter part for the device. |
| note | `panel <name>: rail <n> is <p>% full, <f> mm free, more than 90%; leave room on it for later changes (see panel rails)` | The devices on a DIN rail take more than 90 % of its length, as `panel rails` counts them, so there is little room on it for a device added later. See [Rail fill](panel-layouts.md#rail-fill). | Lengthen the rail, move devices to another rail, or leave it when the cabinet will not change. |
| warning | `panel <name>: <tag> is in +<loc>, not in the plate's location +<plate loc>; move it to that location's plate or change its location` (or `<tag> has no location, ...`) | The layout has a location (`panel edit <layout> --location`, the Location field in the app) and the device on it is of another location, or of none. | Take it off this plate and put it on its own location's plate, or change the device's location, or the layout's. |
| warning | `panel <name> (<id>): <tag> is on panel <other name> (<other id>) too; a device is mounted once, so take it off one of them` | The same device is on two panel layouts (put there by hand, or arranged by an earlier version). It is named on the later layout. | Take it off one of the plates (`wiringcraft-cli panel device <layout> <tag> --remove`). |
| warning | `panel <name>: <tag> is on the plate but no longer in the project` | The tag is neither drawn on a page nor listed in the devices file. | Take it off the plate (`wiringcraft-cli panel device <layout> <tag> --remove`), or fix its tag. |

## Parts

| Severity | Message | Cause | Fix |
|---|---|---|---|
| warning | `<tag>: part <part> is missing from the project's library copy` | A device's main part or accessory has no copy in the project. | Run `wiringcraft-cli lib lock`, or set another part with `wiringcraft-cli device <tag> --part <id>`. |
| warning | `<tag>: part <part> in the project's library copy cannot be read: <why>` | The part's copy in the project is there but broken. | Fix or delete the file and run `wiringcraft-cli lib lock` to write it again. |
| warning | `jumper of <strip>: part <part> is missing from the project's library copy` (or `... cannot be read: <why>`) | The same for a jumper's part. | Run `wiringcraft-cli lib lock`, or set another part with `wiringcraft-cli jumper part`. |
| note | `<tag> has no part` | A device (cables included) has no main part, so the parts list shows it without a maker and its contacts cannot be checked. | Set a part with `wiringcraft-cli device <tag> --part <id>`; fine while the design is early. |

## Check rules

House rules come from a `rules.toml` in a library source's folder and run before the
project's own `[[rule]]` tables in `project.toml`. A rule is named by its number from 1:
`check rule <n>` for a project rule, `check rule <n> of library <source>` for a house rule,
with `"<name>"` after the number when the rule has a name. Below, `<label>` stands for that.
Manage the rules with `wiringcraft-cli rules` or the Rules dialog in the app.

### Findings of rules that run

The severity is the rule's `severity` (`error`, `warning` or `note`, warning when left out).
A rule with a `message` shows that text instead, with `{tag}` replaced by the device's tag;
for a house rule ` (<label>)` is still added.

| Kind | Message | Cause | Fix |
|---|---|---|---|
| `cable` | `<tag> has no cable (<label>)` | No wire with a cable ends on any of the device's symbols that the rule picks. With `role` set, only symbols of that role count: a cable on another symbol of the same tag does not. | Set a cable on a wire of a picked symbol (`wiringcraft-cli wire ... --cable`), or narrow the rule's `devices` or `role`. |
| `tag` | `<tag> does not match <pattern> (<label>)` | A picked device's tag does not match the rule's pattern (`*` any run, `?` one character, `#` a number). | Rename the device, or change the pattern. |
| `max-wires` | `<tag>:<pin> has <n> wires, at most <max> allowed (<label>)` | More wire ends on one pin than the rule allows. Without `role` or `devices` the rule looks at terminals. | Spread the wires over more terminals, or raise `max`. |

### Rules that cannot run

These are errors, so a broken rule is never skipped quietly.

| Severity | Message | Cause | Fix |
|---|---|---|---|
| error | `<label> cannot run: it has a key "<key>" it does not know (name, kind, devices, role, pattern, max, severity and message are known)` | A misspelt or unknown key, such as `severty`. | Fix the key's spelling. |
| error | `<label> cannot run: it has no kind (cable, tag, max-wires)` | The rule has no `kind`. | Add `kind`. |
| error | `<label> cannot run: kind "<kind>" is not one of cable, tag, max-wires` | Unknown kind. | Use one of the three kinds. |
| error | `<label> cannot run: role "<role>" is not one of main, auxiliary, standalone, terminal, interruption` | Unknown role. | Use one of the listed roles, or leave `role` out. |
| error | `<label> cannot run: severity "<severity>" is not error, warning or note` | Unknown severity. | Use error, warning or note, or leave it out. |
| error | `<label> cannot run: a tag rule needs a pattern` | A `tag` rule without `pattern`. | Add `pattern`. |
| error | `<label> cannot run: a max-wires rule needs max` | A `max-wires` rule without `max`. | Add `max`. |
| error | `the check rules of library <source> cannot be read: <error>` | The source's `rules.toml` is not valid TOML or has the wrong shape. None of its rules run. | Fix the file. |
| warning | `rules_off names "<entry>", which is no library check rule here (write source:number or source:name)` | An entry in the project's `rules_off` turns off no house rule. | Fix the entry (`house:2` or `house:motor-cable`), or remove it with `wiringcraft-cli rules on`. |
