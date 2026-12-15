# Go/No-Go

Unit tests for your 3D model: a SolidCraft plugin that keeps a design's **requirements inside the
design** and checks the design against them, using SolidCraft's own exact measurements. Changing one
part of a design can easily break another; a check shows which requirements no longer hold. Requirements are short lines of text
(`bbox 60 40 12`, `hole d=3 through`, `clearance Lid Box min=0.5`), easy for people and agents to write.

A check tells you, in seconds, whether the part still matches what was asked: sizes, holes,
threads, wall thickness, clearances between parts, joint travel, and whether a printed part will
print. It also flags problems nobody
wrote down, such as collisions, open bodies, failed features and non-standard threads.

![The Checks panel next to a motor bracket: 6 of 8 requirements passed, 2 failed](docs/cover.png)

Version 0.5.2. See [CHANGELOG.md](CHANGELOG.md).

## Install

Download `go-no-go.zip` from the
[latest release](https://github.com/Jule-Labs/go-no-go/releases/latest). Then in SolidCraft (0.52 or
later): **Preferences › Plugins › Install plugin…** and pick the zip.
Installing again over an older version is fine; no restart is needed.

## Use

**In the app.** Run **Inspect › Check**. The **Checks** panel docks on the right with a status
(Failed, Passed or Needs review), a short summary (requirements, problems, advisories, intended
fits, coverage) and one row per finding, worst first. The panel's **Check** button runs it again.
Widen the panel to read the Detail column.

**With an agent.** An agent connected to SolidCraft's MCP server sees six tools:

| Tool | Does |
|---|---|
| `go-no-go.set-requirements` | stores requirements for a body or the whole design (one undo step) |
| `go-no-go.set-intent` | stores how a body is made: process, material, print direction, nozzle |
| `go-no-go.check` | runs every check and returns the report as JSON |
| `go-no-go.requirements` | lists the stored requirements |
| `go-no-go.remove-requirements` | removes a body's requirements, or single lines |
| `go-no-go.spec` | looks up a metric thread: standard or not, stock or not, tap drill |

The usual flow: the agent writes the requirements and the intent before modelling (a requirement
may name a body that doesn't exist yet; it reads as *pending*), then runs `check` after each
modelling stage.

Requirements and intent are saved in the `.sc` file, so they travel with the design and undo with
it: a check gives the same answer for everyone who opens it.

## Intent: how a body is made

`set-intent` stores, per body:

| Field | Values | Used for |
|---|---|---|
| `process` | `printed`, `machined`, `purchased` | which checks apply: printed bodies get the print checks; machined bodies are for a machining check |
| `material` | `PLA`, `PETG`, `ASA`, `ABS`, `PA` (nylon), `PC`, `PP`, `TPU`, with `-CF`/`-GF` for fibre-filled grades; any text for other processes | warping, by material |
| `up` | `+Z` (as modelled), `-Z`, `+X`, `-X`, `+Y`, `-Y` | the side facing away from the bed when printed |
| `nozzle` | mm (0.4 when not stated) | the thinnest printable wall: two perimeters, at least 1 mm |

## The requirements language

One requirement per line (or separated with `;`). `#` starts a comment. A line `[Name]` switches
to another body, so one call can set several bodies. Body names with spaces go in double quotes.

**On a body**

| Requirement | Checks |
|---|---|
| `single_solid` | one closed solid |
| `bbox 60 40 12 [tol=0.5\|tol=3%]` | size; default tolerance max(0.5 mm, 5 %) per axis |
| `volume 12000 [tol=…]` | volume; default 10 % |
| `holes 4` | hole count (slots are not holes) |
| `hole d=3 [through\|blind] [axis=X\|Y\|Z\|(x,y,z)] [atol=5] [depth=8] [count=4] [at=(x,y)\|(x,y,z)] [tol=…]` | a hole of that size, type, direction and position |
| `thread M10[x1.5] [female\|male] [depth>=N] [count=N]` | a thread feature of that size |
| `slot w=6 l=26 [through\|blind] [axis=] [count=]` | obround slots (overall length) |
| `min_wall 1.2` | the thinnest wall, measured with rays (curved walls read up to 0.02 mm thin) |
| `runs axis=Z at=(x,y) from=z0 to=z1` | the body covers that straight line, e.g. a wire's cutting run |
| `printable [supports] [enclosed] [overhang=45] [max=25] [bed=(x,y,z)]` | it prints in its stated direction and material (see below) |

**On `design`**

| Requirement | Checks |
|---|---|
| `solids N`, `bbox …`, `volume …` | the whole design |
| `no_overlap A B` | A and B don't overlap |
| `contact A B [min_volume=1]` | A and B overlap |
| `seated A B [gap=0.05]` | A and B touch |
| `clearance A B min=5` | at least that gap between A and B |
| `fit A B [thread\|press\|any] [max=mm³] [reason=…]` | an intended overlap: reported as a fit, not a collision |
| `moves JOINT from=0 to=60` | the joint runs through that range without a collision |
| `room A B along=+X min=60` | A can move that far along the direction before touching B |

`min_section`, `assembles`/`engages`/`retained`, `dist`, swept `clearance … over` and pipe threads
are understood but report **unsupported**. A check that can't be run is never reported as passed.

When storing requirements, a line that doesn't parse is refused, so nothing uncheckable is stored.
`process` (machined, 3D printed, bought in) can be stated per body.

## Automatic checks

These always run, whatever requirements are stored:

- **Bodies:** each must be closed (watertight); a degenerate body is a problem; a body under
  0.2 mm thick is an advisory (sliver).
- **Features:** failed features are problems; warnings are advisories.
- **Interference** across every pair of bodies. Thread fits are recognised automatically (an
  external thread in a coaxial hole or internal thread of the right size), as are declared `fit`s.
  Any other overlap is a collision, with where it is and how to declare it if it's intended. Pairs
  SolidCraft could not check are listed and keep the status at *review*.
- **Threads:** a thread that isn't ISO 261 is an advisory naming the nearest standard threads; an
  ISO thread that isn't a stock size is noted; a tapped bore that isn't the tap drill is an
  advisory; a tapped bore at or above the major diameter is a problem (nothing for the tap to cut).

**Printed bodies:** a body whose intent says `printed` gets the print checks below as
advisories, unless a `printable` requirement already judges it.

## Print checks

Measured on the body's mesh, in its print direction (`up`; `+Z` when not stated, and the report
says so):

