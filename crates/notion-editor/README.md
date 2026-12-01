# notion-editor

Per-page Rune editor. The shared API is described in
`docs/editor-contract.md`. Mutations use `notion-model::actions` or the small
local structural builders documented below;
committed transactions are already applied to the supplied `RecordMap` and
must be drained and queued by the host.

## Additional host hooks

These backward-compatible hooks are needed in addition to the original contract:

- Forward Rune's application-level IME events to the active editor:
  `App::new(spec).on_ime(|s, ev, tx| AppState::editor_lens(s).on_ime(ev, tx))`.
  Route this only when the active page editor is applicable. The editor checks
  its actual focus and read-only state before accepting an event.
- In the host poll callback, call the active editor's
  `editor.poll(tx, AppState::editor_lens)`. This drives and extends selection
  while autoscrolling at the viewport edge. Continue draining effects in poll.
- For paste events delivered to the application root (for example native menu
  or scripted paste, rather than ⌘V), forward the content to
  `AppState::editor_lens(s).on_paste(content, tx)`. The editor's ⌘V handler
  requests the clipboard directly and does not require this hook.

The offline demo wires these hooks. The application owner should add these
additions to the shared contract and host integration.

## Running the demo

```sh
~/.cargo/bin/cargo run -p notion-editor --example demo -- --snap /path/demo.png --theme light
~/.cargo/bin/cargo run -p notion-editor --example demo -- \
  --script crates/notion-editor/examples/scripts/edit.json --at mark:done --snap /path/edit.png
~/.cargo/bin/cargo test -p notion-editor --lib
~/.cargo/bin/cargo test --release -p notion-editor --lib perf_2000_blocks_type_and_scroll -- --nocapture
```

The demo uses local sample CRDT records; it performs no network I/O.

## Known limitations

Simple-table cells use legacy rich-text property updates, not CRDT text. Row
and column deletion, header toggles, and resizing use the conservative shapes
described as inferred in `fixtures/notion-capture/SUMMARY5.md`; they have not
been validated against a server. Table range selection uses Shift-click.

This is not yet a complete Notion editor. Inline filter undo works around duplicate inverse CRDT item IDs by
building a replacement with a fresh client ID; cross-block selection replacement
copies the surviving tail with action builders instead of using the model's
slice-move inverse, which can reject overlapping identities. These produce
different wire operations from the Notion captures. Cross-block replacement
rejects a trailing block with children to avoid losing its subtree.

`gutter.rs` contains local builders for inserting an empty sibling, setting a
block color, and arbitrary before/after/child drops because the model does not
expose these placements. They derive inverses from `RecordMap` and use captured
`set`/`update`/`listRemove`/`listBefore`/`listAfter` shapes, but their action
names and edge cases have not been validated against the server.

Resolved mentions are represented with non-breaking styled spans and a model-to-
display offset map, rather than Rune's native pill primitive (which cannot yet
be shaped through the same public layout API). Paste over block selections,
HTML import, nested-selection edge cases, IME reconversion and some complex
block movement still need work. The host must forward remote
changes through `records_changed`; text edits update a cached flattened tree
and only rebuild changed rows, while structural or remote changes rebuild it.
