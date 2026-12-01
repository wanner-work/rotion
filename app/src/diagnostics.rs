//! Local diagnostics: when an editor command fails or Notion rejects a change, append one
//! JSON line to `<data dir>/diagnostics.jsonl` with what was tried (recent inputs and
//! committed user actions), the error and context, so the failure can be reproduced and
//! fixed later. Local only, never sent anywhere. Writes happen off the UI thread.

use std::cell::RefCell;
use std::collections::VecDeque;

use serde_json::{Value, json};

const MAX_ACTIONS: usize = 30;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

thread_local! {
    /// Recent committed editor transactions (userAction + op commands), oldest first.
    static ACTIONS: RefCell<VecDeque<Value>> = const { RefCell::new(VecDeque::new()) };
}

/// Remember what the editor just committed (called for every Commit effect).
pub fn note_commit(transactions: &[notion_model::Transaction]) {
    ACTIONS.with(|actions| {
        let mut actions = actions.borrow_mut();
        for tx in transactions {
            if actions.len() >= MAX_ACTIONS {
                actions.pop_front();
            }
            let commands: Vec<String> = tx
                .operations
                .iter()
                .map(|op| format!("{} {}:{}", op.command, op.pointer.table, short(&op.pointer.id)))
                .collect();
            actions.push_back(json!({
                "tx": tx.id,
                "userAction": tx.debug.user_action,
                "ops": commands,
            }));
        }
    });
}

/// Append one diagnostics entry. `kind`: "editor_error" | "write_rejected".
pub fn record(kind: &str, message: &str, page_id: Option<&str>, input_log: Vec<String>, extra: Value) {
    let actions: Vec<Value> = ACTIONS.with(|a| a.borrow().iter().cloned().collect());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let entry = json!({
        "time_ms": now,
        "kind": kind,
        "message": message,
        "page_id": page_id,
        "recent_inputs": input_log,
        "recent_commits": actions,
        "extra": extra,
        "app_version": env!("CARGO_PKG_VERSION"),
    });
    let line = entry.to_string();
    std::thread::spawn(move || {
        use std::io::Write;
        let Some(dir) = notion_store::data_dir() else { return };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let path = dir.join("diagnostics.jsonl");
        if std::fs::metadata(&path).is_ok_and(|m| m.len() >= MAX_FILE_BYTES) {
            let _ = std::fs::rename(&path, dir.join("diagnostics.jsonl.1"));
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    });
}

fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(12)..]
}
