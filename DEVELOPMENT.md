# Development

Everything technical about Rotion. For what it is and where to get it, see
the [README](README.md).

## Overview

A native macOS client for Notion, built with [Rune](vendor/rune) (Rust, GPU UI).
The chrome (sidebar, tabs, quick find, databases) follows the dense, keyboard-first
opencode-rune style with Inter; the page area renders with Notion's own metrics.
UI language is English; light and dark follow the system.

This repository is a Cargo workspace; the `app` crate (`rotion`) is the
application shell around the sibling crates:

| Crate | Role |
|---|---|
| `notion-api` | blocking client for Notion's internal API (login window, keychain, workers, write batching) |
| `notion-model` | record map, CRDT text, transactions and action builders |
| `notion-store` | per-user SQLite: records, durable write queue, UI state, toggle state |
| `notion-editor` | the page editor (title, blocks, caret, input, popups) |
| `notion-ui` | theme, typography, chrome widgets |
| `app` | this crate: shell, tabs, sidebar, quick find, databases, sync engine, write path |

## Build & run

```sh
~/.cargo/bin/cargo build -p rotion          # debug build
~/.cargo/bin/cargo run -p rotion            # run the windowed app
```

The first frame renders immediately (splash); the keychain/session load starts
after it, on a worker. Without a stored session you get the onboarding screen:
**Log in with Notion** opens the native WKWebView login window (Google, Microsoft,
Apple and SSO work when the site allows them; popups open in their own window); if your login method is blocked, paste `token_v2` and
`notion_user_id` cookie values from a signed-in browser instead.

## Headless verification

The binary ships Rune's tooling in debug builds:

```sh
./target/debug/rotion --list-scenes
./target/debug/rotion --scene shell       --snap /tmp/shell.png  --size 1280x800 --scale 2 --theme light
./target/debug/rotion --scene db          --snap /tmp/db.png     --size 1280x800 --scale 2 --theme dark
./target/debug/rotion --scene quick-find  --snap /tmp/find.png   --size 1280x800
./target/debug/rotion --scene onboarding  --snap /tmp/login.png --size 1280x800
```

Scenes: `onboarding`, `onboarding-token` (token form open, with an error; check it at
`--size 720x480` too), `shell` (sidebar + tabs + page), `quick-find` (Cmd-P palette),
`db` (database table with view tabs), `db-menu` (row actions), `db-more` (the "Load more" row:
the query said `hasMore`; pressing it re-sends the server's `compiledRequest` with one more page as
the limit, and refreshes keep that limit),
`db-new-tab` (focused new database page), `sidebar-dnd` (isolated sidebar fixture for drag & drop;
`app/scripts/sidebar-dnd-nest.json` nests a page with hover-expand, marks `drag` / `expanded` /
`dropped`; `sidebar-dnd-favorite.json` reorders Favorites; wire shapes in
[docs/sidebar-dnd.md](docs/sidebar-dnd.md)). Scripts in `app/scripts/db-*.json` run with
`--scene db --script <file>`: `db-new` / `db-title-focus` (New opens the page in a tab with
its title focused), `db-inline` (the "New page" row does the same), `db-open-page` (a click
anywhere on a row title opens the page; titles are not edited inline), `db-delete-undo`
and `db-value-*` (cell editors). Add `--tree /tmp/out.json` for the element tree.
Every database view type has scenes from a real Notion database (`app/src/db/fixtures/`, ids
anonymised, today pinned to 2026-12-15): `dbv-<view>` full page and `dbv-inline-<view>` inside a page, for
`board`, `board-priority`, `table`, `table-grouped`, `gallery`, `list`, `calendar`, `timeline`, `chart`,
`feed`, `map`, `form` and `dashboard` (`app/src/db/views_scene.rs`). Each view lives in its own module
under `app/src/db/` and draws inside the shared frame from `app/src/db/chrome.rs`; query answers of all
reducer types are read by `app/src/db/results.rs`.
The `blocks` scene shows every editor block type (callouts, quotes, code, lists, equation,
bookmark, toggles, synced blocks); `app/scripts/blocks-code.json` (code: typing, Tab, language
picker) and `blocks-equation.json` (equation editing, slash menu) drive it, e.g.
`--scene blocks --script app/scripts/blocks-code.json --at mark:menu`; `blocks-paste.json` pastes
Rotion's own block payload and Notion's clipboard HTML into new lines (marks `rotion`, `notion`, `undo`);
it taps blocks far down the page, so run it with `--size 1280x1800 --scale 1`).

