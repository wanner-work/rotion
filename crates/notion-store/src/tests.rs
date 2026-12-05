//! Tests for notion-store.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::{RecordInput, Store};

fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "notion-store-{name}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn roundtrip_records_with_version_guard() {
    let dir = temp_dir("records");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    h.put_records(vec![
        RecordInput::new("block", "a", 3, r#"{"title":"v3"}"#).with_space_id("sp"),
        RecordInput::new("block", "b", 1, r#"{"title":"b"}"#),
    ]);
    store.flush().unwrap();

    let rows = h.load_all_records().unwrap();
    assert_eq!(rows.len(), 2);
    let a = rows.iter().find(|r| r.id == "a").unwrap();
    assert_eq!(a.version, 3);
    assert_eq!(a.space_id.as_deref(), Some("sp"));

    // An older version must not overwrite.
    h.put_records(vec![RecordInput::new("block", "a", 2, r#"{"title":"stale"}"#)]);
    // A newer version must overwrite.
    h.put_records(vec![RecordInput::new("block", "a", 4, r#"{"title":"v4"}"#)]);
    store.flush().unwrap();

    let rows = h.load_all_records().unwrap();
    let a = rows.iter().find(|r| r.id == "a").unwrap();
    assert_eq!(a.version, 4);
    assert_eq!(a.value_json, r#"{"title":"v4"}"#);
    cleanup(&dir);
}

#[test]
fn queue_lifecycle() {
    let dir = temp_dir("queue");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    let s1 = h.enqueue_tx(r#"{"a":1}"#.to_string()).unwrap();
    let s2 = h.enqueue_tx(r#"{"a":2}"#.to_string()).unwrap();
    assert_eq!((s1, s2), (1, 2));

    let queue = h.pending_queue().unwrap();
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0].state, "pending");

    h.ack_tx(s1);
    h.fail_tx(s2, "boom");
    store.flush().unwrap();

    let queue = h.pending_queue().unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].seq, s2);
    assert_eq!(queue[0].attempts, 1);
    assert_eq!(queue[0].last_error.as_deref(), Some("boom"));
    assert_eq!(queue[0].state, "failed");

    h.ack_tx(s2);
    store.flush().unwrap();
    assert!(h.pending_queue().unwrap().is_empty());
    cleanup(&dir);
}

#[test]
fn kv_roundtrip() {
    let dir = temp_dir("kv");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    h.kv_set("tabs", r#"["a","b"]"#);
    h.kv_set("active_space", r#""sp-1""#);
    store.flush().unwrap();

    assert_eq!(h.kv_get("tabs").unwrap().as_deref(), Some(r#"["a","b"]"#));
    assert_eq!(h.kv_get("active_space").unwrap().as_deref(), Some(r#""sp-1""#));
    assert_eq!(h.kv_get("missing").unwrap(), None);

    h.kv_delete("tabs");
    store.flush().unwrap();
    assert_eq!(h.kv_get("tabs").unwrap(), None);
    cleanup(&dir);
}

#[test]
fn toggle_roundtrip() {
    let dir = temp_dir("toggle");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    h.toggle_set("b1", true);
    h.toggle_set("b2", false);
    store.flush().unwrap();

    let toggles = h.toggle_all().unwrap();
    assert_eq!(toggles.len(), 2);
    assert!(toggles.iter().any(|t| t.block_id == "b1" && t.open));

    h.toggle_set("b1", false);
    store.flush().unwrap();
    let b1 = h
        .toggle_all()
        .unwrap()
        .into_iter()
        .find(|t| t.block_id == "b1")
        .unwrap();
    assert!(!b1.open);
    cleanup(&dir);
}

#[test]
fn image_lru_eviction() {
    let dir = temp_dir("images");
    // 25-byte budget; each image is 10 bytes, so three fit only after evicting one.
    let store = Store::open_with_image_budget(&dir, 25).unwrap();
    let h = store.handle();
    let img = |b: u8| vec![b; 10];

    h.image_insert("a", img(1));
    store.flush().unwrap();
    std::thread::sleep(Duration::from_millis(5));

    h.image_insert("b", img(2));
    store.flush().unwrap();
    std::thread::sleep(Duration::from_millis(5));

    h.image_insert("c", img(3));
    store.flush().unwrap();
    std::thread::sleep(Duration::from_millis(5));

    // 30 bytes > 25: "a" (oldest) is evicted.
    assert!(h.image_path("a").unwrap().is_none());
    assert!(h.image_path("b").unwrap().is_some());
    assert!(h.image_path("c").unwrap().is_some());

    h.image_touch("b");
    store.flush().unwrap();
    std::thread::sleep(Duration::from_millis(5));

    h.image_insert("d", img(4));
    store.flush().unwrap();

    // "b" was touched most recently, so "c" (now oldest) is evicted.
    assert!(h.image_path("b").unwrap().is_some());
    assert!(h.image_path("c").unwrap().is_none());
    assert!(h.image_path("d").unwrap().is_some());

    // Evicted entries have no file on disk.
    let files: Vec<String> = std::fs::read_dir(dir.join("images"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(!files.iter().any(|f| f.starts_with('a')));
    assert!(!files.iter().any(|f| f.starts_with('c')));
    cleanup(&dir);
}

#[test]
fn wipe_all_clears_everything() {
    let dir = temp_dir("wipe");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    h.put_records(vec![RecordInput::new("block", "a", 1, "{}")]);
    let _ = h.enqueue_tx("{}".to_string()).unwrap();
    h.kv_set("k", "1");
    h.toggle_set("b", true);
    h.image_insert("img", vec![1, 2, 3]);
    store.flush().unwrap();

    store.wipe_all().unwrap();

    assert!(h.load_all_records().unwrap().is_empty());
    assert!(h.pending_queue().unwrap().is_empty());
    assert_eq!(h.kv_get("k").unwrap(), None);
    assert!(h.toggle_all().unwrap().is_empty());
    assert!(h.image_path("img").unwrap().is_none());
    assert_eq!(std::fs::read_dir(dir.join("images")).unwrap().count(), 0);

    // The sequence restarts after a wipe.
    assert_eq!(h.enqueue_tx("{}".to_string()).unwrap(), 1);
    cleanup(&dir);
}

#[test]
fn handle_is_send_and_usable_from_other_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<crate::StoreHandle>();

    let dir = temp_dir("threads");
    let store = Store::open(&dir).unwrap();
    let h = store.handle().clone();

    let worker = std::thread::spawn(move || {
        h.put_records(vec![RecordInput::new("block", "x", 1, "{}")]);
        h.kv_set("k", "v");
    });
    worker.join().unwrap();
    store.flush().unwrap();

    assert_eq!(store.handle().load_all_records().unwrap().len(), 1);
    assert_eq!(store.handle().kv_get("k").unwrap().as_deref(), Some("v"));
    cleanup(&dir);
}

#[test]
#[ignore = "manual benchmark: insert 20k records, then load them"]
fn bench_insert_and_load_20k_records() {
    let dir = temp_dir("bench");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    let start = std::time::Instant::now();
    let batch: Vec<RecordInput> = (0..20_000)
        .map(|i| {
            RecordInput::new("block", format!("id-{i}"), i as i64, format!(r#"{{"n":{i}}}"#))
        })
        .collect();
    h.put_records(batch);
    h.flush().unwrap();

    let rows = h.load_all_records().unwrap();
    assert_eq!(rows.len(), 20_000);
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "insert + load of 20k records took {:?}",
        start.elapsed()
    );
    cleanup(&dir);
}

#[test]
fn replace_records_ignores_the_version_guard() {
    let dir = temp_dir("replace");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();
    h.put_records(vec![RecordInput::new("block", "a", 9, r#"{"title":"local"}"#)]);
    store.flush().unwrap();
    h.replace_records(vec![RecordInput::new("block", "a", 5, r#"{"title":"server"}"#)]);
    store.flush().unwrap();
    let rows = h.load_all_records().unwrap();
    let a = rows.iter().find(|r| r.id == "a").unwrap();
    assert_eq!(a.version, 5);
    assert_eq!(a.value_json, r#"{"title":"server"}"#);
    cleanup(&dir);
}

#[test]
fn image_replace_deletes_the_older_version() {
    let dir = temp_dir("image-replace");
    let store = Store::open(&dir).unwrap();
    let h = store.handle();

    h.image_insert("img-b1@old", vec![1; 4]);
    h.image_insert("img-b2@other", vec![2; 4]);
    store.flush().unwrap();
    let old = h.image_path("img-b1@old").unwrap().unwrap();
    assert!(old.exists());

    // Same block, new file id: the old file and row go, the other block keeps its image.
    h.image_replace("img-b1@new", "img-b1@", vec![3; 4]);
    store.flush().unwrap();
    assert!(h.image_path("img-b1@old").unwrap().is_none());
    assert!(!old.exists());
    let new = h.image_path("img-b1@new").unwrap().unwrap();
    assert_eq!(std::fs::read(new).unwrap(), vec![3; 4]);
    assert!(h.image_path("img-b2@other").unwrap().is_some());

    // Replacing with the same key keeps it.
    h.image_replace("img-b1@new", "img-b1@", vec![4; 4]);
    store.flush().unwrap();
    assert!(h.image_path("img-b1@new").unwrap().is_some());
    cleanup(&dir);
}
