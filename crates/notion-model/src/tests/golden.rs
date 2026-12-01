use std::collections::BTreeMap;

use crate::{Segment, Transaction, TransactionEnvelope, parse_segments};

use super::*;

macro_rules! fixture {
    ($name:literal) => { include_str!(concat!("../../../../fixtures/notion-capture/", $name, ".json")) };
}

fn captured(source: &str, user_action: &str) -> Vec<Value> {
    parse(source)["http"].as_array().unwrap().iter().filter_map(|request| {
        let body = request["body"].as_str().or_else(|| request["req"].as_str())?;
        (request["path"].as_str()? == "/api/v3/saveTransactionsFanout").then(|| parse(body))
    }).flat_map(|request| request["transactions"].as_array().unwrap().clone())
        .filter(|transaction| transaction["debug"]["userAction"] == user_action).collect()
}

fn shape(actual: &Transaction, expected: &Value) {
    let actual = json!(actual);
    // The web client adds telemetry/gate fields to debug; the spec envelope only
    // carries userAction and clientCommitTimeMs.
    let captured_original = expected.clone();
    let mut expected = expected.clone();
    if expected.get("spaceId").is_none() { expected["spaceId"] = actual["spaceId"].clone(); }
    expected["debug"] = json!({
        "userAction": expected["debug"]["userAction"],
        "clientCommitTimeMs": expected["debug"]["clientCommitTimeMs"],
    });
    for operation in expected["operations"].as_array_mut().into_iter().flatten() {
        if operation["command"] == "set" && operation["pointer"]["table"] == "block" {
            if let Some(args) = operation["args"].as_object_mut() { args.remove("crdt_data"); args.remove("crdt_format_version"); args.remove("last_edited_by_id"); args.remove("last_edited_by_table"); }
        }
    }
    let expected = &expected;
    let mut ids = BTreeMap::new();
    ids.insert(expected["id"].as_str().unwrap().to_owned(), actual["id"].as_str().unwrap().to_owned());
    let actual_ops = actual["operations"].as_array().unwrap();
    let expected_ops = expected["operations"].as_array().unwrap();
    if actual_ops.len() == expected_ops.len() {
        for (actual, expected) in actual_ops.iter().zip(expected_ops) {
            if expected["command"] == "set" {
                let before = expected["pointer"]["id"].as_str().unwrap();
                let after = actual["pointer"]["id"].as_str().unwrap();
                ids.insert(before.to_owned(), after.to_owned());
                let root = |id: &str| format!("{},\"start\",\"end\"", CrdtText::for_block_property(id, "title").text_instance_id);
                let old_root = captured_original["operations"].as_array().unwrap().iter().find(|op| op["command"] == "set" && op["pointer"]["id"] == before).and_then(|op| op["args"]["crdt_data"]["title"]["r"].as_str()).map(str::to_owned).unwrap_or_else(|| root(before));
                let new_root = root(after);
                let instance = |root: &str| root.split(',').next().unwrap().to_owned();
                ids.insert(instance(&old_root), instance(&new_root));
                ids.insert(old_root, new_root);
            }
            if expected["command"] == "insertText" && expected["args"].get("prevItems").is_none() {
                let capture_id = &expected["args"]["id"][0];
                ids.insert(capture_id.as_str().unwrap().to_owned(), actual["args"]["id"][0].as_str().unwrap().to_owned());
            }
        }
    }
    // Item ids are [clientId, counter]; counters depend on session history, so
    // map them positionally between the capture and our builder output.
    let mut counters = BTreeMap::new();
    collect_counters(expected, &actual, &mut counters);
    let expected = normalize(expected, &actual, &ids, "");
    let expected = remap_counters(&expected, &counters);
    assert_eq!(actual, expected);
}

fn collect_counters(expected: &Value, actual: &Value, counters: &mut BTreeMap<(String, u64), (String, u64)>) {
    if let (Some(e), Some(a)) = (item_id(expected), item_id(actual)) {
        counters.entry(e).or_insert(a);
    }
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            for (key, value) in e {
                if let Some(other) = a.get(key) { collect_counters(value, other, counters); }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            for (value, other) in e.iter().zip(a) { collect_counters(value, other, counters); }
        }
        _ => (),
    }
}

fn item_id(value: &Value) -> Option<(String, u64)> {
    let array = value.as_array()?;
    if array.len() == 2 {
        Some((array[0].as_str()?.to_owned(), array[1].as_u64()?))
    } else {
        None
    }
}