Table of contents (`table_of_contents` block, `render/toc_view.rs`, and the page's floating
minimal outline, `render/toc_float.rs`): the block lists every heading in document order,
including headings inside columns and closed toggles, indented relative to the shallowest
heading present, with hover rows and Notion's faint underline (empty pages show the muted
hint). Clicking an entry scrolls the heading near the top and opens its closed toggles without
moving the caret. The slash command `Table of contents` replaces an empty block with
`format.block_color = "gray"`. The floating outline (page setting
`format.page_floating_table_of_contents`, missing = shown, `{"state":"off"}` hides it) draws
the right-edge dashes for pages with at least two headings when the viewport is wide enough;
the current section is dark, hovering opens the heading card, and clicking an entry scrolls.
Scene `toc` with `app/scripts/toc.json` (marks `hover`, `scrolled`); tests:
`cargo test -p notion-editor toc`.

Columns (`column_list` / `column`): the `columns` scene shows a two-column layout and a
three-column layout with 0.5/0.25/0.25 ratios. Columns render side by side (46 pt gap, widths from
`format.column_ratio`, missing ratios share equally, 12 pt top/bottom padding, top aligned) and
rows inside a column wrap to the column's width; containers (callouts, lists, tables, media) work
nested. Enter, typing and paste stay inside the column; deleting or moving away a column's last
block removes the column and redistributes ratios, and the last remaining column unwraps its
blocks in the `column_list`'s place (all undoable). The slash menu offers "2 columns" …
"5 columns" (`actions::create_columns`), and dragging the thin handle in a gap resizes the two
neighbouring columns (`actions::resize_columns`, one undoable transaction). Tests:
`cargo test -p notion-model columns`, `cargo test -p notion-editor columns`.
Copy writes markdown (plain text), Notion-style HTML and, in a `data-rotion-blocks` attribute of that
HTML, the block tree (types, checked, language, colours, icons, children); paste reads that, then
other HTML, then markdown (`crates/notion-editor/src/input/clipboard*`; tests:
`cargo test -p notion-editor clipboard`). Block editing tests:
`~/.cargo/bin/cargo test -p notion-editor blocks`. Triple-click selects the whole block (typing
replaces it); double-click drag extends the selection by words, triple-click drag by blocks: `cargo test -p notion-editor word_drag`, visual proof in
`crates/notion-editor/examples/scripts/word-drag.md`.

