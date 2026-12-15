# Findings about SolidCraft (to raise upstream)

Found while building and testing Go/No-Go, then called AIE Validate (2026-11-30 to 2026-12-01), on
SolidCraft 0.52. Checked again against 0.65.0 (2026-12-15): finding 1 is fixed for `model.threads`
only; finding 2 is fixed (0.53), within a listener's small budget; finding 4 is fixed for
`model.threads` (0.56), but `inspect.hole_stacks` still misses a hole once its thread is cut. The
others were not checked again.

1. **Read-only queries are marked as edits.** `model.threads`, `inspect.interference`,
   `inspect.clearance`, `joint.sweep`, `model.body_features` and `joint.list` lack `.read_only()`
   in their command specs (`crates/engine/src/cmd/…`), although they change nothing. A plugin
   entry declared `"effect": "read"` therefore cannot call them, so `check` is declared an edit.
   It adds no undo step, but SolidCraft's assistant asks for approval each time. A one-line change
   per command would fix it.
2. Plugin listeners (`design.changed`) cannot update a panel yet (SolidCraft issue #19516), so
   checks can't re-run on every edit.
3. From `solidcraft-cli run` scripts a plugin entry must be called through `plugin.run`; the
   `go-no-go.check` form works in the app and over MCP, but not in CLI scripts.
4. `model.threads` lists only cosmetic threads: a modelled (cut) thread leaves no thread record
   (`crates/doc/src/eval_thread.rs`, `if !*modeled { st.threads.push(..) }`), so nothing can read
   its axis or length. Once a hole's thread is cut, `inspect.hole_stacks` no longer finds the hole
   either. Recording modelled threads too (with `modeled: true`) would fix both.
5. A plugin run is limited to 256 host calls by default. A design with very many bodies with holes
   could get close; the limit can be raised in `--plugin-limits`.
6. A host command over the plugin transfer budget (`model.mesh` over 16384 triangles) ends the
   whole plugin entry instead of returning an error the plugin can handle, and there is no way to
   ask for a mesh's size first.
7. CLI `plugin.run` does not check a plugin's host-call parameters, while the app does, so a call
   with an unknown key passes every CLI test and fails only in the app.
8. A cosmetic thread on a short Ø12 end of a shaft that has another Ø12 end ran the whole 347 mm
   between them (`solid.thread` with the default extent); `extent: length` avoids it.
9. The app ships no plugin documentation. Manifest fields such as an entry's `model_group` (whether
   it appears in the Model tab's Plugins group) are only discoverable from the binary.
