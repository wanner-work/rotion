//! Activity log: the last few things the user did (opened a page, made an edit, pressed a
//! shortcut, …), so an error report can show the steps that led to it. Kept in memory only and
//! never more than [`MAX`] entries: each new step drops the oldest at once. Entries describe
//! actions, never page content (titles, text or file names stay out).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

/// How many steps the log keeps.
pub const MAX: usize = 10;

struct Entry {
    at: Instant,
    what: String,
    /// The same step repeated back to back (typing) counts up instead of filling the log.
    count: u32,
}

/// The steps, at most [`MAX`].
#[derive(Default)]
struct Log(VecDeque<Entry>);

impl Log {
    const fn new() -> Self {
        Self(VecDeque::new())
    }

    fn push(&mut self, what: String, at: Instant) {
        if let Some(last) = self.0.back_mut()
            && last.what == what
        {
            last.count += 1;
            last.at = at;
            return;
        }
        while self.0.len() >= MAX {
            self.0.pop_front();
        }
        self.0.push_back(Entry { at, what, count: 1 });
    }

    fn lines(&self, now: Instant) -> Vec<String> {
        self.0
            .iter()
            .map(|entry| {
                let secs = now.saturating_duration_since(entry.at).as_secs();
                let times = if entry.count > 1 { format!(" ×{}", entry.count) } else { String::new() };
                format!("-{}:{:02}  {}{times}", secs / 60, secs % 60, entry.what)
            })
            .collect()
    }
}

static LOG: Mutex<Log> = Mutex::new(Log::new());

/// Notes one step. The same step right after itself only bumps its count.
pub fn log(what: impl Into<String>) {
    if let Ok(mut log) = LOG.lock() {
        log.push(what.into(), Instant::now());
    }
}

/// The steps, oldest first, each with how long before now it happened ("-0:42  Opened page").
/// `try_lock`, so a panic while the log is held still gets an (empty) answer.
pub fn snapshot() -> Vec<String> {
    LOG.try_lock().map(|log| log.lines(Instant::now())).unwrap_or_default()
}

/// One saved change in words: what happened to which kind of block, then Notion's
/// `userAction` for the developer ("Deleted to_do block …ab12cd34 · selectableBlockActions…").
/// `kind` answers a block's type from the records.
pub fn describe(transaction: &notion_model::Transaction, kind: impl Fn(&str) -> Option<String>) -> String {
    let action = &transaction.debug.user_action;
    let undo = transaction.is_undo_transaction == Some(true) || action.starts_with("revisionActions");
    // `last_edited_*` touches go along with every change and say nothing.
    let ops: Vec<_> = transaction
        .operations
        .iter()
        .filter(|op| !op.args.as_object().is_some_and(|args| !args.is_empty() && args.keys().all(|key| key.starts_with("last_edited"))))
        .collect();
    let blocks = |keep: &dyn Fn(&notion_model::Operation) -> bool| {
        let mut ids: Vec<&str> = Vec::new();
        for op in ops.iter().filter(|op| op.pointer.table == "block" && keep(op)) {
            if !ids.contains(&op.pointer.id.as_str()) {
                ids.push(&op.pointer.id);
            }
        }
        ids
    };
    let alive = |op: &notion_model::Operation, value: bool| op.args.get("alive").and_then(|a| a.as_bool()) == Some(value);
    let created = |op: &notion_model::Operation| op.command == "set" && op.path.is_empty() && op.args.get("type").is_some();
    let has = |commands: &[&str]| ops.iter().any(|op| commands.contains(&op.command.as_str()));
    let name = |ids: &[&str]| -> String {
        match ids {
            [id] => match kind(id).as_deref() {
                Some("page") => format!("page {}", short(id)),
                Some(kind) => format!("{kind} block {}", short(id)),
                None => format!("block {}", short(id)),
            },
            ids => {
                let mut kinds: Vec<String> = Vec::new();
                for kind in ids.iter().filter_map(|id| kind(id)) {
                    if !kinds.contains(&kind) {
                        kinds.push(kind);
                    }
                }
                kinds.truncate(3);
                if kinds.is_empty() { format!("{} blocks", ids.len()) } else { format!("{} blocks ({})", ids.len(), kinds.join(", ")) }
            }
        }
    };
    let deleted = blocks(&|op| alive(op, false));
    let added = blocks(&|op| created(op));
    let restored = blocks(&|op| alive(op, true) && !created(op));
    let moved = blocks(&|op| matches!(op.command.as_str(), "listAfter" | "listBefore" | "insertChildrenAfter" | "moveTextSliceIntoBlock"));
    let text = blocks(&|op| matches!(op.command.as_str(), "insertText" | "deleteText" | "splitText" | "moveTextSlice"));
    let marks = blocks(&|op| matches!(op.command.as_str(), "addAnnotation" | "removeAnnotation"));
    let turned = ops.iter().find(|op| op.pointer.table == "block" && op.command == "update" && !created(op))
        .and_then(|op| op.args.get("type")).and_then(|t| t.as_str());
    let what = if !deleted.is_empty() && !added.is_empty() {
        // "/page", turning a block into another one: the old block goes, a new one takes its place.
        format!("Replaced {} with {}", name(&deleted), name(&added))
    } else if !deleted.is_empty() {
        format!("Deleted {}", name(&deleted))
    } else if !added.is_empty() {
        format!("Added {}", name(&added))
    } else if !restored.is_empty() {
        format!("Restored {}", name(&restored))
    } else if let Some(kind_to) = turned {
        format!("Turned {} into {kind_to}", name(&blocks(&|op| op.args.get("type").is_some())))
    } else if !moved.is_empty() {
        format!("Moved {}", name(&moved))
    } else if !text.is_empty() {
        format!("Edited text in {}", name(&text))
    } else if !marks.is_empty() {
        format!("Formatted text in {}", name(&marks))
    } else if has(&["updateBlockPropertyValue"]) || ops.iter().any(|op| op.path.first().is_some_and(|p| p == "properties")) {
        let ids = blocks(&|_| true);
        format!("Changed a property of {}", name(&ids))
    } else if ops.iter().any(|op| op.pointer.table == "space_view") {
        "Changed Favorites or sidebar order".to_owned()
    } else {
        let ids = blocks(&|_| true);
        if ids.is_empty() { "Saved a change".to_owned() } else { format!("Changed {}", name(&ids)) }
    };
    let what = if undo { format!("Undo: {what}") } else { what };
    if action.is_empty() || undo { what } else { format!("{what} · {action}") }
}

