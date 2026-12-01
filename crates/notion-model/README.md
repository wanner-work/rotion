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
`remove_annotation`, `range_has_mark`, `split_text`, `move_text_slice`, and `move_text_slice_into_block` operate on individual
text instances. Public offsets and ranges are **UTF-8 byte offsets**
at scalar boundaries; wire counters and lengths are treated as UTF-16 units.
Captured fixtures do not independently establish astral-character counting,
so this JavaScript-compatible assumption should be verified against a capture.

Construct an `EditContext::new(space_id, user_id, client_id, time_ms)` and use
the pure builders in `actions`: `type_text`, `delete_range`, `replace_text`,
`enter`, `backspace_at_start`, `delete_forward`, `indent`, `outdent`,
`move_blocks`, `duplicate`, `delete_blocks`, `turn_into`, `markdown_shortcut`,
`slash_replace`, `create_page`, `annotate_selection`, `toggle_annotation`,
`remove_annotation`, `insert_mention`, and `toggle_todo`. Each returns an
`Action` with transactions, inverse operations,
and a `CaretHint`; some contextual operations return an error when unavailable.
Slash replacement has two transactions; use `Action::transactions()` rather than
assuming there is only one. `Action::apply` applies them atomically. For later
undo/redo, derive the opposite operations from the current state using
`RecordMap::apply_with_inverse`; wrap inverse operations in `Transaction::undo`,
or use `RecordMap::undo_transaction(operations, context)`, which applies the
derived inverse to the map and wraps it in the captured revision shape
(`revisionActions.performUndoRedoRevisionTransaction` with restored
last-edited values first, the current-time refresh last, and
`isUndoTransaction`). Deriving the opposite of a returned transaction's
`operations` with `RecordMap::inverse_operations` yields the next redo/undo
step. Serialize `TransactionEnvelope::new(transactions)` for the API. The
caller owns scheduling, retries, durable queueing and synchronization.

## Inline formatting

Annotation removal is captured (J1-J5): the client sends a dedicated
`removeAnnotation` command (opVersion 2) with `annotationKey` instead of the
annotation value and a fresh marker id; the CRDT is append-only, so the `t:"a"`
marker stays and a `t:"r"` marker (fields `i`, `s`, `e`, `k`) is appended.
`spans()`/`segments()` therefore merge both kinds: a mark is active on a
character only if an add covers it that no later remove of a matching key
covers; overlapping adds of the same mark are coalesced. Underline's key is
`_`; colour adds use `h`, while colour removal targets `hf` (foreground) or
`hb` (`*_background`, inferred) and, for a selection starting at offset 0,
anchors at the start sentinel, where the remove marker is then stored.
`toggle_annotation` implements the editor rule: entirely marked ->
`remove_annotation`, entirely unmarked or mixed -> `add_annotation` over the
whole selection. Annotation transactions close with a last-edited touch on
the block and on the parent page only when its `last_edited_time` is more
than about 30 s behind (reconstructed; observed touches were 41-153 s stale,
non-touches 0-13.5 s).

## Limitations

The captured single-child nested slice supports typing, deletion and inline formatting using the child node's text-instance ID and search label. Multi-slice layouts remain read-only; splitting or merging a nested slice and undoing such structural edits are still locked because their wire shapes have not been captured. Immediately after an optimistic split, edits use the source search label until a refreshed record provides the server label. Child positioning beyond the captured shape remains unverified. Some
cross-instance ID collisions require a reinsertion fallback; unusual concurrent
slice moves and complex formatting have not been validated against a server.
Annotation undo now emits the captured `removeAnnotation`/`addAnnotation` shapes
with fresh marker ids, but the redacted `isUndoTransaction` boolean is assumed
`true`, the parent-touch threshold is only bracketed (13.5-41 s), colour
removal anchoring was observed for a selection at offset 0 only, `hb` is
inferred, and a remove marker suppresses matching adds from other clients
regardless of order (concurrent cross-client formatting is unresolved). Undo of structural metadata
uses JSON null for previously absent keys. Action debug strings and optional
edited-parent touches beyond the golden captures need further verification;
movement is an approximation for complex multi-selection/tree situations.
Plain shortcuts and quote typography are supported, but full Notion inline
filter behavior, nonempty slash replacements, and comprehensive mention and
formatting edge cases still need additional captures and tests.
