# Go/No-Go (formerly AIE Validate): design notes from version 0.1

Date: 2026-11-30 (written overnight, without the user available; every call below is mine and
open to change).

## Why

AI Engineering's one unique feature is its validation layer: requirements stated as checks that
restate what was asked, evaluated automatically, with an honest headline. SolidCraft gives the
nicer modelling experience but checks only against numbers the agent supplies per call
(`expect`). This plugin is a first test of whether AI Engineering's validation works inside
SolidCraft, written in Rust as a WebAssembly component.

## Goals and non-goals for this first version

- Goal: something the user can install and try tomorrow, in the app and from an agent.
- Goal: the assertion language agents already write for AI Engineering, so the same lines work.
- Goal: fix the false alarms seen in the saw test, above all thread fits reported as collisions.
- Goal: honest reporting. A check that cannot be run here is reported as `unsupported`, never as
  passed.
- Non-goal: the mesh analyses (thin wall, overhang, min_section, snap fits). They need ray casting
  over a mesh; that is version 2 (SolidCraft's `model.mesh` can supply the mesh).
- Non-goal: the cloud or platform side.

## Approaches considered

1. **Plugin that asks SolidCraft for measurements and evaluates in Rust** (chosen). SolidCraft's
   own read commands do the geometry (`inspect.measure`, `inspect.hole_stacks`, `model.threads`,
   `inspect.interference`, `inspect.clearance`, `inspect.classify_points`, `joint.sweep`). The
   plugin only parses, matches and judges. Small, fast, and no geometry code to keep in step with
   a kernel.
2. Port the Python checks wholesale, including the mesh analyses. Far more work, and most of it
   would duplicate what SolidCraft already measures exactly.
3. An outside program checking an exported STEP with the existing OCCT code. Reuses the Python,
   but loses the live, in-app experience and two kernels could disagree.

## How it works

- **Requirements live in the design**, in the plugin's own data (`storage@0.1`), so they are
  saved with it, undo with it, and travel with the file. Shape:
  `{"targets": {"<body name>" | "design": {"process": "machined"|"printed"|null, "lines": [..]}}}`.
- **Entries**
  - `set-requirements` (edit): body, lines, process. One undo step. Lines that do not parse are
    refused here, so a requirement that can never be checked is never stored.
  - `remove-requirements` (edit): body.
  - `check`: evaluates everything (or one body), fills the panel, returns the report. Declared
    `edit` and a long job, although it never edits and adds no undo step: several of
    SolidCraft's read queries are marked as edits upstream (see README, findings).
  - `requirements` (read): the stored requirements.
  - `spec` (read): stock-thread lookup, the equivalent of `cad.spec`.
- **Panel** "Checks": a headline and a table (target, check, status, detail), with a Check button.
- **Report** follows AI Engineering's shape: per target `passed / failed / skipped / unsupported /
  unparsed`, problems, advisories, and a headline in the same wording
  (`Requirements 5/6 passed, 1 failed; 1 advisory open (...); coverage assertions only.`).
  Status is `passed`, `checks_failed` or `review`, as on the platform.

## Assertion language (version 0.1)

Per body: `single_solid`, `bbox X Y Z [tol=]`, `volume V [tol=]`, `holes N`,
`hole d= [through|blind] [axis=X|Y|Z|(x,y,z)] [atol=] [depth=] [count=] [at=(..)] [tol=]`,
`thread SPEC [female|male] [depth>=N] [count=N]`.

Whole design (target `design`): `solids N`, `bbox`, `volume`, `no_overlap A B`,
`contact A B [min_volume=]`, `clearance A B min=`, `seated A B [gap=]`, and two new ones:

- `fit A B [thread|press|any] [max=mm3] [reason=...]`: this overlap is intended. A collision
  check reports it as an intended fit instead of a collision, and fails it only above `max`.
- `moves JOINT from=a to=b`: the joint can be driven from a to b with no collision (SolidCraft's
  `joint.sweep`; declared fits are left out).

Same defaults and tolerances as LLMCAD's `app/assertcheck.py`.

## Automatic checks (always run)

- Each body closed and consistently oriented (watertight); degenerate volume or bounding box.
- Sliver: a bounding-box dimension under 0.2 mm (advisory).
- Features that failed to build (problem) or warn (advisory).
- Interference between all bodies. A pair is a **thread fit** when one body has an external
  thread and the other a coaxial hole or internal thread within the thread's diameters; its overlap
  is allowed up to the ring between the major diameter and the tap drill over the engagement
  length (+10 %). Declared `fit` pairs are allowed too. Anything else that overlaps is a problem.
- Non-stock threads (not in the ISO table LLMCAD uses) are an advisory: check tap and die
  availability. This is the check that caught M30x0.75 in the saw test.
- Process: on a body declared `machined`, no printing rules apply (none exist yet in 0.1).

## What is left for later

Thin wall, overhang and min_section on `model.mesh`; snap-fit checks; sweeps over a parameter
instead of a joint; a listener that re-checks after each edit (SolidCraft's listeners cannot update
a panel yet, see its plugins doc); sharing the Rust core with AI Engineering through PyO3.
