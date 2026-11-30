# notion-model

In-memory records, CRDT text and transaction builders. No file or network I/O.

## Reading records

`RecordMap::from_response(&Value)` and `merge_response(&Value)` accept either an
API response containing `recordMap` or a bare record map. Older record versions
never replace newer ones. `get(table, id)` and `record(&Pointer)` return borrowed
records; `block(id)`, `space_view(id)`, `team(id)`, `collection(id)` and
`collection_view(id)` expose typed read views. `Block::title_segments()` reads
legacy rich text; `Block::crdt()` reads editable CRDT data. `Mark::Unknown`
preserves unsupported wire annotations.

## Text and edits

`CrdtText::empty()` makes a fresh text instance and `ClientId::new()` makes a
session client ID. Keep the client ID for the session. `visible_text()`,
`spans()`, `segments()`, `insert_text`, `delete_text`, `add_annotation`,
`split_text`, `move_text_slice`, and `move_text_slice_into_block` operate on
individual text instances. Public offsets and ranges are **UTF-8 byte offsets**
at scalar boundaries; wire counters and lengths are treated as UTF-16 units.
Captured fixtures do not independently establish astral-character counting,
so this JavaScript-compatible assumption should be verified against a capture.

Construct an `EditContext::new(space_id, user_id, client_id, time_ms)` and use
the pure builders in `actions`: `type_text`, `delete_range`, `replace_text`,
`enter`, `backspace_at_start`, `delete_forward`, `indent`, `outdent`,
`move_blocks`, `duplicate`, `delete_blocks`, `turn_into`, `markdown_shortcut`,
`slash_replace`, `create_page`, `annotate_selection`, `insert_mention`, and
`toggle_todo`. Each returns an `Action` with transactions, inverse operations,
and a `CaretHint`; some contextual operations return an error when unavailable.
Slash replacement has two transactions; use `Action::transactions()` rather than
assuming there is only one. `Action::apply` applies them atomically. For later
undo/redo, derive the opposite operations from the current state using
`RecordMap::apply_with_inverse`; wrap inverse operations in `Transaction::undo`.
Serialize `TransactionEnvelope::new(transactions)` for the API. The caller
owns scheduling, retries, durable queueing and synchronization.

## Limitations

Nested CRDT slice trees are rejected instead of silently flattened. Some
cross-instance ID collisions require a reinsertion fallback; unusual concurrent
slice moves and complex formatting have not been validated against a server.
Annotation undo currently emits `removeAnnotation`, whose wire shape was not
captured and must not be assumed server-compatible. Undo of structural metadata
uses JSON null for previously absent keys. Action debug strings and optional
edited-parent touches beyond the golden captures need further verification;
movement is an approximation for complex multi-selection/tree situations.
Plain shortcuts and quote typography are supported, but full Notion inline
filter behavior, nonempty slash replacements, and comprehensive mention and
formatting edge cases still need additional captures and tests.
