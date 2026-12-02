# Development

Everything technical about Notion (Rune). For what it is and where to get it, see
the [README](README.md).

## Overview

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

## Releases & over-the-air updates

```sh
scripts/release 0.2.0    # bump version, export Rune patches, commit, tag v0.2.0, push
```

The tag starts `.github/workflows/release.yml` on GitHub: it rebuilds `vendor/rune` from
the public Rune commit in `vendor/rune-patches/BASE` plus the patches there, builds
`Notion (Rune).app`, signs it with the Developer ID certificate (hardened runtime), has Apple
notarize it and staples the ticket, packs the update zip and the disk image
(`scripts/bundle-app`, a Finder window with the app, an Applications link and the background
from `app/examples/dmg-background.rs`, notarized too), writes a `latest.json` signed with the
Ed25519 release key and publishes the GitHub release with the DMG, the zip and the manifest.
Secrets: `NOTION_UPDATE_SIGNING_KEY`, `MACOS_CERT_P12`, `MACOS_CERT_PASSWORD`,
`NOTARY_KEY_P8`, `NOTARY_KEY_ID`, `NOTARY_ISSUER_ID` (local copies in
`~/.config/notion-rune/`).

Started outside the Applications folders (from the disk image, Downloads), the app offers to
move itself there (`app/src/move_prompt.rs`, `notion_update::move_app`): it copies itself to
`/Applications` (asking for an administrator password if needed), trashes the original or
ejects the disk image, and restarts from there. "Don't ask again" sets
`defaults write com.wanner.notionrune MoveToApplicationsSuppressed -bool true`.
A Developer ID signed app only installs updates signed by the same team and accepted by
Gatekeeper.

Installed apps (`crates/notion-update`, `app/src/updater.rs`, after opencode-rune's updater)
read `releases/latest/download/latest.json` 10 s after launch and every two hours, check
the signature against the public key compiled in, download and verify the zip (size,
SHA-256, bundle id, version, code signature) in the background, then show **Restart to
update** in the titlebar; quitting installs it too. **Notion (Rune) › Check for Updates…**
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
## Website

The landing page at [notion-rune.wanner.work](https://notion-rune.wanner.work) lives in
`website/` (Vite, React, Tailwind; see [website/README.md](website/README.md) and the
design brief in [website/DESIGN.md](website/DESIGN.md)). Vercel builds it from `main`
(project `wanner-work/notion-rune`, Root Directory `website`) whenever `website/` or
`Cargo.toml` changes.

```sh
scripts/benchmark          # measure Notion vs Notion (Rune) → website/src/data/benchmark.json
scripts/website-screens    # app screenshots from the showcase scenes → website/public/screens
cd website && pnpm images  # social image (public/og.png) and docs/assets/readme.png
```

`scripts/benchmark` launches and quits both apps several times (quit them first and keep
your hands off while it runs). The `showcase` and `showcase-db` scenes
(`app/src/showcase_scene.rs`) are a made-up workspace, so no real data ends up on the site.
