# notion-editor

Per-page Rune editor. The shared API is described in
`docs/editor-contract.md`. All mutations go through `notion-model::actions`;
committed transactions are already applied to the supplied `RecordMap` and
must be drained and queued by the host.

## Additional host hooks

Two backward-compatible hooks are needed in addition to the original contract:

- Forward Rune's application-level IME events to the active editor:
  `App::new(spec).on_ime(|s, ev, tx| AppState::editor_lens(s).on_ime(ev, tx))`.
  Route this only when the active page editor is applicable. The editor checks
  its actual focus and read-only state before accepting an event.
- In the host poll callback, call the active editor's
  `editor.poll(tx, AppState::editor_lens)`. This drives and extends selection
  while autoscrolling at the viewport edge. Continue draining effects in poll.

The offline demo wires both hooks. The application owner should add these
additions to the shared contract and host integration.

## Running the demo

```sh
~/.cargo/bin/cargo run -p notion-editor --example demo -- --snap /path/demo.png --theme light
~/.cargo/bin/cargo run -p notion-editor --example demo -- \
  --script crates/notion-editor/examples/scripts/edit.json --at mark:done --snap /path/edit.png
~/.cargo/bin/cargo test -p notion-editor --lib
```

The demo uses local sample CRDT records; it performs no network I/O.

## Known limitations

This is not yet a complete Notion editor. Exact formatting-toggle removal and
wire-safe annotation undo need a captured/validated remove-annotation operation
in the model. Inline filter undo works around duplicate inverse CRDT item IDs by
building a replacement with a fresh client ID; cross-block selection replacement
copies the surviving tail with action builders instead of using the model's
slice-move inverse, which can reject overlapping identities. These produce
different wire operations from the Notion captures. Cross-block replacement
rejects a trailing block with children to avoid losing its subtree.

Inline markdown filters are currently run only at the end of a block; formatting
existing selections only adds marks, it does not toggle them off. Selection
offset mapping for resolved page/user/date mentions is not yet atomic or
reliable. Some complex block movement, nested selection, IME reconversion,
slash-menu edge cases, clipboard operations, and long-page performance still
need work and broader tests. Text rows are virtualized and memoized, but the
visible tree is still flattened and hashed on each view. The host must forward
remote changes through `records_changed`.