fn remap_counters(value: &Value, counters: &BTreeMap<(String, u64), (String, u64)>) -> Value {
    if let Some(id) = item_id(value)
        && let Some(mapped) = counters.get(&id)
    {
        return json!([mapped.0, mapped.1]);
    }
    match value {
        Value::Object(fields) => Value::Object(fields.iter()
            .map(|(key, value)| (key.clone(), remap_counters(value, counters))).collect()),
        Value::Array(items) => Value::Array(items.iter().map(|value| remap_counters(value, counters)).collect()),
        _ => value.clone(),
    }
}

fn normalize(expected: &Value, actual: &Value, ids: &BTreeMap<String, String>, key: &str) -> Value {
    if matches!(key, "created_time" | "last_edited_time" | "clientCommitTimeMs") || expected == "<R>" {
        return actual.clone();
    }
    match expected {
        Value::Object(fields) => Value::Object(fields.iter().map(|(key, value)| {
            let key = ids.get(key).unwrap_or(key);
            (key.to_owned(), normalize(value, &actual[key], ids, key))
        }).collect()),
        Value::Array(items) => Value::Array(items.iter().enumerate().map(|(i, value)| {
            normalize(value, &actual[i], ids, "")
        }).collect()),
        Value::String(value) => ids.get(value).map_or_else(|| expected.clone(), |id| json!(id)),
        _ => expected.clone(),
    }
}

fn pointer(op: &Value) -> &str { op["pointer"]["id"].as_str().unwrap() }

#[test]
fn hello_typing_and_enter_split() {
    let fixture = fixture!("02-type-hello");
    let enter = &captured(fixture, "Text.handleEnter")[0];
    let new = pointer(&enter["operations"][0]);
    let existing = enter["operations"][2]["args"]["after"].as_str().unwrap();
    let page = "<LAB_PAGE>";
    let ctx = context();
    let mut map = RecordMap::new();
    root(&mut map, page, &[existing]);
    add_block(&mut map, existing, "text", page, &[], &CrdtText::empty());
    let action = actions::enter(&map, &ctx, existing, 0, false).unwrap();
    shape(&action.transaction, enter);

    let text = CrdtText::from_data(&enter["operations"][0]["args"]["crdt_data"]).unwrap();
    root(&mut map, page, &[existing, new]);
    add_block(&mut map, new, "text", page, &[], &text);
    for (byte, expected) in captured(fixture, "Text.handleMutation").iter().enumerate() {
        let chars = expected["operations"][0]["args"]["content"].as_str().unwrap();
        let action = actions::type_text(&map, &ctx, new, byte, chars).unwrap();
        shape(&action.transaction, expected);
        action.apply(&mut map).unwrap();
    }
    let action = actions::enter(&map, &ctx, new, 6, false).unwrap();
    shape(&action.transaction, &captured(fixture!("03-enter-split"), "Text.handleEnter")[0]);
    action.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, new), "Hello ");
    let CaretHint::Text { block_id, .. } = &action.caret else { panic!("missing caret") };
    assert_eq!(text_of(&map, block_id), "world");
    let envelope = TransactionEnvelope::new(vec![action.transaction]);
    let serialized = json!(envelope);
    assert!(serialized["requestId"].is_string());
    assert_eq!(serialized["transactions"][0]["spaceId"], SPACE);
    assert!(serde_json::from_value::<TransactionEnvelope>(serialized).is_ok());
}

#[test]
fn backspace_merge() {
    let expected = &captured(fixture!("04-backspace-merge"), "textBackspaceActions.textBackspaceAtBeginning")[0];
    let ops = &expected["operations"];
    let source = pointer(&ops[0]);
    let target = ops[1]["args"]["targetBlockId"].as_str().unwrap();
    let ctx = context();
    let mut map = RecordMap::new();
    root(&mut map, "<LAB_PAGE>", &[target, source]);
    // Seed source/target with the counter history visible in the capture.
    let mut left = CrdtText::with_identity(ops[1]["args"]["targetTextInstanceId"].as_str().unwrap(), "");
    left.insert_text(&ctx.client_id, 0, "Hello world").unwrap();
    let split = left.split_text(&ctx.client_id, 6).unwrap();
    let split_id = serde_json::from_value(split["id"].clone()).unwrap();
    let mut moved = CrdtText::with_identity("split", "");
    let instance = left.text_instance_id.clone();
    left.apply_move_into(&instance, &split_id, &mut moved).unwrap();
    let mut right = CrdtText::with_identity(ops[0]["args"]["textInstanceId"].as_str().unwrap(), "");
    let seed = ClientId::from("SeedClient00");
    right.insert_text(&seed, 0, "012345678901234world").unwrap();
    right.delete_text(0..15).unwrap().remove(0);
    add_block(&mut map, target, "text", "<LAB_PAGE>", &[], &left);
    add_block(&mut map, source, "text", "<LAB_PAGE>", &[], &right);
    let action = actions::backspace_at_start(&map, &ctx, source, Some(target)).unwrap();
    shape(&action.transaction, expected);
    action.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, target), "Hello world");
}

