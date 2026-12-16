mod columns;
mod favorites;
mod golden;

use serde_json::{Value, json};

use crate::{
    CaretHint, ClientId, CrdtText, EditContext, Mark, Operation, Pointer, Record, RecordMap,
    actions,
};

const SPACE: &str = "<SPACE_ID>";
const CLIENT: &str = "Jffkq4r1q6iD";

fn context() -> EditContext {
    context_at(42)
}

fn context_at(time_ms: u64) -> EditContext {
    EditContext::new(SPACE, "test-user", ClientId::from(CLIENT), time_ms)
}

fn root(map: &mut RecordMap, id: &str, children: &[&str]) {
    map.insert(Pointer::block(id, SPACE), Record::new(json!({
        "id": id, "type": "page", "content": children, "crdt_data": CrdtText::empty().to_data(),
    }), None));
}

fn add_block(
    map: &mut RecordMap,
    id: &str,
    kind: &str,
    parent: &str,
    children: &[&str],
    text: &CrdtText,
) {
    map.insert(
        Pointer::block(id, SPACE),
        Record::new(
            json!({
                "id": id, "type": kind, "parent_id": parent, "parent_table": "block",
                "content": children, "crdt_data": text.to_data(), "version": 31, "alive": true,
            }),
            Some("editor".into()),
        ),
    );
}

fn text_of(map: &RecordMap, id: &str) -> String {
    map.block(id).unwrap().crdt().unwrap().visible_text()
}

#[test]
fn merge_versions_and_legacy_shape() {
    let mut map = RecordMap::from_response(json!({"recordMap":{"__version__":3,"block":{
        "page":{"spaceId":"space","value":{"role":"editor","value":{"id":"page","type":"page","version":12,
            "properties":{"title":[["Notion ",[["b"]]],["Rune"]]},"format":{"page_icon":"☀"},"content":["child"]}}}
    }}}));
    assert_eq!(
        map.merge_response(
            json!({"block":{"page":{"value":{"id":"page","version":11},"role":"reader"}}})
        ),
        0
    );
    let page = map.block("page").unwrap();
    assert_eq!(page.version(), 12);
    assert_eq!(page.record.role.as_deref(), Some("editor"));
    assert_eq!(page.space_id(), Some("space"));
    assert_eq!(page.title(), "Notion Rune");
    assert_eq!(page.icon(), Some("☀"));
    assert_eq!(page.content_ids().collect::<Vec<_>>(), ["child"]);
    assert_eq!(
        map.merge_response(
            json!({"block":{"page":{"value":{"id":"page","version":13},"role":"reader"}}})
        ),
        1
    );
    assert_eq!(
        map.block("page").unwrap().record.role.as_deref(),
        Some("reader")
    );
}

#[test]
fn utf16_ids_rust_byte_ranges_and_tombstones() {
    let mut text = CrdtText::with_identity("text", "label");
    let client = ClientId::from(CLIENT);
    let first = text.insert_text(&client, 0, "a😺e\u{301}").unwrap();
    assert_eq!(first["id"], json!([CLIENT, 1]));
    assert_eq!(text.next_counter(&client), 6);
    assert!(text.insert_text(&client, 2, "?").is_err());
    let annotation = text.add_annotation(&client, 1..5, &Mark::Bold).unwrap().remove(0);
    assert_eq!(annotation["start"]["id"], json!([CLIENT, 2]));
    assert_eq!(annotation["end"]["id"], json!([CLIENT, 4]));
    assert_eq!(text.spans()[0].range, 1..5);
    let delete = text.delete_text(1..5).unwrap().remove(0);
    assert_eq!(delete["idRanges"], json!([[[CLIENT, 2], 2]]));
    assert_eq!(text.visible_text(), "ae\u{301}");
    assert!(text.spans().is_empty());
    assert_eq!(text.next_counter(&client), 7);
    assert_eq!(
        CrdtText::from_data(&text.to_data()).unwrap().visible_text(),
        "ae\u{301}"
    );
}

#[test]
fn remove_annotation_keys_toggles_and_append_only_markers() {
    let mut text = CrdtText::with_identity("text", "label");
    let client = ClientId::from(CLIENT);
    text.insert_text(&client, 0, "format test").unwrap();
    let add = text.add_annotation(&client, 0..6, &Mark::Bold).unwrap().remove(0);
    assert_eq!(add["id"], json!([CLIENT, 12]));
    let remove = text.remove_annotation(&client, 0..6, &Mark::Bold).unwrap().remove(0);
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
    reloaded.add_annotation(&client, 0..6, &Mark::Bold).unwrap().remove(0);
    assert!(reloaded.range_has_mark(&(0..6), &Mark::Bold).unwrap());
    assert_eq!(reloaded.spans()[0].range, 0..6);

    // Colour removal uses the layer-specific key `hf` and anchors at the start
    // sentinel; the remove marker is stored on the sentinel (J3).
    text.add_annotation(&client, 0..6, &Mark::Color("red".into()))
        .unwrap().remove(0);
    let colour_off = text
        .remove_annotation(&client, 0..6, &Mark::Color("red".into()))
        .unwrap().remove(0);
    assert_eq!(colour_off["annotationKey"], json!("hf"));
    assert_eq!(colour_off["start"]["id"], json!("start"));
    assert_eq!(colour_off["start"]["anchor"], json!("after"));
    assert_eq!(colour_off["end"]["id"], json!([CLIENT, 7]));
    let data = text.to_data();
    let start = &data["title"]["n"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()["s"]["i"][0];
    assert_eq!(start["a"][0]["k"], json!("hf"));
    assert!(text.spans().is_empty());
    let underlined = text
        .remove_annotation(&client, 0..6, &Mark::Underline)
        .unwrap().remove(0);
    assert_eq!(underlined["annotationKey"], json!("_"));
    let background = text
        .remove_annotation(&client, 0..6, &Mark::Color("red_background".into()))
        .unwrap().remove(0);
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
    assert!(
        actions::markdown_shortcut(&map, &ctx, "a")
            .unwrap()
            .is_none()
    );
}

#[test]
fn apply_is_atomic_and_delete_is_undoable_with_marks() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a"]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "😺abc").unwrap();
    text.add_annotation(&ctx.client_id, 4..6, &Mark::Italic)
        .unwrap().remove(0);
    add_block(&mut map, "a", "text", "root", &[], &text);
    let delete = actions::delete_range(&map, &ctx, "a", 0..6).unwrap();
    let mut broken = delete.transaction.operations.clone();
    broken.push(Operation::update(
        Pointer::block("not-loaded", SPACE),
        json!({"alive":false}),
    ));
    assert!(map.apply_operations(&broken).is_err());
    assert_eq!(text_of(&map, "a"), "😺abc");
    delete.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "a"), "c");
    let redo = map
        .apply_with_inverse(&delete.inverse, &ClientId::new())
        .unwrap();
    assert_eq!(text_of(&map, "a"), "😺abc");
    assert_eq!(
        map.block("a").unwrap().crdt().unwrap().spans()[0].range,
        4..6
    );
    map.apply_operations(&redo).unwrap();
    assert_eq!(text_of(&map, "a"), "c");
    assert_eq!(map.block("a").unwrap().version(), 31);
}

