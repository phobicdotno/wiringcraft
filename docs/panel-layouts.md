# Panel layouts

A panel layout is a drawing of a cabinet's mounting plate: the plate itself, the DIN rails and
wire ducts on it, and the devices from the schematic placed on the rails. It is drawn to scale
in millimetres, so it shows whether everything fits before the cabinet is built.

This page explains how layouts work. For every command and option, see the command reference
in [docs/cli/panel-layouts.md](cli/panel-layouts.md).

## What a layout holds

A project can have any number of layouts. Each one is a file `panels/<id>.panel.json` in the
project folder, with:

- an id (the file name) and a name, shown on its page;
- the plate size, width and height in mm;
- a list of items: rails, ducts and devices.

Positions are in millimetres from the plate's top-left corner, with y counting down.

In the app, "Panel layout" adds a layout and "Arrange devices" fills it. On the plate you drag
devices, rails and ducts to move them, drag a rail's right end or a duct's bottom-right corner
to change its size, and press Delete to take an item off.

## Rails and ducts

A rail is a 35 mm DIN rail. It is stored by its left end on its centre line and its length to
the right. A duct is a rectangle, 40 mm wide unless you give another width, running across the
plate or down it.

A new layout (`panel new`, or "Panel layout" in the app, 600 x 800 mm by default) starts with
the usual arrangement: ducts around the edge, and the height split into rows of at least
125 mm with a duct between rows and a rail in the middle of each row. A plate lower than
205 mm (two ducts and one row) or narrower than 120 mm starts empty, so add its rails and
ducts yourself before arranging. You can add and remove
rails and ducts afterwards, and change the plate size. A new size that would leave a rail, duct
or device sticking out of the plate is refused.

## Wire lengths

`panel lengths` estimates how long each wire is from where its two devices sit on a plate. The
wire leaves the first device's middle into the duct nearest it, runs along the ducts the
shortest way to the duct nearest the second device, and comes out to that device's middle, all
in right angles. Two ducts are joined where their rectangles overlap or touch (within 1 mm): at the crossing of their centre lines, or for ducts side by side at each end. Without ducts,
or when the two ducts are not joined, the wire runs straight across in right angles.
`--reserve` adds a length to every wire for the loops at its ends. Left out, the project's
reserve is added: `wiringcraft-cli panel reserve 150` keeps 150 mm in `project.toml`
(`wire_reserve`, also Project properties → Cut list reserve per wire in the app), `panel
reserve` prints it and `panel reserve --clear` removes it (0 mm). The
cut list, its report and the app's File → Export → Cut list add the same reserve. The wire list
(`--report wires`) shows the same length, without a reserve, in its `Length` column, and the
app shows it as the wire's Length in Properties. `export cut-list` (File → Export → Cut list in the app) writes the measured
wires as a cut list for wire processing, grouped by cross-section, colour and type.

In the app's panel view, picking a device draws the way each of its measured wires runs: into the
duct, along the ducts and out to the other device.

Only wires whose two ends are on pins of tagged symbols, with both devices placed on one plate,
are measured; a wire with a junction end, or with a device on no plate, is counted as not
measured. Overview pages are left out, as in the wire list. This is an estimate on the plate in
2D: wires up and down to the duct over a device's depth, and routing in the 3D cabinet, belong
to the SolidCraft export.

## Duct fill

`panel fill` says how full each wire duct is, from the same routes `panel lengths` takes. Each
measured wire runs along the ducts on its way from one device to the other, and takes a square of
its outer diameter in each of them: the diameter of a single-core PVC wire (H05V-K, H07V-K) of its
cross-section, 2.9 mm for 1.5 mm², 3.5 mm for 2.5 mm². A wire without a cross-section, or with
one that cannot be read as mm² or AWG, is taken as 1.5 mm², and the line says how many were. The
duct's room is its width (the shorter side on the plate) times its depth: `--depth`, else the
project's depth (`wiringcraft-cli panel depth 80` keeps 80 mm in `project.toml` as `duct_depth`,
`panel depth` prints it and `panel depth --clear` removes it; in the app, Project properties →
Wire duct depth), else 60 mm.

```console
$ wiringcraft-cli panel fill main
main	duct 1	40 x 60 mm	2 wire(s) (1 without a cross-section, 1.5 mm² taken)	1% full
main	duct 2	40 x 60 mm	0 wire(s)	0% full
```

