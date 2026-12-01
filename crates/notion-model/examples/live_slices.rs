//! Dev tool: slice-tree edits (capture K) against the live test page.
//! Usage: cargo run -p notion-model --example live_slices -- <records.json> <space> <user>
use notion_model::actions::{self, Action, EditContext};
use notion_model::{ClientId, Mark, RecordMap, TransactionEnvelope};

fn apply(label: &str, map: &mut RecordMap, out: &mut Vec<serde_json::Value>, make: impl FnOnce(&RecordMap) -> notion_model::Result<Action>) -> Option<String> {
    let action = make(map);
    match action {
        Ok(action) => {
            action.apply(map).expect("apply");
            let caret = match &action.caret {
                actions::CaretHint::Text { block_id, .. } => Some(block_id.clone()),
                _ => None,
            };
            let txs: Vec<_> = action.transactions().cloned().collect();
            out.push(serde_json::json!({"label": label, "envelope": TransactionEnvelope::new(txs)}));
            caret
        }
        Err(e) => {
            eprintln!("{label}: {e}");
            None
        }
    }
}

fn find(map: &RecordMap, text: &str) -> String {
    map.iter()
        .filter(|(table, _, _)| *table == "block")
        .find(|(_, _, record)| record.value["alive"] == true
            && notion_model::CrdtText::from_data(&record.value["crdt_data"]).map(|t| t.visible_text() == text).unwrap_or(false))
        .map(|(_, id, _)| id.to_owned())
        .unwrap_or_else(|| panic!("no block {text}"))
}

fn len(map: &RecordMap, id: &str) -> usize {
    map.block(id).unwrap().crdt().unwrap().len()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let mut map = RecordMap::from_response(&json);
    if a.get(2).is_some_and(|arg| arg == "--parse") {
        for (table, id, record) in map.iter() {
            if table != "block" { continue; }
            match notion_model::CrdtText::from_data(&record.value["crdt_data"]) {
                Ok(text) => println!("{id} ok {:?} spans={:?}", text.visible_text(), text.spans().len()),
                Err(e) => println!("{id} ERR {e}"),
            }
        }
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let ctx = EditContext::new(a[2].clone(), a[3].clone(), ClientId::new(), now);
    let mut out = Vec::new();

    let ya = find(&map, "Ya");
    let n = len(&map, &ya);
    apply("type at end of head slice", &mut map, &mut out, |map| actions::type_text(map, &ctx, &ya, n, "1"));

    let de = find(&map, "de");
    apply("type inside nested slice", &mut map, &mut out, |map| actions::type_text(map, &ctx, &de, 1, "2"));

    let gh = find(&map, "ghij");
    let new = apply("enter at slice boundary", &mut map, &mut out, |map| actions::enter(map, &ctx, &gh, 2, false)).unwrap();
    apply("merge back", &mut map, &mut out, |map| actions::backspace_at_start(map, &ctx, &new, Some(&gh)));
    let n = len(&map, &gh);
    apply("type after merge", &mut map, &mut out, |map| actions::type_text(map, &ctx, &gh, n, "3"));

    let f = find(&map, "f");
    apply("merge nested into nested", &mut map, &mut out, |map| actions::backspace_at_start(map, &ctx, &f, Some(&de)));
    apply("bold across slices", &mut map, &mut out, |map| actions::toggle_annotation(map, &ctx, &de, 0..4, &Mark::Bold));

    let bc = find(&map, "bcX");
    let new = apply("enter inside slice", &mut map, &mut out, |map| actions::enter(map, &ctx, &bc, 1, false)).unwrap();
    apply("type in new block", &mut map, &mut out, |map| actions::type_text(map, &ctx, &new, 0, "4"));

    let expect: Vec<(String, String)> = [&ya, &de, &gh, &bc, &new].iter()
        .map(|id| (id.to_string(), map.block(id).unwrap().crdt().unwrap().visible_text())).collect();
    println!("{}", serde_json::json!({"steps": out, "expect": expect}));
}