#[test]
fn split_renders_moved_annotated_text_and_allows_typing() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a"]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "ab😺cd").unwrap();
    text.add_annotation(&ctx.client_id, 1..7, &Mark::Bold)
        .unwrap().remove(0);
    add_block(&mut map, "a", "text", "root", &[], &text);
    let split = actions::enter(&map, &ctx, "a", 2, false).unwrap();
    let CaretHint::Text { block_id: new, .. } = &split.caret else {
        panic!("text caret required")
    };
    split.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "a"), "ab");
    assert_eq!(text_of(&map, new), "😺cd");
    assert_eq!(
        map.block(new).unwrap().crdt().unwrap().spans()[0].range,
        0..5
    );
    assert!(map.block(new).unwrap().crdt().unwrap().is_nested());
    let typing = actions::type_text(&map, &ctx, new, 0, "x").unwrap();
    assert_eq!(typing.transaction.operations[0].args["searchLabel"], "");
    assert_eq!(typing.transaction.operations[0].args["textInstanceId"], text.text_instance_id);
    let previous = &typing.transaction.operations[0].args["prevItems"][0];
    assert_eq!(previous["type"], "split");
    assert_eq!(previous["annotationOpsBefore"][0]["type"], "addAnnotation");
    assert_eq!(previous["annotationOpsBefore"][0]["textInstanceId"], text.text_instance_id);
    assert_eq!(previous["annotationOpsBefore"][0]["searchLabel"], "");
    typing.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, new), "x😺cd");
    // Merging the split block back (capture K): split at the source root start.
    let merge = actions::backspace_at_start(&map, &ctx, new, Some("a")).unwrap();
    let ops = &merge.transaction.operations;
    assert_eq!(ops[0].command, "splitText");
    assert_eq!(ops[0].args["originId"], "start");
    assert_eq!(ops[1].command, "moveTextSlice");
    assert_eq!(ops[1].args["textInstanceId"], ops[0].args["textInstanceId"]);
    assert_eq!(ops[1].args["targetTextInstanceId"], text.text_instance_id);
    merge.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "a"), "abx😺cd");
}

#[test]
fn enter_at_start_of_heading_pushes_it_down() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["a"]);
    let ctx = context();
    let mut text = CrdtText::empty();
    text.insert_text(&ctx.client_id, 0, "Title").unwrap();
    add_block(&mut map, "a", "header", "root", &[], &text);
    let action = actions::enter(&map, &ctx, "a", 0, false).unwrap();
    let CaretHint::Text { block_id, offset } = &action.caret else { panic!("text caret required") };
    assert_eq!((block_id.as_str(), *offset), ("a", 0));
    action.apply(&mut map).unwrap();
    assert_eq!(map.block("a").unwrap().block_type(), "header");
    assert_eq!(text_of(&map, "a"), "Title");
    let ids: Vec<String> = map.block("root").unwrap().content_ids().map(str::to_owned).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[1], "a");
    assert_eq!(map.block(&ids[0]).unwrap().block_type(), "text");
    assert_eq!(text_of(&map, &ids[0]), "");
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
    assert_eq!(
        map.block("a").unwrap().content_ids().collect::<Vec<_>>(),
        ["b", "c"]
    );
    let outdent = actions::outdent(&map, &ctx, &ids).unwrap();
    outdent.apply(&mut map).unwrap();
    assert_eq!(
        map.block("root").unwrap().content_ids().collect::<Vec<_>>(),
        ["a", "b", "c", "d"]
    );
    // Outdenting a top-level block is a silent no-op, not an error (issue #2).
    assert!(matches!(actions::outdent(&map, &ctx, &["b"]), Err(crate::ModelError::NoOp(_))));
    map.apply_operations(&outdent.inverse).unwrap();
    assert_eq!(
        map.block("a").unwrap().content_ids().collect::<Vec<_>>(),
        ["b", "c"]
    );
    let duplicate = actions::duplicate(&map, &ctx, &["a", "b"]).unwrap();
    let CaretHint::Blocks(copies) = &duplicate.caret else {
        panic!("block selection required")
    };
    duplicate.apply(&mut map).unwrap();
    assert_eq!(map.block(&copies[0]).unwrap().content_ids().count(), 2);
    map.apply_operations(&duplicate.inverse).unwrap();
    assert_eq!(
        map.block("root").unwrap().content_ids().collect::<Vec<_>>(),
        ["a", "d"]
    );
}

