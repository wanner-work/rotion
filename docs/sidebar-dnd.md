# Sidebar drag and drop

`app/src/sidebar_dnd.rs` owns pointer drags independently of the editor. The title
surface is draggable; disclosure, plus and menu buttons keep their own input.
Stable section/row keys survive expansion. The upper/lower quarter of a tree row
inserts before/after it; the middle nests. Favorites use halves and only their
top-level entries can be dragged. Private and team headers accept root moves.

Hover expansion runs after 650 ms, edge scrolling runs every frame, and Escape
cancels without writes. Both the drop and Undo go through `apply_action` /
`commit_transactions`, the durable structural write queue. A definite rejection
applies the saved inverse immediately, unless a newer queued edit touches the
same records (then the existing authoritative resync handles reconciliation).
Offline/transport failures keep the optimistic change and durable retry queue.

## Notion web observations (2026-12-02)

Captured `saveTransactionsFanout` by wrapping fetch in an agent-owned Chrome tab,
using only two newly created **Rotion DnD scratch A/B** pages. Both were unstarred
and moved to Trash afterwards. The original four favorites retained their exact
relative order; the opened tab was closed.

All drops used `outlinerActions.confirmAndHandleDrop`:

* **Favorite reorder:** one root `update` on `space_view`, with the complete
  `bookmarked_pages` array. No listRemove or last-edited touch. Toggle operations
  remain the existing `listBefore` / `listRemove` path. Both apply to the same local
  `space_view` record; a toggle retires a pending reorder undo (its whole-list write
  would otherwise drop or resurrect the toggled page).
* **Private → child page:** source `update {alive:false}`, space-view
  `listRemove private_pages`, destination `insertChildrenAfter content` with
  `{ids:[source]}` and additional updated pointers for destination and source,
  then last-edited touches. `insertChildrenAfter` revives and reparents the page.
* **Child page → team header:** source `update {alive:false}`, old parent's
  `listRemove content`, source `update {alive:true,parent_id:team,parent_table:"team"}`,
  team `listAfter team_pages`, then source and old-parent touches.
* **Team → Private header:** source `update {alive:false}`, two identical team
  `listRemove team_pages` operations, source
  `update {alive:true,parent_id:space,parent_table:"space"}`, space-view
  `listBefore private_pages`, source `update {permissions:null}`, source
  `update {permissions:[{role:"editor",type:"user_permission",user_id:user}]}`,
  then a source touch.

The action builder keeps those shapes and reuses the model's transactional
inverse/apply machinery. Anchored reorder operations use the actual parent list
(including page children inside toggles/columns), not flattened sidebar indices.

### Remaining parity limitations

* First-child insertion into a nonempty page uses the existing explicit
  parent-update + `listBefore` operations. That precise position wasn't captured
  in Chrome; nested append and root transitions above were captured.
* Notion's Team → Private confirmation dialog is not implemented; dropping
  applies the move with an Undo toast.
* No keyboard-only drag UI, cross-workspace moves, multi-page drags, or inline
  database moves. Unsupported or unloaded ancestor chains are rejected safely.

## Verification

Model tests cover wire operations, sibling ordering, permissions, undo and cycles.
App pointer tests cover nesting/tree updates, favorites-only reorder, team moves,
Escape, ordinary clicks, hover expansion, stationary edge scroll and rejection.

```sh
~/.cargo/bin/cargo test -p notion-model
~/.cargo/bin/cargo test -p rotion
~/.cargo/bin/cargo build -p rotion
./target/debug/rotion --scene sidebar-dnd \
  --script app/scripts/sidebar-dnd-nest.json --at mark:drag \
  --snap /private/tmp/claude-501/rotion-shots/sidebar-dnd-nest-light.png \
  --size 1280x800 --scale 2 --theme light
```

The `sidebar-dnd-favorite.json` script shows the blue insertion line. The nesting
script also has `expanded` and `dropped` marks. Light/dark snapshots of both drag
states were generated and visually inspected under
`/private/tmp/claude-501/rotion-shots/sidebar-dnd-*.png`.
