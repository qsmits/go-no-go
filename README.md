# Go/No-Go

A SolidCraft plugin that keeps a design's **requirements inside the design** and checks the design
against them, using SolidCraft's own exact measurements. Requirements use the same assertion
language agents already write for AI Engineering, so the same lines work in both.

A check tells you, in seconds, whether the part still matches what was asked: sizes, holes,
threads, wall thickness, clearances between parts, joint travel. It also flags problems nobody
wrote down, such as collisions, open bodies, failed features and non-standard threads.

Version 0.4.0. See [CHANGELOG.md](CHANGELOG.md).

## Install

In SolidCraft: **Preferences › Plugins › Install plugin…** and pick `go-no-go.zip`.
Installing again over an older version is fine; no restart is needed.

## Use

**In the app.** Run **Inspect › Check**. The **Checks** panel docks on the right with a status
(Failed, Passed or Needs review), a short summary (requirements, problems, advisories, intended
fits, coverage) and one row per finding, worst first. The panel's **Check** button runs it again.
Widen the panel to read the Detail column.

**With an agent.** An agent connected to SolidCraft's MCP server sees five tools:

| Tool | Does |
|---|---|
| `go-no-go.set-requirements` | stores requirements for a body or the whole design (one undo step) |
| `go-no-go.check` | runs every check and returns the report as JSON, in AI Engineering's shape |
| `go-no-go.requirements` | lists the stored requirements |
| `go-no-go.remove-requirements` | removes a body's requirements, or single lines |
| `go-no-go.spec` | looks up a metric thread: standard or not, stock or not, tap drill |

The usual flow: the agent writes the requirements before modelling (a requirement may name a body
that doesn't exist yet; it reads as *pending*), then runs `check` after each modelling stage.

Requirements are saved in the `.sc` file, so they travel with the design and undo with it.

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

**Status:** *failed* when anything failed or there is a problem; *passed* only when something
passed and nothing was skipped, unsupported or unchecked; *needs review* otherwise. For example:

`Requirements 10/12 passed, 1 failed, 1 unsupported; 1 problem (Plate/Block overlap 175.0 mm³ …); no advisories; 1 intended fit allowed.`

## Coming from AIE Validate

Go/No-Go was called AIE Validate up to 0.3.3. A design's requirements are filed under the plugin's
id, so designs set up with AIE Validate need moving once (close them in SolidCraft first):

```sh
python3 migrate-from-aie-validate.py design.sc [more.sc ...]
```

It adds Go/No-Go's copy, keeps everything else byte for byte, and leaves a backup next to each file.

## Known limits

- **Agents are asked to approve every check.** `check` only reads, but SolidCraft marks some of
  the queries it needs as edits, so the plugin has to declare it an edit. It never changes the
  design and adds no undo step. (Upstream issue: finding 1 in
  [docs/solidcraft-findings.md](docs/solidcraft-findings.md).)
- Checks don't re-run on every edit; use the Check button (SolidCraft can't yet update a plugin
  panel from a change listener).
- `min_wall` and `room` see only shown bodies; hidden bodies are skipped with a message.
- On cut (modelled) threads, `female`/`male` and `depth>=` are skipped with the reason: SolidCraft
  records axis and length only for cosmetic threads.
- The thread table covers metric ISO 261 threads only.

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
  src/tables.rs        generated from LLMCAD's llmcad_std/tables.py
  src/lib.rs           entries and the panel (WebAssembly only)
fixtures/              end-to-end designs and requirements
docs/design.md         why it is built this way
docs/solidcraft-findings.md   SolidCraft issues found along the way
```

The core (`assertions`, `model`, `eval`, `iso`) doesn't depend on WebAssembly; it reaches
SolidCraft only through the `Host` trait, so the same Rust could serve AI Engineering through PyO3.

## License

Apache License 2.0; see [LICENSE](LICENSE).