#[test]
fn markdown_filters() {
    let cases = [
        (fixture!("05-md-h1"), "# ", "header", 0),
        (fixture!("05-md-bullet"), "- ", "bulleted_list", 0),
        (fixture!("05-md-numbered"), "1. ", "numbered_list", 0),
        (fixture!("05-md-todo"), "[] ", "to_do", 0),
        (fixture!("05-md-toggle"), "> ", "toggle", 0),
        (fixture!("05-md-quote"), "\" ", "quote", 1),
        (fixture!("05-md-divider"), "---", "divider", 1),
        (fixture!("05-md-code"), "```", "code", 0),
    ];
    let ctx = context();
    for (fixture, content, kind, filter_index) in cases {
        let filters = captured(fixture, "textFilterActions.runAllFiltersAfterTransaction");
        let expected = &filters[filter_index];
        let edit = &expected["operations"][1];
        let mut text = CrdtText::with_identity(edit["args"]["textInstanceId"].as_str().unwrap(), "");
        let id = pointer(edit);
        let parent = "<LAB_PAGE>";
        let mut map = RecordMap::new();
        root(&mut map, parent, &[id]);
        if filter_index == 1 {
            let (first, rest) = content.split_at(content.len() - 1);
            text.insert_text(&ctx.client_id, 0, first).unwrap();
            add_block(&mut map, id, "text", parent, &[], &text);
            let action = actions::markdown_shortcut(&map, &ctx, id).unwrap().unwrap();
            shape(&action.transaction, &filters[0]);
            action.apply(&mut map).unwrap();
            let action = actions::type_text(&map, &ctx, id, text_of(&map, id).len(), rest).unwrap();
            action.apply(&mut map).unwrap();
        } else {
            text.insert_text(&ctx.client_id, 0, content).unwrap();
            add_block(&mut map, id, "text", parent, &[], &text);
        }
        let action = actions::markdown_shortcut(&map, &ctx, id).unwrap().unwrap();
        shape(&action.transaction, expected);
        action.apply(&mut map).unwrap();
        assert_eq!(map.block(id).unwrap().block_type(), kind);
        assert_eq!(text_of(&map, id), "");
        map.apply_operations(&action.inverse).unwrap();
        assert!(!text_of(&map, id).is_empty());
    }
}

#[test]
fn indent_and_move_up() {
    let ctx = context();
    let tab = &captured(fixture!("07-tab-indent"), "Text.handleTab")[0];
    let destination = pointer(&tab["operations"][3]);
    let moved = pointer(&tab["operations"][0]);
    let parent = pointer(&tab["operations"][1]);
    let mut map = RecordMap::new();
    root(&mut map, parent, &[destination, moved]);
    add_block(&mut map, destination, "numbered_list", parent, &[], &CrdtText::empty());
    add_block(&mut map, moved, "numbered_list", parent, &[], &CrdtText::empty());
    shape(&actions::indent(&map, &ctx, &[moved]).unwrap().transaction, tab);
    let expected = &captured(fixture!("09-cmd-shift-up"), "Text.handleMoveUp")[0];
    let action = actions::move_blocks(&map, &ctx, &[moved], actions::Direction::Up).unwrap();
    shape(&action.transaction, expected);
    action.apply(&mut map).unwrap();
    let expected = &captured(fixture!("09-cmd-shift-down"), "Text.handleMoveDown")[0];
    shape(&actions::move_blocks(&map, &ctx, &[moved], actions::Direction::Down).unwrap().transaction, expected);
}

