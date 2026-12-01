mod golden;

use serde_json::{Value, json};

use crate::{actions, CaretHint, ClientId, CrdtText, EditContext, Mark, Operation, Pointer, Record, RecordMap};

const SPACE: &str = "<SPACE_ID>";
const CLIENT: &str = "Jffkq4r1q6iD";

fn context() -> EditContext { EditContext::new(SPACE, "test-user", ClientId::from(CLIENT), 42) }

fn context_at(time_ms: u64) -> EditContext { EditContext::new(SPACE, "test-user", ClientId::from(CLIENT), time_ms) }

fn root(map: &mut RecordMap, id: &str, children: &[&str]) {
    map.insert(Pointer::block(id, SPACE), Record::new(json!({
        "id": id, "type": "page", "content": children, "crdt_data": CrdtText::empty().to_data(),
    }), None));
}

fn add_block(map: &mut RecordMap, id: &str, kind: &str, parent: &str, children: &[&str], text: &CrdtText) {
    map.insert(Pointer::block(id, SPACE), Record::new(json!({
        "id": id, "type": kind, "parent_id": parent, "parent_table": "block",
        "content": children, "crdt_data": text.to_data(), "version": 31, "alive": true,
    }), Some("editor".into())));
}

fn text_of(map: &RecordMap, id: &str) -> String { map.block(id).unwrap().crdt().unwrap().visible_text() }

#[test]
fn merge_versions_and_legacy_shape() {
    let mut map = RecordMap::from_response(json!({"recordMap":{"__version__":3,"block":{
        "page":{"spaceId":"space","value":{"role":"editor","value":{"id":"page","type":"page","version":12,
            "properties":{"title":[["Notion ",[["b"]]],["Rune"]]},"format":{"page_icon":"☀"},"content":["child"]}}}
    }}}));
    assert_eq!(map.merge_response(json!({"block":{"page":{"value":{"id":"page","version":11},"role":"reader"}}})), 0);
    let page = map.block("page").unwrap();
    assert_eq!(page.version(), 12);
    assert_eq!(page.record.role.as_deref(), Some("editor"));
    assert_eq!(page.space_id(), Some("space"));
    assert_eq!(page.title(), "Notion Rune");
    assert_eq!(page.icon(), Some("☀"));
    assert_eq!(page.content_ids().collect::<Vec<_>>(), ["child"]);
    assert_eq!(map.merge_response(json!({"block":{"page":{"value":{"id":"page","version":13},"role":"reader"}}})), 1);
    assert_eq!(map.block("page").unwrap().record.role.as_deref(), Some("reader"));
}

#[test]
fn utf16_ids_rust_byte_ranges_and_tombstones() {
    let mut text = CrdtText::with_identity("text", "label");
    let client = ClientId::from(CLIENT);
    let first = text.insert_text(&client, 0, "a😺e\u{301}").unwrap();
    assert_eq!(first["id"], json!([CLIENT, 1]));
    assert_eq!(text.next_counter(&client), 6);
    assert!(text.insert_text(&client, 2, "?").is_err());
    let annotation = text.add_annotation(&client, 1..5, &Mark::Bold).unwrap();
    assert_eq!(annotation["start"]["id"], json!([CLIENT, 2]));
    assert_eq!(annotation["end"]["id"], json!([CLIENT, 4]));
    assert_eq!(text.spans()[0].range, 1..5);
    let delete = text.delete_text(1..5).unwrap();
    assert_eq!(delete["idRanges"], json!([[[CLIENT, 2], 2]]));
    assert_eq!(text.visible_text(), "ae\u{301}");
    assert!(text.spans().is_empty());
    assert_eq!(text.next_counter(&client), 7);
    assert_eq!(CrdtText::from_data(&text.to_data()).unwrap().visible_text(), "ae\u{301}");
}

#[test]
fn remove_annotation_keys_toggles_and_append_only_markers() {
    let mut text = CrdtText::with_identity("text", "label");
    let client = ClientId::from(CLIENT);
    text.insert_text(&client, 0, "format test").unwrap();
    let add = text.add_annotation(&client, 0..6, &Mark::Bold).unwrap();
    assert_eq!(add["id"], json!([CLIENT, 12]));
    let remove = text.remove_annotation(&client, 0..6, &Mark::Bold).unwrap();
    assert_eq!(remove["annotationKey"], json!("b"));
    assert_eq!(remove["id"], json!([CLIENT, 13]));
    assert_eq!(remove["start"], add["start"]);
    assert_eq!(remove["end"], add["end"]);
    assert!(!text.range_has_mark(&(0..6), &Mark::Bold).unwrap());
    assert!(text.spans().is_empty());
    // The add marker stays and the remove is appended: both survive a reload (J1).
    let mut reloaded = CrdtText::from_data(&text.to_data()).unwrap();
    assert!(reloaded.spans().is_empty());
    // A later add wins over the earlier remove (J4: a12/r13/a14).
    reloaded.add_annotation(&client, 0..6, &Mark::Bold).unwrap();
    assert!(reloaded.range_has_mark(&(0..6), &Mark::Bold).unwrap());
    assert_eq!(reloaded.spans()[0].range, 0..6);

    // Colour removal uses the layer-specific key `hf` and anchors at the start
    // sentinel; the remove marker is stored on the sentinel (J3).
    text.add_annotation(&client, 0..6, &Mark::Color("red".into())).unwrap();
    let colour_off = text.remove_annotation(&client, 0..6, &Mark::Color("red".into())).unwrap();
    assert_eq!(colour_off["annotationKey"], json!("hf"));
    assert_eq!(colour_off["start"]["id"], json!("start"));
    assert_eq!(colour_off["start"]["anchor"], json!("after"));
    assert_eq!(colour_off["end"]["id"], json!([CLIENT, 7]));
    let data = text.to_data();
    let start = &data["title"]["n"].as_object().unwrap().values().next().unwrap()["s"]["i"][0];
    assert_eq!(start["a"][0]["k"], json!("hf"));
    assert!(text.spans().is_empty());
    let underlined = text.remove_annotation(&client, 0..6, &Mark::Underline).unwrap();
    assert_eq!(underlined["annotationKey"], json!("_"));
    let background = text.remove_annotation(&client, 0..6, &Mark::Color("red_background".into())).unwrap();
    assert_eq!(background["annotationKey"], json!("hb"));
}