/// The end of an id, enough to tell records apart in a report without the whole id.
pub fn short(id: &str) -> String {
    let clean: String = id.chars().filter(|c| *c != '-').collect();
    format!("…{}", &clean[clean.len().saturating_sub(8)..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn keeps_only_the_last_steps_and_merges_repeats() {
        let start = Instant::now();
        let mut log = Log::default();
        for i in 0..15 {
            log.push(format!("step {i}"), start);
        }
        log.push("step 14".into(), start);
        log.push("step 14".into(), start + Duration::from_secs(20));
        let steps = log.lines(start + Duration::from_secs(83));
        assert_eq!(steps.len(), MAX);
        assert_eq!(steps[0], "-1:23  step 5");
        assert_eq!(steps[MAX - 1], "-1:03  step 14 ×3");
        assert_eq!(short("3f2a9c1d-0e4b-4c4d-8e8e-1234abcd5678"), "…abcd5678");
    }

    #[test]
    fn describes_deletes_adds_moves_and_edits() {
        use notion_model::{Operation, Pointer, Transaction};
        use serde_json::json;
        let block = |id: &str| Pointer { table: "block".into(), id: id.into(), space_id: None };
        let kind = |id: &str| Some(if id.starts_with("page") { "page" } else { "to_do" }.to_owned());
        let tx = |action: &str, ops: Vec<Operation>| Transaction::new("space", action, 0, ops);
        let touch = |id: &str| Operation::touch(block(id), "user", 0);

        let delete = tx("selectableBlockActions.removeBlocksWithMaybeConfirmation", vec![
            Operation::update(block("aaaa11112222"), json!({ "alive": false })),
            Operation::new(block("parent"), &["content"], "listRemove", json!({ "id": "aaaa11112222" })),
            touch("aaaa11112222"),
        ]);
        assert_eq!(describe(&delete, kind), "Deleted to_do block …11112222 · selectableBlockActions.removeBlocksWithMaybeConfirmation");

        let pages = tx("x.y", vec![
            Operation::update(block("page-1111"), json!({ "alive": false })),
            Operation::update(block("page-2222"), json!({ "alive": false })),
        ]);
        assert_eq!(describe(&pages, kind), "Deleted 2 blocks (page) · x.y");

        let replace = tx("actionRegistry.createInsertAction", vec![
            Operation::new(block("page-new1"), &[], "set", json!({ "type": "page", "alive": true })),
            Operation::update(block("aaaa11112222"), json!({ "alive": false })),
        ]);
        assert_eq!(describe(&replace, kind), "Replaced to_do block …11112222 with page …pagenew1 · actionRegistry.createInsertAction");

        let add = tx("Text.handleEnter", vec![Operation::new(block("bbbb"), &[], "set", json!({ "type": "to_do", "alive": true }))]);
        assert!(describe(&add, kind).starts_with("Added to_do block …bbbb"));

        let typing = tx("Text.handleMutation", vec![Operation::text(block("cccc"), "insertText", json!({})), touch("cccc")]);
        assert_eq!(describe(&typing, kind), "Edited text in to_do block …cccc · Text.handleMutation");

        let undo = Transaction::undo("space", "user", 0, vec![Operation::update(block("page-1111"), json!({ "alive": true }))]);
        assert_eq!(describe(&undo, kind), "Undo: Restored page …page1111");
    }
}