#[test]
fn duplicate_annotated_text() {
    let name = "selectableBlockActions.duplicateBlocksSynchronous";
    let expected = &captured(fixture!("10-cmd-d"), name)[0];
    let source = expected["operations"][2]["args"]["copied_from"].as_str().unwrap();
    let page = pointer(&expected["operations"][1]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "second").unwrap();
    text.add_annotation(&ctx.client_id, 0..6, &Mark::Bold).unwrap().remove(0);
    text.add_annotation(&ctx.client_id, 0..6, &Mark::Color("yellow_background".into())).unwrap().remove(0);
    let mut map = RecordMap::new();
    root(&mut map, page, &[source]);
    add_block(&mut map, source, "numbered_list", page, &[], &text);
    let action = actions::duplicate(&map, &ctx, &[source]).unwrap();
    shape(&action.transaction, expected);
}

#[test]
fn slash_replace() {
    let capture = fixture!("15-slash-h2");
    let accept = &captured(capture, "SlashMenu.handleAccept")[0];
    let replace = &captured(capture, "actionRegistry.createInsertAction")[0];
    let args = &accept["operations"][0]["args"];
    let id = pointer(&accept["operations"][0]);
    let previous = replace["operations"][2]["args"]["after"].as_str().unwrap();
    let page = pointer(&replace["operations"][2]);
    let ctx = context();
    let mut text = CrdtText::with_identity(args["textInstanceId"].as_str().unwrap(), "");
    text.insert_text(&ctx.client_id, 0, "/h2").unwrap();
    let mut map = RecordMap::new();
    root(&mut map, page, &[previous, id]);
    add_block(&mut map, id, "text", page, &[], &text);
    let action = actions::slash_replace(&map, &ctx, id, 0..3, "sub_header").unwrap();
    let transactions: Vec<_> = action.transactions().collect();
    shape(transactions[0], accept);
    shape(transactions[1], replace);
    action.apply(&mut map).unwrap();
    assert!(!map.block(id).unwrap().alive());
    map.apply_operations(&action.inverse).unwrap();
    assert!(map.block(id).unwrap().alive());
    assert_eq!(text_of(&map, id), "/h2");
}

/// Shared identity of the block edited by the J captures (SUMMARY3).
const JBLOCK: &str = "428fd86d-e1ea-80d6-addd-dd3ebff17942";
const JINSTANCE: &str = "1hdq4ZAG42H9gQpuYjKzzA";
const JPAGE: &str = "<LAB_PAGE>";

/// Seed the page and block with last-edited metadata so restored values in
/// undo transactions keep the captured shape (J4 restores are updates with
/// the pre-transaction values of exactly those three keys).
fn jroot(map: &mut RecordMap, children: &[&str]) {
    map.insert(Pointer::block(JPAGE, SPACE), Record::new(json!({
        "id": JPAGE, "type": "page", "content": children, "crdt_data": CrdtText::empty().to_data(),
        "last_edited_time": 999, "last_edited_by_id": "<R>", "last_edited_by_table": "notion_user",
    }), None));
}

fn jblock(map: &mut RecordMap, text: &CrdtText) {
    map.insert(Pointer::block(JBLOCK, SPACE), Record::new(json!({
        "id": JBLOCK, "type": "text", "parent_id": JPAGE, "parent_table": "block",
        "content": [], "crdt_data": text.to_data(), "version": 31, "alive": true,
        "last_edited_time": 999, "last_edited_by_id": "<R>", "last_edited_by_table": "notion_user",
    }), Some("editor".into())));
}

fn jtext() -> CrdtText { CrdtText::with_identity(JINSTANCE, "") }

fn jafter(source: &str) -> Value { parse(source)["blockRecordAfter"]["record"].clone() }

/// The CRDT after the captures must render exactly like the reconciled legacy
/// title, removes included (J1: plain again; J4: bold only on "test").
fn assert_matches_legacy(record: &Value, text: &CrdtText) {
    let legacy = parse_segments(&record["properties"]["title"]);
    let captured = CrdtText::from_data(&record["crdt_data"]).unwrap();
    assert_eq!(captured.segments(), legacy);
    assert_eq!(text.segments(), legacy);
    assert_eq!(text.visible_text(), captured.visible_text());
    assert!(!text.has_unsupported_marks());
}

