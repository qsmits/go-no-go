# Design notes

## Why

SolidCraft measures a design exactly, but it only checks against numbers supplied with each call.
Nothing remembers *what the design is supposed to be*. Go/No-Go keeps that intent as requirements
inside the design, so any person or agent can ask at any time: does this still match what was
asked? The answer comes with an honest headline: a check that can't be run is reported as
`unsupported`, never as passed.

## Approach

Approaches considered:

1. **A plugin that asks SolidCraft for measurements and judges them in Rust** (chosen).
   SolidCraft's own read commands do the geometry (`inspect.measure`, `inspect.hole_stacks`,
   `model.threads`, `inspect.interference`, `inspect.clearance`, `inspect.classify_points`,
   `joint.sweep`, `model.mesh`). The plugin only parses, matches and judges: small, fast, and no
   geometry code to keep in step with the kernel.
2. Reimplementing the geometry checks in the plugin. Far more work, and most of it would duplicate
   what SolidCraft already measures exactly.
3. An outside program checking an exported STEP file. Loses the live, in-app experience, and two
   kernels could disagree.

## How it works

- **Requirements live in the design**, in the plugin's own data (`storage@0.1`), so they are saved
  with it, undo with it and travel with the file. Shape:
  `{"targets": {"<body name>" | "design": {"process": "machined"|"printed"|"purchased"|null, "lines": [..]}}}`.
- **Entries**
  - `set-requirements` (edit): body, lines, process. One undo step. Lines that don't parse are
    refused here, so a requirement that can never be checked is never stored.
  - `remove-requirements` (edit): a body's requirements, or single lines.
  - `check`: evaluates everything (or one body), fills the panel and returns the report. Declared
    `edit` and a long job, although it never edits and adds no undo step: several of SolidCraft's
    read queries are marked as edits (see `solidcraft-findings.md`).
  - `requirements` (read): the stored requirements.
  - `spec` (read): a metric thread lookup (standard, stock, tap drill).
- **Panel** "Checks": a summary and a table (target, check, status, detail), with a Check button.
- **Report:** per target `passed / failed / skipped / unsupported / unparsed`, plus problems,
  advisories, intended fits and one headline. Status is `passed`, `checks_failed` or `review`.

## Thread fits

The most common false alarm in an assembly check is a screw in a threaded hole: the solids overlap
by design. A pair is a **thread fit** when one body has an external thread and the other a coaxial
hole or internal thread within the thread's diameters. Its overlap is allowed up to the ring
between the major diameter and the tap drill over the engaged length, plus 10 %. Declared `fit`
pairs are allowed too. Anything else that overlaps is a collision.

## Intent and processes

A body's intent (process, material, print direction, nozzle) is stored next to its requirements.
`process` routes the body: printed bodies get the print checks (`src/print.rs`), machined bodies
are left to a machining check. Each print finding has a level: *fail* fails `printable`,
*caution* is an open advisory that doesn't (a moderate warp risk), *info* is noted, *fine* is the
measurement behind a pass. Overhang and footprint come from the mesh; bed contact from SolidCraft's
exact faces, because a mesh lays a flat strip under any cylinder.

## Code

The core (`assertions`, `model`, `eval`, `iso`) doesn't depend on WebAssembly. It reaches
SolidCraft only through the `Host` trait (`run(command, args) → JSON`); only `lib.rs` (the entries
and the panel) is WebAssembly-specific.

## Later

`min_section`; bridges told apart from overhangs; snap-fit checks; a machining requirement next to
`printable`; sweeps over a design parameter instead of a joint; re-checking after each edit (a
change listener can update the panel since SolidCraft 0.53, but gets 0.1 s and read-only commands).
