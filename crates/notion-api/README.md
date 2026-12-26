# notion-api

Blocking Rust client for Notion's **internal web API** (`https://app.notion.com/api/v3/`),
as observed in `fixtures/notion-capture/`. Implements spec sections 3.3 (Auth + Header +
Endpoints), 3.5 (operation: 429, session renewal, kill switch, client version) and 4
(workspaces).

The crate is deliberately **model-free**: every endpoint returns
`serde_json::Value` and records stay in the doubly-nested `value.value` shape
Notion sends. Merging into a record store is `notion-model`'s job (this crate
must not depend on it).

## Layout

| Module | What it does |
|---|---|
| `session` | `Session { token_v2, user_id, expires_at, notion_users?, device_id?, file_token? }`, cookie header building |
| `keychain` | `save_session` / `load_session` / `delete_session` -- one JSON blob in a single macOS Keychain item (service `com.wanner.rotion`) |
| `transport` | `HttpRequest`/`HttpResponse`/`Transport` trait + `UreqTransport` (ureq 3, statuses passed through) + the S3 multipart encoder |
| `client` | `Client` with the exact browser header set, 429/Retry-After handling, 401/403 -> `Unauthorized`, `Set-Cookie` token renewal capture, read-only kill switch, `parse_retry_after` |
| `bodies` | Request body builders, transcribed 1:1 from the captures |
| `endpoints` | Endpoint methods on `Client` (reads, writes, fanout following, page chunks, search, queryCollection, uploads) |
| `fetch_version` | `fetch_client_version()`: GET app.notion.com, extract `clientVersion`, fall back to the pinned constant |
| `worker` | `ApiWorker`: fixed thread pool, jobs are closures, results come back on a crossbeam channel with a job id |
| `write_sender` | `WriteSender`: the ~750 ms write batching loop with immediate structural flush and a `WriteAck` callback |
| `auth::login` | macOS-only native login: `NSWindow` + `WKWebView` on `/login`, cookie-store polling, `Session` completion |

## Quick start

```rust
use notion_api::{Client, Session, ApiWorker, keychain};
use std::sync::Arc;

// On a worker thread (blocking!): read the session, fetch the version.
let session = keychain::load_session()?.expect("login first");
let version = notion_api::fetch_version::fetch_client_version();
let client = Arc::new(Client::new(session, version));
client.set_space_id(Some(space_id));

// Never block the UI thread: submit jobs, poll results from the tick.
let worker = ApiWorker::new(client.clone(), 4);
let id = worker.submit(Box::new(|c| c.get_spaces_initial()));
let results = worker.results(); // crossbeam Receiver, try_recv() in the tick

// Batched writes: one transaction per keystroke, ~750 ms batches,
// structural actions flush immediately.
let sender = notion_api::WriteSender::new(client.clone(), ack_callback);
sender.queue(typing_txn);            // batched
sender.queue_structural(enter_txn);  // sent now
sender.flush();
```

## Login window (macOS)

```rust
// Main thread only; the app runs inside Rune/winit's NSApplication.
notion_api::auth::login::open_login_window(Box::new(|result| {
    match result {
        Ok(session) => notion_api::keychain::save_session(&session).unwrap(),
        Err(e) => { /* canceled or failed */ }
    }
}));
```

Opens a native window with a WKWebView on `https://app.notion.com/login`
(persistent default `WKWebsiteDataStore`, Safari-like user agent so Google/SSO
work as well as possible; a `WKUIDelegate` opens `window.open` sign-in popups,
e.g. Microsoft or Apple, in their own window). An `NSTimer` polls `WKHTTPCookieStore::getAllCookies`
every 500 ms; once `token_v2` and `notion_user_id` exist for a notion.com
domain the window closes and the callback gets the `Session` with the cookie
expiry date. Closing the window first yields `LoginError::Canceled`.

Try it headlessly impossible, but it compiles and runs as an example:

```
cargo run -p notion-api --example login
```

The example prints only whether a token was obtained (never the token).

## Headers (spec 3.3, capture 21-headers-and-delete.json)

Every API call sends exactly: `content-type: application/json`, `cookie`
(`token_v2` + `notion_user_id` + optional extras), `notion-client-version`,
`notion-audit-log-platform: web`, `x-notion-active-user-header`,
`x-notion-space-id`, `x-notion-cell-hint` (space id; source header says
`space-id-mapping`), `origin: https://app.notion.com` and a Chrome/macOS
`user-agent`. Fanout calls additionally carry the response-provided
`x-notion-cell`.

## Behavior details

- **429 + Retry-After**: bounded retries (3) with the header value, exponential
  backoff otherwise, sleeps capped at 5 s; exhausted -> `Error::RateLimited`.
- **401/403** -> `Error::Unauthorized` (reopen login, keep the write queue).
- **Set-Cookie token_v2 renewals** are captured and applied to the running
  session and exposed via `client.renewed_token_v2()` for persistence.
- **Kill switch**: `client.set_read_only(true)` (or an `Arc<AtomicBool>` from
  `read_only_flag()`) makes `saveTransactionsFanout`, `saveTransactionsMain`
  and `setBookmarkMetadata` return `Error::ReadOnly` without a request.
- **fanoutData**: `sync_record_values_space_initial` follows every
  `fanoutData` entry via `syncRecordValuesSpaceFanout` with its
  `x-notion-cell` header and merges the recordMaps.
- **Page chunks**: `load_all_page_chunks` pages through
  `loadCachedPageChunkV2` (cursors array) and falls back to `loadPageChunk`
  (cursor + chunkNumber) when the v2 endpoint fails at the transport level.
- **Uploads**: `get_upload_space_file_url` -> S3 presigned POST (multipart,
  fields first, file last, no cookies sent to S3).

## Tests

`cargo test -p notion-api` -- 58 tests, all offline through a scripted
`FakeTransport`: header building, Retry-After parsing, fanout following,
body shapes vs the fixtures (G-search, 18a-mention, C-inline-database,
D-upload, I-bookmark, A-page-load), page-chunk fallback, batching windows,
kill switch, worker pool, version extraction. The keychain functions are not
exercised by tests (they touch the real user keychain); the session JSON they
store is covered by `session_tests`.