#[test]
fn private_page_updates_sidebar_and_undo_restores_it() {
    let mut map = RecordMap::new();
    let ctx = context();
    let view = Pointer::new("space_view", "view", Some(SPACE.into()));
    map.insert(view, Record::new(json!({"private_pages":["other"]}), None));
    let action = actions::create_page(
        &map,
        &ctx,
        actions::PageDestination::Private {
            space_view_id: "view",
        },
        "New",
    )
    .unwrap();
    let CaretHint::Page(page) = &action.caret else {
        panic!("page navigation required")
    };
    action.apply(&mut map).unwrap();
    assert_eq!(
        map.space_view("view")
            .unwrap()
            .private_pages()
            .collect::<Vec<_>>(),
        ["other", page]
    );
    assert_eq!(text_of(&map, page), "New");
    map.apply_operations(&action.inverse).unwrap();
    assert_eq!(
        map.space_view("view")
            .unwrap()
            .private_pages()
            .collect::<Vec<_>>(),
        ["other"]
    );
}

fn parse(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

#[test]
fn block_identity_and_text_instance_follow_captured_schema() {
    let id = EditContext::new("s", "u", ClientId::new(), 0).new_block_id().unwrap();
    assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
    assert_eq!(
        CrdtText::for_block_property("429bcd69-1b7f-80cc-b6e1-f496ed5587a3", "title")
            .text_instance_id,
        "oiVceqHHFn5CsvGyHKeGag"
    );
    assert_eq!(
        CrdtText::for_block_property("429bcd69-1b7f-80b7-9f41-c7260b806f72", "title")
            .text_instance_id,
        "Cl6bW7arse38Z3pPrPI9Kw"
    );
    // Notion's alphabet puts '_' at 62 and '-' at 63 (verified live).
    assert_eq!(
        CrdtText::for_block_property("428fd86d-e1ea-8007-b4a7-f9b4ce75681d", "title")
            .text_instance_id,
        "OIP-nX4t0fbK-WtNpLBq0g"
    );
    assert_eq!(
        CrdtText::for_block_property("55550c08-54b7-438d-a7d3-46738d2367f8", "title")
            .text_instance_id,
        "8QiCC2cd_3w898y7ZYl6Xw"
    );
}

#[test]
fn lamport_counter_includes_foreign_items_and_markers() {
    let mut text = CrdtText::empty();
    let first = ClientId::from("first");
    let other = ClientId::from("other");
    text.insert_text(&first, 0, "hello").unwrap();
    text.add_annotation(&first, 0..5, &Mark::Bold).unwrap().remove(0);
    let op = text.insert_text(&other, 5, "!").unwrap();
    assert_eq!(op["id"], json!(["other", 7]));
    text.delete_text(0..5).unwrap().remove(0);
    assert_eq!(text.next_counter(&first), 8);
}

#[test]
fn prev_items_follow_only_the_origin_chain() {
    let mut text = CrdtText::empty();
    let c = ClientId::from("c");
    let foreign = ClientId::from("foreign");
    text.insert_text(&c, 0, "Hello").unwrap();
    text.insert_text(&foreign, 0, ">>").unwrap();
    text.insert_text(&c, 7, "!?").unwrap();
    let op = text.insert_text(&c, 9, "x").unwrap();
    let prev = op["prevItems"].as_array().unwrap();
    assert_eq!(prev.len(), 3);
    assert_eq!(prev[0]["content"], "!?");
    assert_eq!(prev[1]["content"], "Hello");
    assert_eq!(prev[2], json!({"type":"start"}));
}

#[test]
fn nested_slice_tree_renders_and_refuses_unverified_edits() {
    let root = "new-instance,\"start\",\"end\"";
    let child = "old-instance,[\"client\",9],\"end\"";
    let property = json!({"r":root,"n":{
        (root): {"s":{"x":"new-instance","l":"","i":[{"t":"s"},{"t":"e"}]},"c":[child]},
        (child): {"s":{"x":"old-instance","l":"","i":[{"t":"s"},{"t":"t","i":["client",3],"o":"start","l":5,"c":"world"},{"t":"e"}]},"c":[]}
    }});
    let mut text = CrdtText::from_property(&property).unwrap();
    assert_eq!(text.visible_text(), "world");
    assert_eq!(text.to_property(), property);
    assert!(text.is_nested());
    // Every slice is editable; operations address the slice under the caret.
    let typed = text.insert_text(&ClientId::new(), 5, "!").unwrap();
    assert_eq!(typed["textInstanceId"], "old-instance");
    assert_eq!(text.visible_text(), "world!");
    let deleted = text.delete_text(0..1).unwrap();
    assert_eq!(deleted.len(), 1);
    assert_eq!(text.visible_text(), "orld!");
}

fn captured_tree(block: &str) -> CrdtText {
    let records: Value = serde_json::from_str(include_str!("../../../fixtures/notion-capture/K-slice-tree-records.json")).unwrap();
    CrdtText::from_data(&records[block]["crdt"]).unwrap()
}

#[test]
fn captured_slice_tree_round_trips_and_edits_the_slice_under_the_caret() {
    // Block 4540b3 after Enter splits and merges in the web client (capture K):
    // root head slice "YabcX" + child slices "d" and "ef" of the same instance.
    let records: Value = serde_json::from_str(include_str!("../../../fixtures/notion-capture/K-slice-tree-records.json")).unwrap();
    let text = captured_tree("4540b3");
    assert_eq!(text.visible_text(), "YabcXdef");
    assert_eq!(text.to_property(), records["4540b3"]["crdt"]["title"]);
    let client = ClientId::from("_cSea98xF1LD");

    // End of the head slice: before its trailing split, chain to start (capture headEnd).
    let mut t = text.clone();
    let op = t.insert_text(&client, 5, "Z").unwrap();
    assert_eq!(op["textInstanceId"], "7L5LMCsI2O4dL8HexLDQQw");
    assert_eq!(op["searchLabel"], "L");
    assert_eq!(op["originId"], json!(["_cSea98xF1LD", 8]));
    assert_eq!(op["prevItems"].as_array().unwrap().last().unwrap(), &json!({"type":"start"}));
    assert_eq!(t.visible_text(), "YabcXZdef");

    // Inside the "d" slice: its own identity, chain ends at its leading split.
    let mut t = text.clone();
    let op = t.insert_text(&client, 6, "!").unwrap();
    assert_eq!(op["searchLabel"], "d");
    assert_eq!(op["originId"], json!(["_cSea98xF1LD", 4]));
    // "d" originates outside its slice, so the chain stops there (as SUMMARY4 §7).
    assert_eq!(op["prevItems"].as_array().unwrap().len(), 1);
    assert_eq!(op["prevItems"][0]["content"], "d");
    assert_eq!(t.visible_text(), "YabcXd!ef");

    // Deleting across slices: one deleteText per slice.
    let mut t = text.clone();
    let ops = t.delete_text(4..7).unwrap();
    assert_eq!(ops.len(), 3);
    assert_eq!(t.visible_text(), "Yabcf");

    // Formatting across slices: one addAnnotation per slice, rendered as one span.
    let mut t = text.clone();
    let ops = t.add_annotation(&client, 3..7, &Mark::Bold).unwrap();
    assert_eq!(ops.len(), 3);
    assert_eq!(t.spans(), vec![crate::Span { range: 3..7, mark: Mark::Bold }]);
}

#[test]
fn captured_enter_in_slice_tree_matches_web_client() {
    let client = ClientId::from("_cSea98xF1LD");
    // "YabcX|def": a slice begins at the caret -> move it, no split (splitAtNodeBoundary).
    let mut source = captured_tree("4540b3");
    let mut target = CrdtText::for_block_property("new", "title");
    let (split, moved) = source.enter_split(&client, 5, "new", &mut target).unwrap();
    assert!(split.is_none());
    assert_eq!(moved["textInstanceId"], "Ojl_3QWhGCcLM5-01kxAvA");
    assert_eq!(moved["textSliceStartItemId"], json!(["_cSea98xF1LD", 21]));
    assert_eq!(source.visible_text(), "YabcX");
    assert_eq!(target.visible_text(), "def");
    assert_eq!(CrdtText::from_property(&target.to_property()).unwrap().visible_text(), "def");

    // "YabcXde|f": split inside the deepest slice (splitDeepLeaf).
    let mut source = captured_tree("4540b3");
    let mut target = CrdtText::for_block_property("new", "title");
    let (split, _) = source.enter_split(&client, 7, "new", &mut target).unwrap();
    let split = split.unwrap();
    assert_eq!(split["textInstanceId"], "7L5LMCsI2O4dL8HexLDQQw");
    assert_eq!(split["originId"], json!(["_cSea98xF1LD", 5]));
    assert_eq!(source.visible_text(), "YabcXde");
    assert_eq!(target.visible_text(), "f");
    let reparsed = CrdtText::from_property(&source.to_property()).unwrap();
    assert_eq!(reparsed.visible_text(), "YabcXde");

    // "Ya|bcXdef": split in the root slice; the rest moves.
    let mut source = captured_tree("4540b3");
    let mut target = CrdtText::for_block_property("new", "title");
    let (split, _) = source.enter_split(&client, 2, "new", &mut target).unwrap();
    assert_eq!(split.unwrap()["originId"], json!(["_cSea98xF1LD", 1]));
    assert_eq!(source.visible_text(), "Ya");
    assert_eq!(target.visible_text(), "bcXdef");
    assert_eq!(CrdtText::from_property(&target.to_property()).unwrap().visible_text(), "bcXdef");
}

#[test]
fn captured_merge_targets_the_slice_holding_the_end() {
    let client = ClientId::from("_cSea98xF1LD");
    // Plain target "gh" ending at "end" (mergePlainTarget).
    let mut target = CrdtText::with_identity("S95KX5ES2SWj5kYNOs5LaQ", "");
    target.insert_text(&client, 0, "gh").unwrap();
    let mut source = CrdtText::with_identity("nNJ7j7pbgGDNn3Ut43DLyw", "");
    source.insert_text(&ClientId::from("other"), 0, "ij").unwrap();
    let (split, moved) = source.merge_into(&client, "t", &mut target).unwrap();
    assert_eq!(split["originId"], "start");
    assert_eq!(moved["targetTextSliceEndItemId"], "end");
    assert_eq!(moved["targetTextInstanceId"], "S95KX5ES2SWj5kYNOs5LaQ");
    assert_eq!(target.visible_text(), "ghij");
    // The merged result reparses like the server's tree for 88e108.
    assert_eq!(CrdtText::from_property(&target.to_property()).unwrap().visible_text(), "ghij");
    assert_eq!(captured_tree("88e108").visible_text(), "ghij");

    // Head-slice target ends at its trailing split (tailMerge).
    let mut head = captured_tree("4540b3");
    let mut tail = CrdtText::for_block_property("new", "title");
    head.enter_split(&client, 5, "new", &mut tail).unwrap();
    let mut extra = CrdtText::with_identity("src", "");
    extra.insert_text(&ClientId::from("other"), 0, "Q").unwrap();
    let (_, moved) = extra.merge_into(&client, "head", &mut head).unwrap();
    assert_eq!(moved["targetTextSliceEndItemId"], json!(["_cSea98xF1LD", 7]));
    assert_eq!(head.visible_text(), "YabcXQ");
}

#[test]
fn head_slice_after_split_is_editable() {
    // Block 4982cf81 from the diagnostics log: root slice start..split, no end sentinel.
    let key = r#"TYS,"start",["ftk",50]"#;
    let property = json!({"r":key,"n":{(key):{"c":[],"s":{"i":[
        {"t":"s"},{"c":"Dass es bei Go","i":["ftk",1],"l":14,"o":"start","t":"t"},
        {"c":"tt keinen Lohn gibt","i":["ftk",17],"l":19,"o":["ftk",14],"t":"t"},
        {"i":["ftk",50],"o":["ftk",35],"t":"p"}],"l":"L","x":"TYS"}}}});
    let mut text = CrdtText::from_property(&property).unwrap();
    assert_eq!(text.visible_text(), "Dass es bei Gott keinen Lohn gibt");
    let op = text.insert_text(&ClientId::from("me"), text.len(), "!").unwrap();
    assert_eq!(op["originId"], json!(["ftk", 35]));
    assert_eq!(op["searchLabel"], "L");
    assert!(text.visible_text().ends_with("gibt!"));
    assert_eq!(text.to_property()["r"], property["r"]);
}

#[test]
fn captured_slice_typing_end_and_start_uses_slice_identity() {
    let root_key = "ZRh6…,\"start\",\"end\"";
    let child = "6qwF…,[\"Rk2pWq8Lm3Zc\",10],\"end\"";
    let property = json!({"r":root_key,"n":{
        (root_key): {"s":{"x":"ZRh6…","i":[{"t":"s"},{"t":"e"}],"l":""},"c":[child]},
        (child): {"s":{"x":"6qwF…","l":"l","i":[
            {"t":"p","i":["Rk2pWq8Lm3Zc",10],"o":["crj39eAW6wqr",6]},
            {"t":"t","i":["crj39eAW6wqr",7],"o":["crj39eAW6wqr",6],"l":3,"c":" v4"},
            {"t":"e"}]},"c":[]}
    }});
    let mut text = CrdtText::from_property(&property).unwrap();
    assert_eq!(text.visible_text(), " v4");
    let client = ClientId::from("gIOeor3yNx2L");
    let end = text.insert_text(&client, 3, "X").unwrap();
    assert_eq!(end, json!({"type":"insertText","textInstanceId":"6qwF…","searchLabel":"l",
        "id":["gIOeor3yNx2L",11],"originId":["crj39eAW6wqr",9],"content":"X",
        "prevItems":[{"type":"text","originId":["crj39eAW6wqr",6],"id":["crj39eAW6wqr",7],"length":3,"deleted":false,"content":" v4"}]}));
    let start = text.insert_text(&client, 0, "Y").unwrap();
    assert_eq!(start, json!({"type":"insertText","textInstanceId":"6qwF…","searchLabel":"l",
        "id":["gIOeor3yNx2L",12],"originId":["Rk2pWq8Lm3Zc",10],"content":"Y",
        "prevItems":[{"type":"split","originId":["crj39eAW6wqr",6],"id":["Rk2pWq8Lm3Zc",10]}]}));
    assert_eq!(text.visible_text(), "Y v4X");
    let stored = text.to_property();
    let restored = CrdtText::from_property(&stored).unwrap();
    assert_eq!(restored.visible_text(), "Y v4X");
    let mut map = RecordMap::new();
    root(&mut map, "root", &["slice"]);
    map.insert(Pointer::block("slice", SPACE), Record::new(json!({"id":"slice","type":"text","parent_id":"root","parent_table":"block","crdt_data":{"title":stored}}), None));
    let ctx = context();
    let action = actions::type_text(&map, &ctx, "slice", 5, "!").unwrap();
    assert_eq!(action.transaction.operations[0].args["textInstanceId"], "6qwF…");
    action.apply(&mut map).unwrap();
    let action = actions::annotate_selection(&map, &ctx, "slice", 0..1, &Mark::Bold).unwrap();
    action.apply(&mut map).unwrap();
    let action = actions::remove_annotation(&map, &ctx, "slice", 0..1, &Mark::Bold).unwrap();
    action.apply(&mut map).unwrap();
    let action = actions::delete_range(&map, &ctx, "slice", 0..1).unwrap();
    action.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "slice"), " v4X!");
}