The same table is the `duct-fill` report (`wiringcraft-cli report duct-fill`, the Reports window, or
a PDF report page). Cable cores count as wires of their own, unless the cable has an outer
diameter: then the cable takes a square of that diameter once in each duct a core of it runs
along, and its cores take no room of their own (they still count among the wires). The diameter
is the cable device's `Outer diameter` property, else its part's (also read as `Outside
diameter`, `Cable diameter`, `Diameter`, `Außendurchmesser` or `Ytre diameter`, with or without
` mm`; a number above 0 and up to 200). The line then says how many cables were taken by it,
and the report has a `Cables` column:

```console
$ wiringcraft-cli panel fill main
main	duct 1	40 x 60 mm	2 wire(s) (1 cable(s) by outer diameter)	4% full
```

Ducts are usually filled to about 60 to 70 %, so a duct
above that is worth a wider one: `wiringcraft-cli check` warns about a duct more than 70 % full (as deep
as the project's depth, else 60 mm). In the app, each duct with wires along it shows how full it is (red, and tinted, beyond
70 %), and a picked duct shows its wires and how full it is in the line at the bottom of the
panel view. The panel layout pages in the PDF (and their SVG and DXF drawings) mark each duct
the same way, in red beyond 70 %.

## Rail fill

`panel rails` says how much of each DIN rail its devices take and how much room is left on it
for more, one tab-separated line per rail (numbered as `panel show` lists them):

```text
$ wiringcraft-cli panel rails main
main	rail 1	510 mm	90 mm used	420 mm free	18% full	-K1 -K2
main	rail 2	510 mm	45 mm used	465 mm free	9% full	-K3
```

A device is on a rail when its middle is within 20 mm of the rail's centre line and its outline
is over the rail's length, as when a rail is shortened. Only the part of a device over the rail
counts, and devices overlapping each other count once where they overlap. Cabinets are usually
planned with 20 to 30 % of each rail left free for later changes. The project check notes a rail more than 90 % full. The layout's PDF sheet (and its SVG and DXF drawing) marks how full each rail with
devices is at its right end, where no device covers it, in red beyond 90 %. The same list is the `rail-fill` report
(`wiringcraft-cli report rail-fill`, the Reports window, or a PDF report page when named).

In the app, a picked rail says the same in the line at the bottom of the panel view: `2 device(s),
90 mm used, 420 mm free (18% full)`.

## Mounting material