Page icons work like Notion's (`crates/notion-editor/src/icon.rs`, `render/icon_view.rs`): the icon
sits 78 pt above the title; without one, hovering the header shows "Add icon", which sets a random
emoji. Clicking the icon opens the picker (Emoji tab with filter, Recent, categories and Random;
Icons tab with Notion's built-in icons in its ten colours; Link tab for an image URL; Remove).
The Icons tab knows only the names (`src/notion_icons.rs`, generated by
`crates/notion-editor/scripts/gen-notion-icons.py`, which checks each against www.notion.so); the
drawings load from notion.so through the icon cache and are not in the repo. Scene
`page-icon-notion` shows them offline with `ROTION_ICON_FIXTURES=<folder of <name>_<color>.svg>`. Edits are undoable (`notion_model::actions::set_page_icon`).
Image icons come from the app's icon cache through `EditorHooks::icon` (decoded at 24 or 80 pt).
Scene `page-icon-image` shows an image icon offline; tests: `cargo test -p notion-editor icon`.

The slash menu offers `/image`, `/file`, `/video` and `/audio`: each creates an empty media
block with a clickable native file picker and an in-place drop target. Image, video and audio
blocks accept only their kind; file blocks keep their file type even when uploading an image or
PDF. Drops and pastes pick the block kind from the extension (MP4/MOV/M4V/WebM/MKV video blocks,
MP3/M4A/WAV/AAC/OGG/FLAC audio blocks, PDFs as `pdf` blocks, office/text/archive files as `file`).
Rune's `native-file-dialog` feature must stay enabled in the workspace dependency:
headless scripted file-picker tests also pass without the native dialog backend.
Local images, PDFs and other files can be dropped onto a block (insert after it) or
the page background (append); multiple files keep their order. Files copied in Finder
can also be pasted into the focused editor. The editor creates undoable pending embeds;
`app/src/uploads.rs` uploads on worker threads through `getUploadSpaceFileUrl` and the
presigned POST or PUT (including upload-specific headers), then finalises each block
with its attachment URL and file id.
Failed uploads show a message in the block; drop the file again to retry.
Folders and files over 512 MB are rejected; Notion's plan limits still apply.
Upload completion ignores deleted blocks and results from a previous session/workspace.
Tests: `cargo test -p notion-editor uploads`.

Image blocks (`app/src/image_blocks.rs`, drawn by `crates/notion-editor/src/render/image_view.rs`
through `EditorHooks::image`) show at Notion's size (`block_width`, `block_aspect_ratio`,
`block_full_width`, `block_page_width`, alignment) with their caption. A top-level image with a
`block_width` wider than the text column is drawn at that width, centred on the column and
overflowing both margins, clamped only to the editor frame (viewport minus 8 pt per side);
`block_full_width` spans the whole editor viewport edge to edge, and `block_page_width` (without
a `block_width`) is the text column. Left/right alignment only applies while the image is
narrower than the column; images inside columns, callouts, quotes, toggles, lists and synced
blocks clamp to their own available width. The host decodes for the drawn width (capped at
4096 px longest side at 2×). The disk cache is keyed `img-<block>@<hash>` of what
names the file without its signature (`attachment:<file id>`, a Notion file URL without its
query, else the URL); a new file in the block replaces the old one on disk
(`StoreHandle::image_replace`). A click shows the picture large over the window (Esc or a click
closes). On hover, handles on its left and right edges resize it (a centred or wide image grows
on both sides by twice the drag, clamped to the frame; reaching the frame edge snaps to full
width; `actions::set_image_width` / `set_image_full_width`, both Notion's
`BlockResizer.handleDragEnd` shape with `block_height: null`). A "Caption" button on hover (and a click on
the caption) opens a field under the picture: Enter or leaving it saves (`properties.caption`,
`actions::set_image_caption`; empty removes it), Esc cancels. Scenes `images`, `images-wide` and
`image-viewer`; scripts `app/scripts/image-viewer.json`
(marks `open`, `closed`, `small`, `end`), `app/scripts/image-resize.json` (marks `hover`, `dragging`,
`resized`), `app/scripts/image-resize-wide.json` (marks `dragging`, `resized`, `full`),
`app/scripts/image-caption.json` (marks `editing`, `saved`, `hover`, `empty`, `added`).
Page covers ("hero images", `format.page_cover` / `format.page_cover_position`) are drawn by
`crates/notion-editor/src/render/cover_view.rs` at the very top of the page, edge to edge, 30% of the
editor viewport tall (at least 120 pt) with `object-fit: cover` and the vertical crop `(1 − position)`
(missing position = 60% from the top). The 78 pt icon overlaps the cover's bottom edge by 41 pt; without an
icon the title sits 40 pt below it. Hovering the cover shows "Change cover" | "Reposition" at its top right
(hidden when read-only); hovering a header without a cover shows "Add cover" next to "Add icon" and sets a
random gallery cover. The picker has Gallery (Notion's sections with thumbnails), Upload (native image picker
or drop, stored as `attachment:<uuid>:<name>` with position 0.5), Link and Remove. Reposition drags the
picture vertically (proportional to the overflow) until Save writes `page_cover_position` or Cancel/Esc
restores it. Pictures and gallery thumbnails come from the host through `EditorHooks::cover`
(`app/src/covers.rs`, disk cache key `cover-<owner>@<hash>`, covers decoded at the drawn width up to 2880 px); model actions live in `actions::set_page_cover`, `set_page_cover_position`,
`set_uploaded_cover` and are undoable. Scenes `cover`, `cover-hover`, `cover-picker`,
`cover-reposition` and `cover-add` (offline generated gradients); script `app/scripts/cover-hover.json`
(marks `hover`, `control`, `picker`, `closed`) and `app/scripts/cover-reposition.json` (marks `dragging`,
`dragged`, `saved`); tests: `cargo test -p notion-editor cover`, `cargo test -p notion-model cover`,
`cargo test -p rotion covers`.