#[test]
fn nested_slice_lamport_includes_other_loaded_records() {
    let root_key = "root,\"start\",\"end\"";
    let child = "source,[\"split\",10],\"end\"";
    let property = json!({"r":root_key,"n":{
        (root_key):{"s":{"x":"root","l":"","i":[{"t":"s"},{"t":"e"}]},"c":[child]},
        (child):{"s":{"x":"source","l":"l","i":[{"t":"p","i":["split",10],"o":"start"},
            {"t":"t","i":["a",1],"o":["split",10],"l":1,"c":"a"},{"t":"e"}]},"c":[]}
    }});
    let mut source = CrdtText::with_identity("source", "");
    source.insert_text(&ClientId::from("foreign"), 0, &"a".repeat(300)).unwrap();
    let mut map = RecordMap::new(); root(&mut map, "root", &["slice", "source"]);
    add_block(&mut map, "source", "text", "root", &[], &source);
    map.insert(Pointer::block("slice", SPACE), Record::new(json!({"id":"slice","type":"text","parent_id":"root","parent_table":"block","crdt_data":{"title":property}}), None));
    let action = actions::type_text(&map, &context(), "slice", 1, "!").unwrap();
    assert_eq!(action.transaction.operations[0].args["id"][1], 301);
}

#[test]
fn captured_typing_after_split_includes_annotation_marker_ops() {
    let root = "new-ti,\"start\",\"end\"";
    let child = "ecZk…,[\"gIOeor3yNx2L\",14],\"end\"";
    let before = json!({"id":["qd715okwvGAE",1],"anchor":"before"});
    let end = json!({"id":["qd715okwvGAE",7],"anchor":"before"});
    let property = json!({"r":root,"n":{
        (root):{"s":{"x":"new-ti","l":"","i":[{"t":"s"},{"t":"e"}]},"c":[child]},
        (child):{"s":{"x":"ecZk…","l":"","i":[
            {"t":"p","i":["gIOeor3yNx2L",14],"o":["qd715okwvGAE",6],"b":[
                {"t":"a","i":["qd715okwvGAE",12],"s":{"i":["qd715okwvGAE",1],"a":"b"},"e":{"i":["qd715okwvGAE",7],"a":"b"},"a":["b"]},
                {"t":"r","i":["qd715okwvGAE",13],"s":{"i":["qd715okwvGAE",1],"a":"b"},"e":{"i":["qd715okwvGAE",7],"a":"b"},"k":"b"}]},
            {"t":"t","i":["qd715okwvGAE",7],"o":["qd715okwvGAE",6],"l":2,"c":"hi"},{"t":"e"}]},"c":[]}
    }});
    let mut text = CrdtText::from_property(&property).unwrap();
    let args = text.insert_text(&ClientId::from("gIOeor3yNx2L"), 0, "X").unwrap();
    assert_eq!(args, json!({"type":"insertText","textInstanceId":"ecZk…","searchLabel":"",
        "id":["gIOeor3yNx2L",15],"originId":["gIOeor3yNx2L",14],"content":"X",
        "prevItems":[{"type":"split","originId":["qd715okwvGAE",6],"id":["gIOeor3yNx2L",14],
            "annotationOpsBefore":[
                {"type":"addAnnotation","textInstanceId":"ecZk…","searchLabel":"","id":["qd715okwvGAE",12],"start":before,"end":end,"annotation":["b"]},
                {"type":"removeAnnotation","textInstanceId":"ecZk…","searchLabel":"","id":["qd715okwvGAE",13],"start":before,"end":end,"annotationKey":"b"}]}]}));
    let stored = text.to_property();
    assert_eq!(stored["n"][child]["s"]["i"][0]["b"].as_array().unwrap().len(), 2);
}