| Check | Fails `printable` when | Default |
|---|---|---|
| Overhang | the downward faces steeper than the overhang angle (from vertical), above the first 0.5 mm, add up to more than `max` mm². `supports` accepts them. The message says where they are. | 45°, 25 mm² |
| Bed contact | no flat face lies on the bed (it would stand on an edge or a curve). Measured on SolidCraft's exact faces. | |
| Walls | the thinnest wall is under two perimeters of the nozzle (at least 1 mm) | 0.4 mm nozzle |
| Warping | the footprint on the bed is longer than the material usually prints flat. Between 70 % and 100 % of that, a warping material (ASA, ABS, PA, PC, PP) gets an open advisory, but `printable` still passes. `enclosed` allows larger parts. | see `src/print.rs` |
| Build volume | with `bed=(x,y,z)`: the part doesn't fit, even turned on the bed | |

The warping sizes are rules of thumb for FDM printing on an open printer (PLA 250 mm, PETG 200,
ASA 120, ABS 80, PA/PC/PP 60; about twice that enclosed; fibre-filled grades 1.5×), and every
message says so. The report's `print` block gives the measurements per body: overhang, bed
contact, footprint, plan size and height.

**Status:** *failed* when anything failed or there is a problem; *passed* only when something
passed and nothing was skipped, unsupported or unchecked; *needs review* otherwise. For example:

`Requirements 10/12 passed, 1 failed, 1 unsupported; 1 problem (Plate/Block overlap 175.0 mm³ …); no advisories; 1 intended fit allowed.`

## Working with a machining check

Printing and machining share the intent: `process` routes a body to the print checks or to a
machining check, and `material` serves both. A machining check (such as m11y's) fits in as a
requirement kind next to `printable`, e.g. `machinable score>=70 setups<=2`, reading the same
intent. To add one:

- **Language:** a variant and its parser in `src/assertions.rs`, like `Printable`.
- **Evaluation:** a branch in `Ctx::eval` (`src/eval.rs`) returning pass or fail with a message.
  The body's intent is `Ctx::intent(body)`.
- **Automatic checks:** advisories for bodies declared `machined`, next to `print_advisories`.
- **Host commands:** every SolidCraft command the plugin calls must be listed in
  `runtime.commands` in `go-no-go/plugin.json`.
- **Tests:** an end-to-end example in `fixtures/`, like `fixtures/print.json`.

## Known limits

- **Agents are asked to approve every check.** `check` only reads, but SolidCraft marks some of
  the queries it needs as edits, so the plugin has to declare it an edit. It never changes the
  design and adds no undo step. (Upstream issue: finding 1 in
  [docs/solidcraft-findings.md](docs/solidcraft-findings.md).)
- Checks don't re-run on every edit; use the Check button. SolidCraft's change listeners can update
  a panel, but get 0.1 s and read-only commands, which is too little for a check.
- `min_wall` and `room` see only shown bodies; hidden bodies are skipped with a message.
- On cut (modelled) threads, `female`/`male` and `depth>=` need SolidCraft 0.56 or later; older
  versions list only cosmetic threads, so they are skipped with the reason. SolidCraft's hole finder
  does not see a hole once its thread is cut, so `hole` and `holes` miss it: use `thread`.
- The thread table covers metric ISO 261 threads only.
- Print checks read top-level bodies only (SolidCraft gives a component's mesh in its own frame),
  and print directions are the six axis directions. Bridges are counted as overhang.

## Building from source

Needs Rust with the `wasm32-unknown-unknown` target, `wasm-tools`, and SolidCraft installed (the
build uses `solidcraft-cli`; set `SOLIDCRAFT_CLI` if it isn't in `/Applications`).

```sh
./build.sh --require-cases   # unit tests, WebAssembly build, SolidCraft's plugin check and tests; makes go-no-go.zip
./dev-install.sh --user      # install into SolidCraft's plugins folder
python3 fixtures/run.py      # end-to-end fixtures (stud plate, thread faults, wire saw, joint travel)
```

`build.sh` uses a private toolchain in `.toolchain/` when present.

```text
go-no-go/          the package: plugin.json, go-no-go.wasm, tests/
go-no-go-src/      the Rust crate
  src/assertions.rs    the language (parser)
  src/model.rs         reads the design through SolidCraft commands (the Host trait)
  src/eval.rs          evaluation, automatic checks, report and headline
  src/iso.rs           thread knowledge: ISO 261, stock table, tap drills
  src/tables.rs        stock metric threads (generated; from cq_warehouse's data and ISO 261/262)
  src/lib.rs           entries and the panel (WebAssembly only)
fixtures/              end-to-end designs and requirements
docs/design.md         why it is built this way
docs/solidcraft-findings.md   SolidCraft issues found along the way
```

The core (`assertions`, `model`, `eval`, `iso`) doesn't depend on WebAssembly; it reaches
SolidCraft only through the `Host` trait.

## License

Apache License 2.0; see [LICENSE](LICENSE).
