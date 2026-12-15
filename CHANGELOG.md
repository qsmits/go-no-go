# Changelog

## 0.5.2 (2026-12-15)
For SolidCraft 0.56 and later, which list cut (modelled) threads with their axis and length. Tested
on SolidCraft 0.52 and 0.65.
- `thread` requirements check `female`/`male` and `depth>=` on cut threads; the wrong gender fails
  instead of being skipped.
- No tap drill or blank size advisory on a cut thread: SolidCraft sets the hole or shaft to the
  thread's own size.
- A cut thread that isn't ISO 261 is reported once, not twice.
- `solidcraft-workshop.json`, for the SolidCraft Workshop.

## 0.5.1 (2026-12-15)
- The repository moved to [Jule-Labs/go-no-go](https://github.com/Jule-Labs/go-no-go). The plugin
  now names it for updates, so SolidCraft can offer new releases. Needs SolidCraft 0.49 or later.
- New plugin description. The advice for agents (requirements first, check after each stage) moved
  to the fields of `set-requirements` and `check`.
- The checks themselves are unchanged.

## 0.5.0 (2026-12-11)
- **Intent per body** (`set-intent`): process, material, print direction and nozzle, stored in the
  design next to the requirements. Setting or removing requirements keeps it.
- **Print checks** for printed bodies: overhang needing support (with where it is), bed contact
  (from exact faces), walls under two perimeters, warping by material and footprint, and build
  volume. As a `printable` requirement (pass or fail) and as automatic advisories for bodies
  declared printed. The report gets a `print` block with the measurements.
- Wall and print checks share one mesh per body.

## 0.4.0 (2026-12-11)
- Renamed from AIE Validate to **Go/No-Go** (plugin id `go-no-go`). Agent tools are now
  `go-no-go.check`, `go-no-go.set-requirements` and so on.
- Licensed under the Apache License 2.0.

## 0.3.3 (2026-12-11)
- Less ribbon clutter: only **Check** has a button (Inspect tab). No entry appears in the Model
  tab's Plugins group. Every entry is still available to agents.
- Thread table: the second- and third-choice ISO 261 coarse sizes were missing (M1.4, M1.8, M2.2,
  M3.5, M4.5, M7, M9, M11), so a bare `thread M3.5` was refused as unparsable. Added.
- Documentation rewritten for users; SolidCraft findings moved to `docs/solidcraft-findings.md`.

## 0.3.1
Found while checking the 110-body wire saw v3 in the app:
- `document.inspect` was called with a `sketches` key the engine does not accept. The CLI does not
  check command parameters, so the tests passed, but in the app the call failed silently: hidden
  bodies were not seen and cut threads were not read. Fixed.
- Meshes for ray checks start coarse (0.5 mm) and are refined only while the predicted size stays
  well under the host's limit (the host ends the whole entry on an over-budget `model.mesh` reply).
- Threads on inserted library hardware (nuts, screws: bodies outside the root component) are no
  longer flagged `thread_bore`; the library models a nut's bore at the nominal size.

## 0.3
- Body names with spaces go in double quotes: `seated "Base Plate" "L Bracket"`.
- Cut (modelled) threads are read from the timeline: a `thread` requirement matches them by size
  and body. Two bodies with cut threads of the same size that overlap are read as a thread pair,
  not a collision. Non-standard cut threads get the same advisory as cosmetic ones.
- `room` no longer under-reads for parts that slide on each other.

## 0.2
- `slot`, `min_wall`, `runs` and `room` requirements.
- One call can set several bodies: a line `[Name]` switches body, one undo step.
- A requirement naming a body that does not exist yet is **pending**, not failed.
- `remove-requirements` takes `*` for every body and `lines` to remove single lines.
- `reason=` takes the rest of the line; `process` has `purchased` for bought-in parts.
- Clearer messages for `contact` on touching parts and for an unneeded `fit`.

## 0.1 (2026-11-30)
First version: the assertion language, automatic checks, thread-fit recognition, the Checks panel.