#[test]
fn prev_items_include_only_nonempty_marker_sides() {
    let root = "root,\"start\",\"end\"";
    let child = "source,[\"c\",1],\"end\"";
    let property = json!({"r":root,"n":{
        (root):{"s":{"x":"root","l":"","i":[{"t":"s"},{"t":"e"}]},"c":[child]},
        (child):{"s":{"x":"source","l":"l","i":[{"t":"p","i":["c",1],"o":"start"},
            {"t":"t","i":["c",2],"o":["c",1],"l":1,"c":"a","a":[{"t":"a","i":["c",3],
                "s":{"i":["c",2],"a":"b"},"e":{"i":"end","a":"b"},"a":["b"]}]},{"t":"e"}]},"c":[]}
    }});
    let mut text = CrdtText::from_property(&property).unwrap();
    let args = text.insert_text(&ClientId::from("n"), 1, "!").unwrap();
    let item = &args["prevItems"][0];
    assert!(item.get("annotationOpsBefore").is_none());
    assert_eq!(item["annotationOpsAfter"], json!([{"type":"addAnnotation","textInstanceId":"source","searchLabel":"l",
        "id":["c",3],"start":{"id":["c",2],"anchor":"before"},"end":{"id":"end","anchor":"before"},"annotation":["b"]}]));
}