The `mounting` report (`wiringcraft-cli report mounting`, the Reports window, or a PDF report page
when named) lists each DIN rail and wire duct on the panel layouts with its length and width, then
the total length of DIN rail and of duct per width, so the rails and ducts can be ordered and cut.
See [Mounting material](reports.md#mounting-mounting-material).

## Power loss

`panel heat` adds up the heat the devices on each plate give off, for sizing the cabinet's fan or
cooling unit. A part says its power loss in its `Power loss` property, in W (also read as `Power
dissipation`, `Heat dissipation`, `Verlustleistung`, `Effekttap`, `Varmetap` or `Pv`, each with
or without ` W` after it; a number from 0 up to 100 kW, in W unless it says `kW` or `mW`; a value
in another unit is not read). A device gives off its main part's power loss plus its accessories',
each as many times as the device needs it. A terminal strip whose terminals are drawn with only
the strip's tag (`-X2`) has its part once per terminal, as the parts list counts it. A device whose parts say nothing is
listed as `no power loss`, and the total says how many there were, since it is too low by their
share.

```console
$ wiringcraft-cli panel heat main
main	-T1	18.5 W
main	-K1	no power loss
main	total	18.5 W (1 device(s) without a power loss)
```

With `--enclosure WIDTHxHEIGHTxDEPTH` (outside sizes in mm) it also says how much warmer than
the room the closed enclosure gets from that total, without a fan: the power loss over the
enclosure's effective cooling surface times its walls' heat transfer coefficient (`--k`, 5.5
W/(m²·K) for painted sheet steel by default). The surface is `1.8·H·(W + D) + 1.4·W·D` with the
sizes in m (the formula IEC TR 60890 gives for an enclosure standing free with every side open to
the air). An enclosure against a wall or in a row cools less, so the figure
is a lower bound there.

When it gets more than 20 K warmer (55 °C inside a 35 °C room, what most devices are rated for),
the line goes on with the filter fan that keeps it at 20 K: `, more than 20 K: a fan of 39 m³/h
keeps it at 20 K`. The fan carries off what the walls do not give off at 20 K: `3.1 · (P − k · A ·
20) / 20` m³/h, 3.1 being what air carries off at sea level, rounded up to 0.1 so a fan that is needed never shows as 0. Take a fan rated above that, as its
filter and the air in front of it slow it down.

`wiringcraft-cli panel enclosure main 600x800x250` keeps the enclosure with the layout (in its
file as `"enclosure": {"width": 600.0, "height": 800.0, "depth": 250.0}`), so `panel heat` gives
the rise without `--enclosure`; `panel enclosure main` prints it and `--clear` removes it.
`--enclosure` still wins, for trying another size. In the app, the panel layout's properties have
an Enclosure field next to the plate size: type `600x800x250`, or empty it to take the enclosure
away (one undo step). The project check warns about a device on the plate whose part is deeper than the
enclosure (its `Depth` property, else its 3D model; door parts left out).

```console
$ wiringcraft-cli panel heat main --enclosure 600x800x250
main	-T1	18.5 W
main	-K1	no power loss
main	total	18.5 W (1 device(s) without a power loss)
main	enclosure	600 x 800 x 250 mm, 1.43 m², 2.3 K warmer inside
```

In the app, a line at the bottom of the panel view says the plate's power loss when nothing is
picked (and how many devices have none), and how many kelvin warmer its enclosure gets when the
layout has one (painted steel, 5.5 W/(m²·K)). The layout's PDF sheet and its SVG and DXF drawing
print the same line above the caption.

The project check warns about a layout whose enclosure gets more than 20 K warmer inside, with
the fan it needs, and the panel view's line adds `over 20 K: fan 39 m³/h` then.

The same list is the `power-loss` report (`wiringcraft-cli report power-loss`, the Reports window,
or a PDF report page when named), with a `Total` row per panel.

## Devices come from the schematic

Devices on a plate are named by their device tag, the same tag the schematic and the device
list use (`+CAB1-K1`). A layout does not copy the device: it only says where that tag sits on
the plate, its size and its turn (0, 90, 180 or 270 degrees clockwise).

Arranging (`panel arrange`, or "Arrange devices") goes through the project's devices in tag
order and puts each one on the rails, left to right and then rail by rail, centred on its rail
with 1 mm between neighbours. It takes a device when:

- it is drawn on a page or listed in the devices file;
- it has a part (set with `wiringcraft-cli device <tag> --part <id>`, or in the app);
- its part is not door-mounted (a `Mounting` property of `door` or `front`, as for push buttons
  and pilot lights);
- it is not on this plate yet, nor on another of the project's layouts (a device is mounted
  once: those are named as left off, and the app's "Not on the plate yet" list leaves them out).

`--reserve 20` keeps the last 20 % of each rail's length free for later changes: a device that
would reach into it goes on the next rail, as when a rail is full (see [Rail fill](#rail-fill)).
To keep the same share free every time, set it for the project: `wiringcraft-cli panel
rail-reserve 20` keeps it in `project.toml` as `rail_reserve`, `panel rail-reserve` prints it and
`panel rail-reserve --clear` removes it. `panel arrange` without `--reserve`, and the app's Page
menu → Arrange devices, then keep that share free; in the app it is set in Project properties →
Rail reserve (%).

`--location +CAB1` keeps only the devices of one location, so each cabinet can have its own
layout. To keep that for good, give the layout the location it is mounted in: `panel new plate1
--location +CAB1` or `panel edit plate1 --location +CAB1` (`--location ""` takes every location
again), or the Location field in the app's panel layout properties. `panel arrange` without
`--location`, the app's Arrange devices and its "Not on the plate yet" list then take only that
location's devices, `panel show`, `panel list` and the layout's PDF sheet caption (after its name) name the location, and the project check warns about a
device of another location (or of none) on the plate. Devices already on the plate stay where they are, so you can arrange again after
adding devices to the schematic. A device that fits on no rail is listed as not fitting.

To start another cabinet built like one you have, copy its layout: `panel copy plate1 plate2
--location +CAB2`, or Page menu → Copy panel layout in the app (also in the layout's right-click
menu in the navigator). The copy has the same plate, rails, ducts, enclosure and location (the
CLI's `--location` sets another), but none of the devices, since a device is mounted on one
layout only; arrange the other cabinet's devices onto it.

You can also put one device on the plate yourself, move it or turn it (`panel device`). That
works for a device without a part too.

## Door layouts

Push buttons, pilot lights and other door-mounted parts (a `Mounting` property of `door` or
`front`) go on the cabinet door, not on the mounting plate. A door layout holds them:
`wiringcraft-cli panel new door1 --door --width 600 --height 800`, Page menu → Door layout in the
app, or `door` true for the assistant's `panels new`. It has no rails or ducts. Arranging a
door (`panel arrange door1`, Arrange devices in the app) puts the door-mounted devices on it in
rows, left to right and top to bottom, 50 mm from the door's edges and 20 mm from each other
and from the devices already on it, each in the highest, then leftmost, spot with room; a device
too large for the door is listed as not fitting and the ones after it still get the room left. A
mounting plate leaves them off as before. A door-mounted part
without a `Width` and `Height` is drawn 30 x 30 mm, a 22 mm button with its collar. Location,
one-layout-per-device and the other rules above apply to doors as to plates, and the door's PDF
sheet says `door` where a plate's says `plate`.

## Sizes come from part data

A device's size on the plate comes from its part, in this order for each of width and height:

1. the part's `Width` and `Height` properties (a value like `18 mm` or `17,5`);
2. the part's footprint drawing, a maker's DXF outline added with `import footprint-dxf`;
3. the size of the part's 3D model, added with `import model-step`.

A part that does not give both a width and a height this way (for example one with only a
`Width` property) is drawn as one 18 mm DIN module, 90 mm high, with a warning; a
lone width or height is not used. When
the part has a footprint drawing, the layout draws the maker's outline instead of a plain box.

The size is stored in the layout when the device is placed. Placing the device again with
`panel device <id> <tag>` (no `--at`) keeps its place and takes the size its part has now.
When the part gives no width and height, the device keeps the size stored in the layout (the
18 x 90 mm default is only for a device that is not on the plate yet).

For example, with the starter library's example parts on a 400 x 500 mm plate:

```
$ wiringcraft-cli panel new plate1 --name "Main plate" --width 400 --height 500
panel plate1: 400 x 500 mm, 2 rail(s)
$ wiringcraft-cli panel arrange plate1
placed 2 device(s): +CAB1-K1, +CAB1-Q1
$ wiringcraft-cli panel show plate1
plate1 Main plate (400 x 500 mm)
duct 1       at 0,0  40 x 500 mm
duct 2       at 360,0  40 x 500 mm
duct 3       at 40,0  320 x 40 mm
rail 1       at 45,135  310 mm long
duct 4       at 40,230  320 x 40 mm
rail 2       at 45,365  310 mm long
duct 5       at 40,460  320 x 40 mm
+CAB1-K1     at 45,92.5  45 x 85 mm  turned 0
+CAB1-Q1     at 91,90  18 x 90 mm  turned 0
```

The project also had a push button `+CAB1-S2` (its part is door-mounted) and a lamp `+CAB1-P1`
(no part yet); arranging left both off the plate.

## How it ties to the device list and the checks

Because the plate names devices by tag, the device list (`report devices`), the parts list and
the layouts all describe the same devices. Renaming a device (for example with
`find --replace`) renames it on the plates too. Changing a device's part does not resize it on
a plate by itself; place it again as described above.

`wiringcraft-cli check` warns about layouts where:

- two devices overlap (outlines that only touch are fine);
- a device, rail or duct sticks out of the plate;
- a device on the plate is no longer in the project (drawn on no page and not in the devices
  file).

## P sheets in the PDF

`wiringcraft-cli pdf` prints every layout after the schematic pages, one sheet each, numbered
P1, P2 and so on in order of layout id. The contents report lists them by that number and the
layout's name. Each sheet has the frame and title block of the first schematic page and the
same paper size, with the plate drawn at a standard scale that fits (1:2, 1:2.5, 1:5, 1:10 and
so on). The plate's width is dimensioned over it and its height beside its right edge, in mm; the sheet keeps 8 mm above the plate and at its right for them, so a plate that only just fits a scale goes to the next one. The caption gives the name, plate size, scale and device count; the line above it says
the plate's power loss, and its enclosure's rise and fan when it has one, as the panel view's
line does ([Power loss](#power-loss); none when no device's part gives a power loss). Devices are labelled by
their product part (`-K1`), or by the full tag when two devices on the plate share it
(`+CAB1-K1` and `+CAB2-K1`). PLC card sheets, when printed, come after the P sheets.

A layout can also leave WiringCraft as a drawing or a model:

- `wiringcraft-cli drawing <folder>` writes one SVG or DXF file per page and one
  `panel-<name>` file per layout;
- `wiringcraft-cli panel step <id> <file>` writes a 3D STEP model, with device depths from the
  part's `Depth` property or its 3D model.
