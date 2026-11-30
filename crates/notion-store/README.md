# notion-store

Local persistent storage for Notion Rune: one SQLite database per user (notion.sqlite, WAL mode,
synchronous = NORMAL) holding the Notion record map, the durable write queue, small UI state,
per-user toggle state, and an on-disk image cache with LRU eviction.

## Layout

    data_dir()                       # ~/Library/Application Support/com.wanner.notionrune
    └── users/<user_id>/
        ├── notion.sqlite
        └── images/                  # cached image files

## Tables

| table         | key              | columns                                                        |
|---------------|------------------|----------------------------------------------------------------|
| records       | (table_name, id) | table_name, id, space_id, version, value_json, updated_at      |
| write_queue   | seq              | seq, tx_json, created_at, attempts, last_error, state          |
| kv            | key              | key, value_json                                                |
| toggle_state  | block_id         | block_id, open                                                 |
| image_cache   | key              | key, path, bytes, last_access                                  |

## Threading

- A dedicated writer thread owns the read-write connection. StoreHandle (cloneable, Send) sends
  commands over a channel; writes are coalesced and committed in batches (every ~200 ms or after
  500 commands).
- Reads run on a separate read connection and block the calling thread, so they are meant to be
  called from worker threads at startup, never from the UI thread.
- enqueue_tx, flush and wipe_all wait on a reply channel; everything else is fire-and-forget.

## Example

    use notion_store::{Store, RecordInput};

    let store = Store::open(notion_store::user_dir("user-1").unwrap())?;
    let handle = store.handle().clone();

    // Load state at startup from a worker thread.
    let records = handle.load_all_records()?;

    // Write (fire-and-forget), then commit.
    handle.put_records(vec![RecordInput::new("block", "abc", 42, r#"{"title":"hi"}"#)]);
    handle.kv_set("active_space", r#""sp-1""#);
    store.flush()?;

## Public API

Writes (fire-and-forget unless noted):

- put_records(Vec<RecordInput>) — coalesced upsert with a version guard (version >= stored).
- enqueue_tx(String) -> Result<i64, Error> — durable append to the write queue; returns the seq.
- ack_tx(i64), fail_tx(i64, String).
- kv_set(key, value_json), kv_delete(key).
- toggle_set(block_id, open).
- image_insert(key, bytes), image_touch(key).
- flush() -> Result<(), Error> — blocking commit (shutdown/tests).
- wipe_all() -> Result<(), Error> — delete everything including image files (logout).

Reads (block the calling thread; use from worker threads at startup):

- load_all_records() -> Result<Vec<RecordRow>, Error>.
- pending_queue() -> Result<Vec<QueueRow>, Error>.
- kv_get(key) -> Result<Option<String>, Error>.
- toggle_all() -> Result<Vec<ToggleEntry>, Error>.
- image_path(key) -> Result<Option<PathBuf>, Error>.

Helpers:

- data_dir() -> Option<PathBuf> — Application Support/com.wanner.notionrune.
- user_dir(user_id) -> Option<PathBuf> — data_dir()/users/<user_id>.
- Store::open(dir), Store::open_with_image_budget(dir, bytes), Store::flush(), Store::wipe_all().