PDF, file, video and audio blocks (`crates/notion-editor/src/render/file_view.rs`, host side
`app/src/file_blocks.rs` through `EditorHooks::file`) draw like Notion's media cards:
`pdf` and `file` blocks are a card as wide as the text column with 6 pt corners: a line with a
type icon (file-text, presentation, sheet, file-video, file-audio, file-archive, image), the name
and the size (`properties.size`). A PDF shows the top of its first page above the line (at most
240 pt tall), drawn by CoreGraphics (`app/src/preview.rs`, 1440 px wide, at most 1.6 × as tall)
and cached as PNG `pdfpage-<block>@<file id hash>`. Other previewable file types
(pptx/key, docx/pages/rtf, xlsx/csv, txt/md, images, html, …) show the same frame from a macOS
Quick Look thumbnail (`QLThumbnailGenerator`, type .thumbnail only, never the generic icon),
cached as `filepreview-<block>@<file id hash>`; archives and unknown types show the plain line.
Previews pass through the image pipeline (`EditorHooks::image`) and download the file for a
preview only up to 40 MB. `video` blocks show a 16:9 frame as wide as the text column (or
`block_width` when smaller) with `format.video_thumbnail` (or a Quick Look frame of the video
when missing), a centred play glyph and the name/size line; `audio` blocks are a 52 pt rounded
card with a play icon, name and size. Finalised uploads write Notion's formats (PDF/video
708 × 320, audio full column). A click (`EditorEffect::OpenFile`) downloads the file once (signed
like pictures, cookies only for Notion hosts, at most 512 MB) into the store's file cache keyed
`file-<block>@<file id hash>`, copies it under its own name to `$TMPDIR/rotion-files/` and shows
it in Quick Look (`app/src/quick_look.rs`: the shared `QLPreviewPanel` gets its data source
directly; a winit window offers no controller, and without a data source the panel shows "No items
selected"); videos and audio play there. While it downloads a spinner replaces the icon and a thin
bar fills along the bottom. Logout closes the panel and deletes the copies. Scene `files`;
script `app/scripts/file-blocks.json` (marks `hover`, `clicked`: offline the click ends in a
"Couldn't open" toast). Real Quick Look previews can be checked with the ignored test
`quick_look_real_files` (`ROTION_PREVIEW_FIXTURES`, `ROTION_PREVIEW_OUT`).

Full-width pages (`format.page_full_width`; `notion_editor::page_content_width(records, page_id, viewport_width)` /
`Editor::content_max_width(records)`): a normal page keeps Notion's 708 pt text column
(`EditorMetrics::CONTENT_MAX_WIDTH`) plus 96 pt side padding; a full-width page uses the whole editor
width minus 96 pt on each side with no maximum, and its title, properties, blocks, tables, images and
inline databases all follow it live when the format changes (from the toggle or a sync). The page
header's ••• menu (`page-more`) has a flat Appearance & layout section for the open, editable page:
Full width (`actions::set_page_full_width`) and Table of contents (`actions::set_page_floating_toc`,
writing `page_floating_table_of_contents.state` `minimal`/`off`; missing counts as on) with
macOS-like switches (`widgets::switch`, 28×16 pt, 0.15 s ease) that toggle in place without closing
the menu; both commit through the write queue as `update format` with userAction
`actionRegistry.createToggleAction` and are undoable in the model. Database row pages and second
windows use the same editor and menu. Scenes `full-width` and `page-menu` (`app/src/page_scene.rs`);
`app/scripts/page-menu.json` on `--scene page-menu` (marks `menu`, `full-width`, `toc-off`); tests `cargo test -p notion-model page`
and `cargo test -p notion-editor page_width`.

Simple tables edit like Confluence (`crates/notion-editor/src/table.rs`, `render/table_view.rs`):
while a table is hovered or edited, a rail runs above the columns and left of the rows, with a
corner square for the whole table. A rail segment selects its column/row and opens its menu
(insert, move, duplicate, sort, header, clear, delete); dragging it moves the column/row. Dots
between segments grow into a "+" that previews a blue line where the new row/column goes.
Hovering a destructive item tints what it removes. Cells select by drag, shift-click, ⇧+arrows
and ⌘A (twice: the whole table); ⌫ clears a selection, right-click opens the cell menu.
Keys: ⌥⌘+arrows insert, ⇧⌘+arrows move, Tab/Enter past the end add a row, Esc leaves the table
and Enter goes back in. New tables get a header row; while editing, a floating box above the
table toggles header row and header column. With a header row a table looks like a database:
the header (database header font, muted) in a rounded tinted frame, the body rows in a rounded
card inside it. A table is never narrower than the text column: narrower stored widths stretch
in proportion, and one at most 5% wider shrinks to fit. A wider table keeps its widths and scrolls sideways under a
scroll bar (`rune-kit`). A new column takes an even share without growing the
total, and dragging a column border trades width with the neighbour. Scenes `table`, `table-no-header`,
`table-wide` and `table-mixed` of `cargo run -p notion-editor --example demo` with `examples/scripts/table-*.json`
(`hover`: insertion previews, `rail`: column menu and delete preview, `select`: drag selection
and row drag, `corner`: table menu); tests: `cargo test -p notion-editor table`.

Error reports (`app/src/activity.rs`, `app/src/report.rs`): the app keeps the last 10 user
actions in memory (opened page/database, tab and window actions, shortcuts, toggles, clicks into text and editing keys (Backspace, Delete,
Enter, Tab, ⌘ chords) with block kind and caret offset (`Editor::drain_activity`; typed characters
never), and every saved
change in words from its operations: deleted/added/restored/moved/turned-into blocks and pages,
text edits, formatting, property and Favorites changes, undo, each followed by Notion's `userAction`
(`activity::describe`); repeats count up as "×3"), never page content: records appear only as
the last 8 characters of their id. An error toast (`AppState::error`, 10 s) has a "Report" button
that opens a prefilled GitHub issue (`issues/new?labels=bug&title=…&body=…`): title "Area: message",
the error, the steps with their time before the error, Rotion/macOS version. Nothing is sent by the
app; the user reviews the issue in the browser. A panic writes `last-crash.json` to the data dir and
the next launch shows "Rotion quit unexpectedly last time" with the same button (not in `--scene`
runs). Notes and confirmations ("Link copied", "Back online") stay plain toasts via `AppState::toast`.
Tests: `cargo test -p rotion activity`, `cargo test -p rotion report`.

Each workspace keeps its own tab strip (pages, history, pins, scroll): switching workspaces
parks the current strip and brings back the other's, so no page of one workspace stays open in
another. All strips are stored in one kv value (`tabs_by_space`), read by the startup worker;
the last workspace is restored at launch (`AppState::adopt_space_tabs`; test:
`cargo test -p rotion switching_workspaces`).

⌘⇧T (File › Reopen Closed Tab) reopens the most recently closed tab in its old slot, with its
history, scroll and pin; up to 25 closed tabs per workspace, not kept across launches or
workspace switches (`Tabs::reopen_closed`; test: `cargo test -p rotion reopen`).

Tabs drag as in Chrome (`app/src/titlebar.rs`, `app/src/windows.rs`, modelled on Chromium's
`TabDragController`). Pressing a tab selects it. In its strip the dragged tab sticks to the pointer
(`El::offset` with an instant curve, `raise`, an opaque background) and the others slide aside on
a spring (the drag handler commits `tx.animated()`); it lands where its middle passed theirs and
slides into place (slots are keyed by tab id). When the pointer leaves the strip (15 pt of vertical
magnetism) the tab detaches: it leaves the strip at once (the others close up) and a window the
size of this one opens under the pointer with it and follows (`Drag::screen_point`,
`WindowHandle::set_position`); a second window's only tab drags its own window instead. Over the
strip of another window (the topmost of ours under the pointer, by
`NSWindow::windowNumbersWithOptions`, never the dragged one) the tab attaches there: the dragged
window hides, that window comes to the front, and the tab shows in its strip while its tabs make
room; leaving detaches again, and the own strip takes it back the same way. Released attached, it
lands in that strip (an opened window closes); released detached, the window stays and gets focus.
Hovering a window (not its strip) for 750 ms while dragging brings it to the front. Escape puts
everything back. Nothing takes focus during the drag (the window holding the pointer would cancel
it): windows open inactive (`open_inactive`), hide by turning transparent (`setAlphaValue`) and
come forward with `orderFront`. The strip's layout (list origin, tab lefts and widths) is cached in
`AppState::tab_geo` by the view for these computations.

Second windows can be as many as wanted. Each is reduced: its tabs with "+", back/forward, and
at the right end "Main window", which moves its tabs back and closes it; no sidebar, no update
button, no dialogs. Also the tab menu ("Move to new window", "Move to main window") and ⇧⌘N
(File › Move Tab to New Window; in a second window: back to the main window). A second window's
last tab closing or leaving closes it, closing it sends its tabs back to the main strip, and
closing the main window quits. Every window runs an `AppState`; the shared part (records, store,
sync, caches, workspace…) moves into the window whose turn it is through Rune's `turn_scope`
(`windows::enter_turn` / `leave_turn`, swapping the fields listed in `swap_shared`), so one
copy exists. Only the main window drains the workers; a turn that changed
`RecordMap::revision` or the toggles marks every other window dirty (its editor drops stale
layouts) and wakes it, and the open-page poll covers the second windows' pages too. Their tabs
are saved with the main strip (they come back there after a relaunch); a workspace switch sends
them back to their workspace's strip. Scenes `second-window`, `second-window-menu`; tests:
`cargo test -p rotion windows`, `cargo test -p rotion moved`, `cargo test -p rotion reorder`.

⌘F (Edit › Find…) opens a find bar over the page's top right corner, as in a browser
(`app/src/page_find.rs`): matches are case-insensitive unless "Aa" is on, counted as "3 of 12"
and painted as text highlights (all yellow, the current one orange). ↩ / ⇧↩, ↑ / ↓ and ⌘G / ⇧⌘G
step through them, wrapping. The search covers the title, every text block, page links, code and
simple-table cells, including the text inside closed toggles: reaching a match there opens its
toggles. The current match is scrolled to the middle when it is not well in view (the
`find-current` highlight key, `Tx::scroll_center_in`). Escape closes the bar and leaves the
match selected; text selected in one block becomes the query. The editor owns matching and
painting (`crates/notion-editor/src/render/find.rs`, refreshed when the page changes); inline
databases are not searched. Script: `--scene showcase-toggle --script app/scripts/page-find.json`
(marks `typed`, `next`, `toggle`, `none`, `closed`); test: `cargo test -p rotion find_on_page`.

Dragging a block by its ⋮⋮ handle picks the drop position by the pointer's height only, as in
Notion: the blue line follows also when the pointer moves up the margin beside the blocks or
right of the text (`drag_probe_x` in `crates/notion-editor/src/render/gutter_view.rs`; test:
`cargo test -p notion-editor gutter_drag`). Over the column, a pointer right of a block's text
start nests the dragged block as its first child (text, lists, to-dos, toggles, toggle
headings, callouts, quotes, also rows nested inside them, and an empty toggle's hint); below
the first line of a callout or quote with children the drop stays in its box. The drop line
starts at the target's indent (`cargo test -p notion-editor gutter_drag`).

Callouts: a click on the icon opens the icon picker (change, Remove; `icon_view::callout_icon`).
The gutter buttons of lines inside a callout sit left of the box (`Row::callout_inset`), clear
of the icon. In a callout v2 the first line's handle belongs to the callout (`Row::handle_for`):
it drags the whole callout and its menu deletes, duplicates or recolours it
(`cargo test -p notion-editor callout`). Deleting all lines of a callout v2 deletes the callout
too (`actions::delete_blocks`); a callout v2 that is already empty shows as a row of its own.

Unit tests (sidebar tree, tab history, fuzzy matcher, write-queue state machine,
record merging, database cells/sort):

```sh
~/.cargo/bin/cargo test -p rotion
```

## Bundling

```sh
scripts/mac-app          # release build + ad-hoc signed ~/Applications/Rotion.app
```

Installs `Rotion.app` (bundle id `com.wanner.rotion`) via Rune's installer,
ad-hoc signed, without hardened runtime or notarization.

## Releases & over-the-air updates

```sh
scripts/release 0.2.0    # bump version, export Rune patches, commit, tag v0.2.0, push
```

The tag starts `.github/workflows/release.yml` on GitHub: it rebuilds `vendor/rune` from
the public Rune commit in `vendor/rune-patches/BASE` plus the patches there, builds
`Rotion.app`, signs it with the Developer ID certificate (hardened runtime), has Apple
notarize it and staples the ticket, packs the update zip and the disk image
(`scripts/bundle-app`, a Finder window with the app, an Applications link and the background
from `app/examples/dmg-background.rs`, notarized too), writes a `latest.json` signed with the
Ed25519 release key and publishes the GitHub release with the DMG, the zip and the manifest.
Secrets: `NOTION_UPDATE_SIGNING_KEY`, `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`,
`NOTARY_KEY_P8`, `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID` (local copies in
`~/.config/notion-rune/`).

The workflow runs on a self-hosted runner on Jonas's Mac (labels `self-hosted, macOS, ARM64,
rotion-release`; installed in `~/actions-runner` as a launchd service, `./svc.sh status|start|stop`),
because GitHub's hosted macOS arm64 runners were often unavailable. The Mac has to be awake and
logged in for a release to build. The release notes list the commits since the last published
release, so they include tags whose release failed.

Started outside the Applications folders (from the disk image, Downloads), the app offers to
move itself there (`app/src/move_prompt.rs`, `notion_update::move_app`): it copies itself to
`/Applications` (asking for an administrator password if needed), trashes the original or
ejects the disk image, and restarts from there. "Don't ask again" sets
`defaults write com.wanner.rotion MoveToApplicationsSuppressed -bool true`.
A Developer ID signed app only installs updates signed by the same team and accepted by
Gatekeeper.

Installed apps (`crates/notion-update`, `app/src/updater.rs`, after opencode-rune's updater)
read `releases/latest/download/latest.json` 10 s after launch and every two hours, check
the signature against the public key compiled in, download and verify the zip (size,
SHA-256, bundle id, version, code signature) in the background, then show the **Update**
button (solid white on dark, near-black on light, a soft neutral glow and a sweeping shine; scene `update-ready`) at the titlebar's right edge:
a click restarts into the new version, and quitting installs it too. **Rotion › Check for Updates…**
checks at once. Versions with a pre-release part (`0.2.0-beta.1`) become GitHub
pre-releases, which apps ignore.

- `vendor/rune` has local commits CI can't fetch: `scripts/release` refreshes
  `vendor/rune-patches` (`scripts/rune-vendor export`; `check` tells if it's stale).
- The release key's secret half lives in `~/.config/notion-rune/update-signing-key` and
  the GitHub secret; without it no update can be published. A new key
  (`cargo run -p notion-update --bin notion-release -- keygen`) only reaches apps built
  with its public key.
- Test locally: `NOTION_RUNE_UPDATE_FEED=http://127.0.0.1:8000/latest.json` and
  `NOTION_RUNE_UPDATE_INITIAL_DELAY_MS=1000`; `NOTION_RUNE_DISABLE_UPDATES=1` turns it off.
- A bare `cargo run` binary never updates; neither does an app outside a writable folder
  (it offers the release page instead).

## Shortcuts

| Keys | Action |
|---|---|
| ⌘P | Quick find (local fuzzy + Notion search) |
| ⌘T / ⌘W | New tab (opens quick find) / close tab |
| ⌘N | New subpage of the open page |
| ⌘[ / ⌘] | Back / forward in the tab's history |
| ⌘-click | Open a sidebar row in a new tab |
| ⌘Enter | Open the highlighted quick-find hit in a new tab |
| Drag a sidebar row | Reorder or nest pages (hover a closed row to expand it; Esc cancels; ⌘Z or the toast undoes) |

The page header has **Open in Notion** and a Favorites star; the sidebar row menu and the
database row menu offer "Add to / Remove from Favorites" too.

## Sync & writes in one paragraph

Reads go through a worker pool (`sync/mod.rs`); the open page is polled every ~5 s
and on app focus via `syncRecordValuesSpaceInitial`. Writes are applied locally
first, made durable in the store's write queue (pump thread), then batched to the
server (~750 ms typing, immediate structural). Acks remove queue rows; failures
resync the touched records, and a state machine drives offline retries
("Offline — n changes pending"), re-login (queue kept) and the read-only kill
switch after repeated unknown failures. Tabs, history and scroll positions
persist in the store's kv table and come back on launch.

## Editor integration

The page content area is owned by the `notion-editor` crate via
[docs/editor-contract.md](docs/editor-contract.md); the app mounts `Editor::view`
through `app/src/page_host.rs` and drains `EditorEffect`s in its poll. If the
editor crate is ever unavailable, `page_host.rs` has a read-only fallback
renderer behind a one-line switch (`const EDITOR`).

## Not implemented (V1)

WebSocket realtime (P3), image upload (P3), shared sidebar section,
board/calendar/gallery database views (shown as tables), editing DB properties,
comments, spellcheck. The app sends no telemetry, presence or page-visit signals.

## Caution

Rotion uses Notion's internal, undocumented web API for personal use.
Expect breakage when Notion changes its API (the write path has a kill switch
that turns the app read-only and says so).
## Website

The landing page at [rotion.wanner.work](https://rotion.wanner.work) lives in
`website/` (Vite, React, Tailwind; see [website/README.md](website/README.md) and the
design brief in [website/DESIGN.md](website/DESIGN.md)). Vercel builds it from `main`
(project `wanner-work/rotion`, Root Directory `website`) whenever `website/` or
`Cargo.toml` changes.

```sh
scripts/benchmark          # measure Notion vs Rotion → website/src/data/benchmark.json
scripts/website-screens    # app screenshots from the showcase scenes → website/public/screens
cd website && pnpm images  # social image (public/og.png) and docs/assets/readme.png
```

`scripts/benchmark` launches and quits both apps several times (quit them first and keep
your hands off while it runs). The `showcase` and `showcase-db` scenes
(`app/src/showcase_scene.rs`) are a made-up workspace, so no real data ends up on the site.
