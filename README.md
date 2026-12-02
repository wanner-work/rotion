# Notion Rune

A native macOS client for Notion, built with [Rune](vendor/rune) (Rust, GPU UI).
The chrome (sidebar, tabs, quick find, databases) follows the dense, keyboard-first
opencode-rune style with Inter; the page area renders with Notion's own metrics.
UI language is English; light and dark follow the system.

This repository is a Cargo workspace; the `app` crate (`notion-rune`) is the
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
~/.cargo/bin/cargo build -p notion-rune          # debug build
~/.cargo/bin/cargo run -p notion-rune            # run the windowed app
```

The first frame renders immediately (splash); the keychain/session load starts
after it, on a worker. Without a stored session you get the onboarding screen:
**Log in with Notion** opens the native WKWebView login window (Google/SSO work
when the site allows them); if your login method is blocked, paste `token_v2` and
`notion_user_id` cookie values from a signed-in browser instead.

## Headless verification

The binary ships Rune's tooling in debug builds:

```sh
./target/debug/notion-rune --list-scenes
./target/debug/notion-rune --scene shell       --snap /tmp/shell.png  --size 1280x800 --scale 2 --theme light
./target/debug/notion-rune --scene db          --snap /tmp/db.png     --size 1280x800 --scale 2 --theme dark
./target/debug/notion-rune --scene quick-find  --snap /tmp/find.png   --size 1280x800
./target/debug/notion-rune --scene onboarding  --snap /tmp/login.png --size 1280x800
```

Scenes: `onboarding`, `shell` (sidebar + tabs + page), `quick-find` (Cmd-P palette),
`db` (database table with view tabs), `db-menu` (row actions),
`db-new-tab` (focused new database page). Scripts in `app/scripts/db-*.json`
exercise the New, inline-title and trash/undo flows with `--scene db --script <file>`. Add `--tree /tmp/out.json` for the element tree.

Unit tests (sidebar tree, tab history, fuzzy matcher, write-queue state machine,
record merging, database cells/sort):

```sh
~/.cargo/bin/cargo test -p notion-rune
```

## Bundling

```sh
scripts/mac-app          # release build + ad-hoc signed ~/Applications/Notion Rune.app
```

Installs `Notion Rune.app` (bundle id `com.wanner.notionrune`) via Rune's installer,
ad-hoc signed, without hardened runtime or notarization.

## Shortcuts

| Keys | Action |
|---|---|
| ⌘P | Quick find (local fuzzy + Notion search) |
| ⌘T / ⌘W | New tab (opens quick find) / close tab |
| ⌘N | New subpage of the open page |
| ⌘[ / ⌘] | Back / forward in the tab's history |
| ⌘-click | Open a sidebar row in a new tab |
| ⌘Enter | Open the highlighted quick-find hit in a new tab |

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

Notion Rune uses Notion's internal, undocumented web API for personal use.
Expect breakage when Notion changes its API (the write path has a kill switch
that turns the app read-only and says so).