#[test]
fn annotation_bold_toggle_j1() {
    let fixture = fixture!("J1-bold-toggle");
    let expected = captured(fixture, "textAnnotationActions.annotateSelection");
    let ctx = context_at(1_000_000);
    let mut map = RecordMap::new();
    jroot(&mut map, &[JBLOCK]);
    let mut text = jtext();
    text.insert_text(&ctx.client_id, 0, "format test").unwrap();
    jblock(&mut map, &text);

    // Selection "format" is unformatted -> addAnnotation over the whole range.
    let on = actions::toggle_annotation(&map, &ctx, JBLOCK, 0..6, &Mark::Bold).unwrap();
    shape(&on.transaction, &expected[0]);
    on.apply(&mut map).unwrap();
    assert!(map.block(JBLOCK).unwrap().crdt().unwrap().range_has_mark(&(0..6), &Mark::Bold).unwrap());

    // The same selection is now entirely bold -> removeAnnotation with a fresh id.
    let off = actions::toggle_annotation(&map, &context_at(1_001_700), JBLOCK, 0..6, &Mark::Bold).unwrap();
    shape(&off.transaction, &expected[1]);
    off.apply(&mut map).unwrap();
    assert_matches_legacy(&jafter(fixture), &map.block(JBLOCK).unwrap().crdt().unwrap());
}

#[test]
fn annotation_italic_underline_toggle_j2() {
    let fixture = fixture!("J2-italic-underline-toggle");
    let expected = captured(fixture, "textAnnotationActions.annotateSelection");
    assert_eq!(expected.len(), 4);
    let mut map = RecordMap::new();
    jroot(&mut map, &[JBLOCK]);
    let mut text = jtext();
    text.insert_text(&context_at(1_000_000).client_id, 0, "format test").unwrap();
    jblock(&mut map, &text);

    // Marker ids run on monotonically (12..17 in the capture); each key adds
    // and removes in turn. Only the first transaction touches the page: the
    // following ones stay within the 30 s refresh window.
    let times = [1_000_000, 1_001_600, 1_005_100, 1_006_700];
    let cycles = [
        (Mark::Italic, parse(fixture)["blockRecordAfterItalicCycle"]["record"].clone()),
        (Mark::Underline, parse(fixture)["blockRecordAfterUnderlineCycle"]["record"].clone()),
    ];
    for (index, (mark, after)) in cycles.iter().enumerate() {
        let on = actions::toggle_annotation(&map, &context_at(times[index * 2]), JBLOCK, 0..6, mark).unwrap();
        shape(&on.transaction, &expected[index * 2]);
        on.apply(&mut map).unwrap();
        let off = actions::toggle_annotation(&map, &context_at(times[index * 2 + 1]), JBLOCK, 0..6, mark).unwrap();
        shape(&off.transaction, &expected[index * 2 + 1]);
        off.apply(&mut map).unwrap();
        assert_matches_legacy(after, &map.block(JBLOCK).unwrap().crdt().unwrap());
    }
}

#[test]
fn annotation_colour_toggle_j3() {
    let fixture = fixture!("J3-color-toggle");
    let expected = captured(fixture, "textAnnotationActions.annotateSelection");
    let red = Mark::Color("red".into());
    let mut map = RecordMap::new();
    jroot(&mut map, &[JBLOCK]);
    let mut text = jtext();
    text.insert_text(&context_at(1_000_000).client_id, 0, "format test").unwrap();
    jblock(&mut map, &text);

    // Cmd+Shift+H applies the last colour... only when it is not already applied.
    let on = actions::toggle_annotation(&map, &context_at(1_000_000), JBLOCK, 0..6, &red).unwrap();
    shape(&on.transaction, &expected[0]);
    on.apply(&mut map).unwrap();
    // ...and removes it via `hf` anchored at the start sentinel otherwise.
    let off = actions::toggle_annotation(&map, &context_at(1_041_000), JBLOCK, 0..6, &red).unwrap();
    shape(&off.transaction, &expected[1]);
    off.apply(&mut map).unwrap();

    // The colour remove marker lives on the start sentinel's `a` array (J3).
    let data = map.block(JBLOCK).unwrap().crdt().unwrap().to_data();
    let start = &data["title"]["n"].as_object().unwrap().values().next().unwrap()["s"]["i"][0];
    assert_eq!(start["a"][0]["k"], json!("hf"));
    assert_eq!(start["a"][0]["s"]["i"], json!("start"));
    assert_matches_legacy(&jafter(fixture), &map.block(JBLOCK).unwrap().crdt().unwrap());
}