#[test]
fn simple_table_captured_shapes_and_undo() {
    let mut map = RecordMap::default();
    root(&mut map, "page", &["slash"]);
    add_block(&mut map, "slash", "text", "page", &[], &CrdtText::empty());
    let ctx = context();
    let create = actions::table_create(&map, &ctx, "slash").unwrap();
    let sets: Vec<_> = create
        .transaction
        .operations
        .iter()
        .filter(|o| o.command == "set")
        .collect();
    assert_eq!(sets.len(), 4);
    assert!(
        sets.iter()
            .all(|o| o.args.get("crdt_data").is_none()
                && o.args.get("crdt_format_version").is_none())
    );
    assert!(sets.iter().all(|o| {
        uuid::Uuid::parse_str(&o.pointer.id)
            .unwrap()
            .get_version_num()
            == 4
    }));
    let id = sets[0].pointer.id.clone();
    create.apply(&mut map).unwrap();
    let table = map.block(&id).unwrap();
    let rows: Vec<_> = table.content_ids().map(str::to_owned).collect();
    let cols = table.format()["table_block_column_order"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!((rows.len(), cols.len()), (3, 3));
    assert!(cols.iter().all(|c| c.as_str().unwrap().len() == 4));
    let col = cols[0].as_str().unwrap();
    let edit =
        actions::table_set_cell(&map, &ctx, &rows[0], col, json!([["bold", [["b"]]]])).unwrap();
    let op = &edit.transaction.operations[0];
    assert_eq!(op.command, "updateBlockPropertyValue");
    assert_eq!(op.path, vec!["properties", col]);
    assert_eq!(
        op.args,
        json!({"primitiveOp":{"command":"set","args":[["bold",[["b"]]]]}})
    );
    edit.apply(&mut map).unwrap();
    assert_eq!(
        map.block(&rows[0]).unwrap().properties()[col],
        json!([["bold", [["b"]]]])
    );
    map.apply_operations(&edit.inverse).unwrap();
    assert_eq!(map.block(&rows[0]).unwrap().properties()[col], json!([]));
    let add = actions::table_add_row(&map, &ctx, &id, Some(&rows[2])).unwrap();
    assert_eq!(add.transaction.operations[0].args["type"], "table_row");
    assert!(
        add.transaction.operations[0]
            .args
            .get("parent_id")
            .is_none()
    );
    assert_eq!(add.transaction.operations[1].command, "insertChildrenAfter");
    add.apply(&mut map).unwrap();
    assert_eq!(map.block(&id).unwrap().content_ids().count(), 4);
    map.apply_operations(&add.inverse).unwrap();
    assert_eq!(map.block(&id).unwrap().content_ids().count(), 3);
    let add_col = actions::table_add_column(&map, &ctx, &id, 3).unwrap();
    assert_eq!(add_col.transaction.operations[0].path, vec!["format"]);
    add_col.apply(&mut map).unwrap();
    assert_eq!(
        map.block(&id).unwrap().format()["table_block_column_order"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    map.apply_operations(&add_col.inverse).unwrap();
    assert_eq!(
        map.block(&id).unwrap().format()["table_block_column_order"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}
#[test]
fn table_header_and_resize_use_format_keys() {
    let mut map=RecordMap::default();
    map.insert(Pointer::block("table",SPACE),Record::new(json!({"id":"table","type":"table","space_id":SPACE,"alive":true,"format":{"table_block_column_order":["aBCD"]}}),None));
    let ctx=context();
    let header=actions::table_header(&map,&ctx,"table",false,true).unwrap();
    assert_eq!(header.transaction.operations[0].args,json!({"table_block_column_header":true}));
    header.apply(&mut map).unwrap();
    let resize=actions::table_resize_column(&map,&ctx,"table","aBCD",310.0).unwrap();
    assert_eq!(resize.transaction.operations[0].args,json!({"table_block_column_format":{"aBCD":{"width":310.0}}}));
    resize.apply(&mut map).unwrap();map.apply_operations(&resize.inverse).unwrap();
    assert!(map.block("table").unwrap().format()["table_block_column_format"].is_null());
}

#[test]
fn page_icon_set_change_remove_and_undo() {
    let mut map = RecordMap::new();
    root(&mut map, "page", &[]);
    let set = actions::set_page_icon(&map, &context(), "page", Some("🌻")).unwrap();
    let op = &set.transaction.operations[0];
    assert_eq!((op.command.as_str(), op.path.as_slice()), ("update", &["format".to_owned()][..]));
    assert_eq!(op.args, json!({"page_icon": "🌻"}));
    set.apply(&mut map).unwrap();
    assert_eq!(map.block("page").unwrap().icon(), Some("🌻"));
    assert!(actions::set_page_icon(&map, &context(), "page", Some("🌻")).is_err(), "unchanged icon is a no-op");

    let url = actions::set_page_icon(&map, &context(), "page", Some(" https://example.com/a.png ")).unwrap();
    url.apply(&mut map).unwrap();
    assert_eq!(map.block("page").unwrap().icon(), Some("https://example.com/a.png"));

    let remove = actions::set_page_icon(&map, &context(), "page", None).unwrap();
    remove.apply(&mut map).unwrap();
    assert_eq!(map.block("page").unwrap().icon(), None);
    map.apply_with_inverse(&remove.inverse, &ClientId::new()).unwrap();
    assert_eq!(map.block("page").unwrap().icon(), Some("https://example.com/a.png"), "undo restores the icon");
}

#[test]
fn later_annotation_from_another_session_overrides_old_removal() {
    let first = ClientId::from("first-session");
    let second = ClientId::from("second-session");
    let third = ClientId::from("third-session");
    let mut text = CrdtText::with_identity("text", "");
    text.insert_text(&first, 0, "A promised child is safe").unwrap();
    let whole = 0..text.len();
    text.add_annotation(&first, whole.clone(), &Mark::Bold).unwrap();
    text.remove_annotation(&second, whole.clone(), &Mark::Bold).unwrap();
    text.add_annotation(&second, whole.clone(), &Mark::Color("yellow_background".into())).unwrap();
    assert!(!text.range_has_mark(&whole, &Mark::Bold).unwrap());

    // Reload as a new app session, then reapply formatting over a partial selection.
    let mut text = CrdtText::from_data(&text.to_data()).unwrap();
    text.add_annotation(&third, 2..10, &Mark::Bold).unwrap();
    assert!(text.range_has_mark(&(2..10), &Mark::Bold).unwrap());
    assert!(!text.range_has_mark(&whole, &Mark::Bold).unwrap());
    text.add_annotation(&third, whole.clone(), &Mark::Bold).unwrap();
    assert!(text.range_has_mark(&whole, &Mark::Bold).unwrap());
    assert!(text.range_has_mark(&whole, &Mark::Color("yellow_background".into())).unwrap());

    // A later removal from any session still wins; a later add can enable it again.
    text.remove_annotation(&first, 2..10, &Mark::Bold).unwrap();
    assert!(!text.range_has_mark(&(2..10), &Mark::Bold).unwrap());
    text.add_annotation(&second, 2..10, &Mark::Bold).unwrap();
    let reloaded = CrdtText::from_data(&text.to_data()).unwrap();
    assert!(reloaded.range_has_mark(&whole, &Mark::Bold).unwrap());
}


/// Issue #3: undoing a Backspace merge must not move the merged slice by its start split,
/// which also remains as the trailing boundary of the restored block (Notion rejects that
/// with "Source text slice tree node should not be the same as the target node").
#[test]
fn undo_and_redo_of_a_merge_copy_the_text_with_its_formatting() {
    let client = ClientId::from(CLIENT);
    let mut map = RecordMap::default();
    let mut first = CrdtText::for_block_property("first", "title");
    first.insert_text(&client, 0, "first").unwrap();
    let mut heading = CrdtText::for_block_property("heading", "title");
    heading.insert_text(&client, 0, "head").unwrap();
    heading.add_annotation(&client, 1..3, &Mark::Bold).unwrap();
    root(&mut map, "page", &["first", "heading"]);
    add_block(&mut map, "first", "bulleted_list", "page", &[], &first);
    add_block(&mut map, "heading", "header_4", "page", &[], &heading);

    let merge = actions::backspace_at_start(&map, &context(), "heading", Some("first")).unwrap();
    merge.apply(&mut map).unwrap();
    assert_eq!(text_of(&map, "first"), "firsthead");

    assert!(merge.inverse.iter().all(|op| op.command != "moveTextSliceIntoBlock"));
    let delete = merge.inverse.iter().find(|op| op.command == "deleteText").unwrap();
    assert_eq!(delete.pointer.id, "first");
    let insert = merge.inverse.iter().find(|op| op.command == "insertText").unwrap();
    assert_eq!((insert.pointer.id.as_str(), &insert.args["content"], &insert.args["originId"]), ("heading", &json!("head"), &json!("start")));
    assert_eq!(insert.args["prevItems"], json!([{"type": "start"}]));
    // Lamport: above the merge split and every item of the heading's text instance.
    assert!(insert.args["id"][1].as_u64().unwrap() > merge.transaction.operations[0].args["id"][1].as_u64().unwrap());

    let redo = map.apply_with_inverse(&merge.inverse, &ClientId::new()).unwrap();
    assert_eq!(text_of(&map, "first"), "first");
    assert_eq!(text_of(&map, "heading"), "head");
    assert!(map.block("heading").unwrap().alive());
    assert_eq!(map.block("heading").unwrap().crdt().unwrap().segments()[1], crate::Segment { text: "ea".into(), marks: vec![Mark::Bold] });

    assert!(redo.iter().all(|op| !op.command.starts_with("moveTextSlice")));
    map.apply_with_inverse(&redo, &ClientId::new()).unwrap();
    assert_eq!(text_of(&map, "first"), "firsthead");
    assert_eq!(text_of(&map, "heading"), "");
    assert!(!map.block("heading").unwrap().alive());
}

/// Issue #5: a session never spends a counter twice in a text, even after its local copy
/// fell back to an older server state that lost one of its markers.
#[test]
fn counters_are_never_reused_after_the_local_text_lost_a_change() {
    let client = ClientId::from(CLIENT);
    let mut text = CrdtText::for_block_property("block", "title");
    text.insert_text(&client, 0, "Jesus musste").unwrap();
    let stale = text.clone();
    let bold = text.add_annotation(&client, 6..12, &Mark::Bold).unwrap().remove(0);
    let mut reverted = stale.clone();
    let typed = reverted.insert_text(&client.clone(), 12, " ").unwrap();
    assert!(typed["id"][1].as_u64() > bold["id"][1].as_u64());
    // A new session (or a fresh undo identity) still starts from the text's own clock.
    let other = stale.clone().insert_text(&ClientId::from("otherclient1"), 12, " ").unwrap();
    assert_eq!(other["id"][1], json!(13));
}

#[test]
fn date_mentions_use_notion_month_names_times_ranges_and_reminders() {
    use crate::format_date_mention;
    assert_eq!(format_date_mention(&json!({"start_date":"2026-12-18"})), "December 18, 2026");
    assert_eq!(
        format_date_mention(&json!({"start_date":"2027-01-07","start_time":"09:30"})),
        "January 7, 2027 9:30 AM"
    );
    assert_eq!(
        format_date_mention(&json!({"start_date":"2026-12-01","start_time":"00:00"})),
        "December 1, 2026 12:00 AM"
    );
    assert_eq!(
        format_date_mention(&json!({"start_date":"2026-12-01","start_time":"12:05"})),
        "December 1, 2026 12:05 PM"
    );
    assert_eq!(
        format_date_mention(&json!({
            "start_date":"2026-12-10","start_time":"09:30",
            "end_date":"2026-12-12","end_time":"14:00"
        })),
        "December 10, 2026 9:30 AM → December 12, 2026 2:00 PM"
    );
    assert_eq!(
        format_date_mention(&json!({"start_date":"2026-12-18","reminder":{"unit":"minute","value":10}})),
        "December 18, 2026 ⏰"
    );
    assert_eq!(format_date_mention(&json!({"start_date":"not-a-date"})), "not-a-date");
    assert_eq!(format_date_mention(&json!({"reminder":{"unit":"minute","value":10}})), "");
}

#[test]
fn covers_requires_every_item_marker_and_deletion() {
    let client = ClientId::from(CLIENT);
    let mut old = CrdtText::for_block_property("block", "title");
    old.insert_text(&client, 0, "Hello world").unwrap();
    let mut new = old.clone();
    new.add_annotation(&client, 0..5, &Mark::Bold).unwrap();
    assert!(new.covers(&old));
    assert!(!old.covers(&new), "a copy without the bold marker is older");
    let mut deleted = new.clone();
    deleted.delete_text(0..1).unwrap();
    assert!(deleted.covers(&new));
    assert!(!new.covers(&deleted), "a copy that still shows a deleted character is older");
}

#[test]
fn linked_collection_views_use_the_collection_name_and_icon() {
    let map = RecordMap::from_response(json!({"recordMap": {
        "block": {
            "db": {"value": {"value": {
                "id": "db", "type": "collection_view", "version": 1,
                "collection_id": "col", "view_ids": ["view"],
            }}},
        },
        "collection": {
            "col": {"value": {"value": {
                "id": "col", "version": 1,
                "name": [["Ankündigungen"]], "icon": "📣", "parent_id": "elsewhere",
            }}},
        },
    }}));
    assert_eq!(map.display_title("db"), "Ankündigungen");
    assert_eq!(map.collection("col").and_then(|collection| collection.icon()), Some("📣"));
}