#[test]
fn markdown_filter_accepts_non_ascii_at_end() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a"]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "café😺").unwrap();
    add_block(&mut map, "a", "text", "root", &[], &text);
    assert!(actions::markdown_shortcut(&map, &ctx, "a").unwrap().is_none());
}

#[test]
fn apply_is_atomic_and_delete_is_undoable_with_marks() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a"]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "😺abc").unwrap();
    text.add_annotation(&ctx.client_id, 4..6, &Mark::Italic).unwrap();
    add_block(&mut map, "a", "text", "root", &[], &text);
    let delete = actions::delete_range(&map, &ctx, "a", 0..6).unwrap();
    let mut broken = delete.transaction.operations.clone();
    broken.push(Operation::update(Pointer::block("not-loaded", SPACE), json!({"alive":false})));
    assert!(map.apply_operations(&broken).is_err());
    assert_eq!(text_of(&map, "a"), "😺abc");
    delete.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "a"), "c");
    let redo = map.apply_with_inverse(&delete.inverse, &ClientId::new()).unwrap();
    assert_eq!(text_of(&map, "a"), "😺abc");
    assert_eq!(map.block("a").unwrap().crdt().unwrap().spans()[0].range, 4..6);
    map.apply_operations(&redo).unwrap();
    assert_eq!(text_of(&map, "a"), "c");
    assert_eq!(map.block("a").unwrap().version(), 31);
}

#[test]
fn split_and_merge_keep_annotated_text_and_can_be_undone() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a"]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "ab😺cd").unwrap();
    text.add_annotation(&ctx.client_id, 1..7, &Mark::Bold).unwrap();
    add_block(&mut map, "a", "text", "root", &[], &text);
    let split = actions::enter(&map, &ctx, "a", 2, false).unwrap();
    let CaretHint::Text { block_id: new, .. } = &split.caret else { panic!("text caret required") };
    split.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "a"), "ab");
    assert_eq!(text_of(&map, new), "😺cd");
    assert_eq!(map.block(new).unwrap().crdt().unwrap().spans()[0].range, 0..5);
    let merge = actions::backspace_at_start(&map, &ctx, new, Some("a")).unwrap();
    merge.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "a"), "ab😺cd");
    assert!(!map.block(new).unwrap().alive());
    map.apply_operations(&merge.inverse).unwrap();
    assert_eq!(text_of(&map, "a"), "ab");
    assert_eq!(text_of(&map, new), "😺cd");
    assert!(map.block(new).unwrap().alive());
}

#[test]
fn multi_block_indent_outdent_and_duplicate() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a", "b", "c", "d"]);
    let ctx = context();
    let text = CrdtText::empty();
    for id in ["a", "b", "c", "d"] {
        add_block(&mut map, id, "bulleted_list", "root", &[], &text);
    }
    let ids = ["c", "b"];
    let indent = actions::indent(&map, &ctx, &ids).unwrap();
    indent.apply(&mut map).unwrap();
    assert_eq!(map.block("a").unwrap().content_ids().collect::<Vec<_>>(), ["b", "c"]);
    let outdent = actions::outdent(&map, &ctx, &ids).unwrap();
    outdent.apply(&mut map).unwrap();
    assert_eq!(map.block("root").unwrap().content_ids().collect::<Vec<_>>(), ["a", "b", "c", "d"]);
    map.apply_operations(&outdent.inverse).unwrap();
    assert_eq!(map.block("a").unwrap().content_ids().collect::<Vec<_>>(), ["b", "c"]);
    let duplicate = actions::duplicate(&map, &ctx, &["a", "b"]).unwrap();
    let CaretHint::Blocks(copies) = &duplicate.caret else { panic!("block selection required") };
    duplicate.apply(&mut map).unwrap();
    assert_eq!(map.block(&copies[0]).unwrap().content_ids().count(), 2);
    map.apply_operations(&duplicate.inverse).unwrap();
    assert_eq!(map.block("root").unwrap().content_ids().collect::<Vec<_>>(), ["a", "d"]);
}

#[test]
fn private_page_updates_sidebar_and_undo_restores_it() {
    let mut map = RecordMap::new();
    let ctx = context();
    let view = Pointer::new("space_view", "view", Some(SPACE.into()));
    map.insert(view, Record::new(json!({"private_pages":["other"]}), None));
    let action = actions::create_page(&map, &ctx, actions::PageDestination::Private { space_view_id: "view" }, "New").unwrap();
    let CaretHint::Page(page) = &action.caret else { panic!("page navigation required") };
    action.apply(&mut map).unwrap();
    assert_eq!(map.space_view("view").unwrap().private_pages().collect::<Vec<_>>(), ["other", page]);
    assert_eq!(text_of(&map, page), "New");
    map.apply_operations(&action.inverse).unwrap();
    assert_eq!(map.space_view("view").unwrap().private_pages().collect::<Vec<_>>(), ["other"]);
}

fn parse(json: &str) -> Value { serde_json::from_str(json).unwrap() }