#[test]
fn annotation_undo_redo_j4() {
    let fixture = fixture!("J4-annotation-undo");
    let annotate = captured(fixture, "textAnnotationActions.annotateSelection");
    let undo = captured(fixture, "revisionActions.performUndoRedoRevisionTransaction");
    assert_eq!(undo.len(), 2);
    let mut map = RecordMap::new();
    jroot(&mut map, &[JBLOCK]);
    let mut text = jtext();
    text.insert_text(&context_at(1_000_000).client_id, 0, "format test").unwrap();
    jblock(&mut map, &text);

    // Bold "test": the end position is the end sentinel.
    let action = actions::toggle_annotation(&map, &context_at(1_000_000), JBLOCK, 7..11, &Mark::Bold).unwrap();
    shape(&action.transaction, &annotate[0]);
    action.apply(&mut map).unwrap();

    // Undo: restore last-edited times, removeAnnotation with a NEW marker id,
    // then refresh with the current time.
    let undo_tx = map.undo_transaction(&action.inverse, &context_at(1_001_500)).unwrap();
    shape(&undo_tx, &undo[0]);
    assert!(!map.block(JBLOCK).unwrap().crdt().unwrap().range_has_mark(&(7..11), &Mark::Bold).unwrap());
    // Redo: the opposite of the whole undo transaction, touches included, and
    // again with a NEW marker id (a20/r21/a22 in the capture).
    let redo = map.inverse_operations(&undo_tx.operations, &ClientId::new()).unwrap();
    let redo_tx = map.undo_transaction(&redo, &context_at(1_003_200)).unwrap();
    shape(&redo_tx, &undo[1]);

    // a20/r21/a22: the redo add wins, so "test" is bold again.
    assert_matches_legacy(&jafter(fixture), &map.block(JBLOCK).unwrap().crdt().unwrap());
}

#[test]
fn annotation_partial_selection_adds_j5() {
    let fixture = fixture!("J5-partial-bold");
    let expected = captured(fixture, "textAnnotationActions.annotateSelection");
    assert_eq!(expected.len(), 3);
    let mut map = RecordMap::new();
    jroot(&mut map, &[JBLOCK]);
    // Start from the J4 end state: bold added, undone and redone over "test".
    let seed = context_at(1_000_000);
    let mut text = jtext();
    text.insert_text(&seed.client_id, 0, "format test").unwrap();
    text.add_annotation(&seed.client_id, 7..11, &Mark::Bold).unwrap().remove(0);
    text.remove_annotation(&seed.client_id, 7..11, &Mark::Bold).unwrap().remove(0);
    text.add_annotation(&seed.client_id, 7..11, &Mark::Bold).unwrap().remove(0);
    jblock(&mut map, &text);

    // "test" is entirely bold -> removeAnnotation.
    let off = actions::toggle_annotation(&map, &context_at(2_000_000), JBLOCK, 7..11, &Mark::Bold).unwrap();
    shape(&off.transaction, &expected[0]);
    off.apply(&mut map).unwrap();
    // "format te" is entirely unformatted -> addAnnotation.
    let on = actions::toggle_annotation(&map, &context_at(2_013_500), JBLOCK, 0..9, &Mark::Bold).unwrap();
    shape(&on.transaction, &expected[1]);
    on.apply(&mut map).unwrap();
    // "mat test" is mixed -> addAnnotation over the WHOLE selection (J5).
    let mixed = actions::toggle_annotation(&map, &context_at(2_016_900), JBLOCK, 3..11, &Mark::Bold).unwrap();
    shape(&mixed.transaction, &expected[2]);
    mixed.apply(&mut map).unwrap();

    // Overlapping adds merge: the whole text renders bold.
    assert_matches_legacy(&jafter(fixture), &map.block(JBLOCK).unwrap().crdt().unwrap());
}

#[test]
fn mentions_crdt_matches_the_legacy_title() {
    let fixture = parse(fixture!("E-mentions-format"));
    let record = &fixture["blockRecordAfter"]["block"]["value"]["value"];
    let text = CrdtText::from_data(&record["crdt_data"]).unwrap();
    let legacy = parse_segments(&record["properties"]["title"]);
    assert_eq!(text.visible_text(), legacy.iter().map(|segment| segment.text.as_str()).collect::<String>());
    assert_eq!(text.segments(), legacy);
    assert_eq!(text.next_counter(&ClientId::from("-LCwauS1JFmz")), 111);
    assert_eq!(json!(text.segments().iter().map(Segment::to_wire).collect::<Vec<_>>()), record["properties"]["title"]);
}
