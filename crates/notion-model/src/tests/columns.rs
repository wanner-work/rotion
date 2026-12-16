//! Column actions: slash insert shape, resize, and cleanup when a column empties.
use super::*;

fn column_record(id: &str, parent: &str, ratio: Option<f64>, children: &[&str]) -> Record {
    let format = match ratio {
        Some(r) => json!({ "column_ratio": r }),
        None => json!({}),
    };
    Record::new(
        json!({
            "id": id, "type": "column", "parent_id": parent, "parent_table": "block",
            "content": children, "format": format, "alive": true, "version": 1,
        }),
        None,
    )
}

fn text_block(id: &str, parent: &str, text: &str) -> Record {
    let mut crdt = CrdtText::empty();
    if !text.is_empty() {
        crdt.insert_text(&ClientId::from(CLIENT), 0, text).unwrap();
    }
    Record::new(
        json!({
            "id": id, "type": "text", "parent_id": parent, "parent_table": "block",
            "alive": true, "version": 1, "properties": {"title": [[text]]},
            "crdt_data": crdt.to_data(), "crdt_format_version": 1,
        }),
        None,
    )
}

#[test]
fn create_columns_transaction_shape_and_tree() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["slash"]);
    let ctx = context();
    let mut slash = CrdtText::empty();
    slash.insert_text(&ctx.client_id, 0, "/2 columns").unwrap();
    add_block(&mut map, "slash", "text", "root", &[], &slash);
    let action = actions::create_columns(&map, &ctx, "slash", 2).unwrap();
    assert_eq!(action.transaction.debug.user_action, "actionRegistry.createInsertAction");
    assert!(action.follow_up.is_empty());
    let ops = &action.transaction.operations;
    // One column_list record, two columns with ratio 0.5 and two empty text blocks.
    let list = ops.iter().find(|op| op.command == "set" && op.args["type"] == "column_list").unwrap();
    let list_id = list.pointer.id.clone();
    let columns: Vec<_> = ops.iter().filter(|op| op.command == "set" && op.args["type"] == "column").collect();
    assert_eq!(columns.len(), 2);
    for col in &columns {
        assert_eq!(col.args["format"]["column_ratio"], 0.5);
        assert!(ops.iter().any(|op| op.command == "update" && op.pointer.id == col.pointer.id
            && op.args["parent_id"] == json!(list_id) && op.args["parent_table"] == "block" && op.args["alive"] == true));
        assert!(ops.iter().any(|op| op.command == "listAfter" && op.pointer.id == list_id && op.args["id"] == json!(col.pointer.id)));
    }
    let texts: Vec<_> = ops.iter().filter(|op| op.command == "set" && op.args["type"] == "text").collect();
    assert_eq!(texts.len(), 2);
    for (col, text) in columns.iter().zip(&texts) {
        assert!(ops.iter().any(|op| op.command == "update" && op.pointer.id == text.pointer.id
            && op.args["parent_id"] == json!(col.pointer.id) && op.args["alive"] == true));
        assert!(ops.iter().any(|op| op.command == "listAfter" && op.pointer.id == col.pointer.id && op.args["id"] == json!(text.pointer.id)));
    }
    assert!(ops.iter().any(|op| op.command == "listAfter" && op.pointer.id == "root"
        && op.args["id"] == json!(list_id) && op.args["after"] == "slash"));
    assert!(ops.iter().any(|op| op.command == "update" && op.pointer.id == "slash" && op.args["alive"] == false));
    assert!(ops.iter().any(|op| op.command == "listRemove" && op.pointer.id == "root" && op.args["id"] == "slash"));
    match &action.caret {
        CaretHint::Text { block_id, offset } => {
            assert_eq!(*offset, 0);
            assert_eq!(block_id, &texts[0].pointer.id);
        }
        other => panic!("unexpected caret {other:?}"),
    }
    action.apply(&mut map).unwrap();
    let page = map.block("root").unwrap();
    assert_eq!(page.content_ids().collect::<Vec<_>>(), [list_id.as_str()]);
    let list_block = map.block(&list_id).unwrap();
    let col_ids: Vec<_> = list_block.content_ids().collect();
    assert_eq!(col_ids.len(), 2);
    for col_id in col_ids {
        let col = map.block(col_id).unwrap();
        assert_eq!(col.block_type(), "column");
        assert_eq!(col.parent_id(), Some(list_id.as_str()));
        let child = col.content_ids().next().unwrap();
        let child = map.block(child).unwrap();
        assert_eq!(child.block_type(), "text");
        assert_eq!(child.parent_id(), Some(col.id));
    }
    map.apply_operations(&action.inverse).unwrap();
    assert!(map.block("slash").unwrap().alive());
    assert_eq!(map.block("root").unwrap().content_ids().collect::<Vec<_>>(), ["slash"]);
}

#[test]
fn resize_columns_writes_both_ratios_in_one_transaction() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["list"]);
    let ctx = context();
    add_block(&mut map, "list", "column_list", "root", &["c1", "c2"], &CrdtText::empty());
    map.insert(Pointer::block("c1", SPACE), column_record("c1", "list", Some(0.5), &[]));
    map.insert(Pointer::block("c2", SPACE), column_record("c2", "list", Some(0.5), &[]));
    let action = actions::resize_columns(&map, &ctx, "list", "c1", "c2", 0.3, 0.7).unwrap();
    assert!(action.follow_up.is_empty());
    let updates: Vec<_> = action.transaction.operations.iter().filter(|op| op.command == "update" && op.args.get("column_ratio").is_some()).collect();
    assert_eq!(updates.len(), 2);
    assert_eq!(updates[0].pointer.id, "c1");
    assert_eq!(updates[0].args, json!({"column_ratio": 0.3}));
    assert_eq!(updates[1].pointer.id, "c2");
    assert_eq!(updates[1].args, json!({"column_ratio": 0.7}));
    action.apply(&mut map).unwrap();
    assert_eq!(map.block("c1").unwrap().format()["column_ratio"], 0.3);
    assert_eq!(map.block("c2").unwrap().format()["column_ratio"], 0.7);
    map.apply_operations(&action.inverse).unwrap();
    assert_eq!(map.block("c1").unwrap().format()["column_ratio"], 0.5);
}

#[test]
fn deleting_a_columns_last_block_removes_it_and_redistributes_ratios() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["list"]);
    let ctx = context();
    add_block(&mut map, "list", "column_list", "root", &["c1", "c2", "c3"], &CrdtText::empty());
    map.insert(Pointer::block("c1", SPACE), column_record("c1", "list", Some(0.5), &["t1"]));
    map.insert(Pointer::block("c2", SPACE), column_record("c2", "list", Some(0.25), &["t2"]));
    map.insert(Pointer::block("c3", SPACE), column_record("c3", "list", Some(0.25), &["t3"]));
    for (t, c) in [("t1", "c1"), ("t2", "c2"), ("t3", "c3")] {
        map.insert(Pointer::block(t, SPACE), text_block(t, c, t));
    }
    let action = actions::delete_blocks(&map, &ctx, &["t2"]).unwrap();
    assert!(action.follow_up.is_empty(), "one undoable transaction");
    action.apply(&mut map).unwrap();
    assert!(!map.block("c2").unwrap().alive());
    let list = map.block("list").unwrap();
    assert_eq!(list.content_ids().collect::<Vec<_>>(), ["c1", "c3"]);
    let r1 = map.block("c1").unwrap().format()["column_ratio"].as_f64().unwrap();
    let r3 = map.block("c3").unwrap().format()["column_ratio"].as_f64().unwrap();
    assert!((r1 - 2.0 / 3.0).abs() < 1e-9, "c1 ratio {r1}");
    assert!((r3 - 1.0 / 3.0).abs() < 1e-9, "c3 ratio {r3}");
    assert_eq!(list.block_type(), "column_list");
    assert_eq!(list.content_ids().collect::<Vec<_>>(), ["c1", "c3"]);
}

#[test]
fn deleting_the_last_remaining_column_unwraps_the_column_list() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["before", "list", "after"]);
    let ctx = context();
    add_block(&mut map, "before", "text", "root", &[], &CrdtText::empty());
    add_block(&mut map, "list", "column_list", "root", &["c1", "c2"], &CrdtText::empty());
    add_block(&mut map, "after", "text", "root", &[], &CrdtText::empty());
    map.insert(Pointer::block("c1", SPACE), column_record("c1", "list", None, &["t1"]));
    map.insert(Pointer::block("c2", SPACE), column_record("c2", "list", None, &["t2", "t3"]));
    map.insert(Pointer::block("t1", SPACE), text_block("t1", "c1", "one"));
    map.insert(Pointer::block("t2", SPACE), text_block("t2", "c2", "two"));
    map.insert(Pointer::block("t3", SPACE), text_block("t3", "c2", "three"));
    let action = actions::delete_blocks(&map, &ctx, &["t1"]).unwrap();
    assert!(action.follow_up.is_empty());
    action.apply(&mut map).unwrap();
    assert!(!map.block("list").unwrap().alive());
    assert!(!map.block("c1").unwrap().alive());
    assert!(!map.block("c2").unwrap().alive());
    assert_eq!(
        map.block("root").unwrap().content_ids().collect::<Vec<_>>(),
        ["before", "t2", "t3", "after"]
    );
    assert_eq!(map.block("t2").unwrap().parent_id(), Some("root"));
    assert_eq!(map.block("t3").unwrap().parent_id(), Some("root"));
    assert_eq!(text_of(&map, "t2"), "two");
    assert_eq!(text_of(&map, "t3"), "three");
    // One undo restores the whole column tree.
    map.apply_operations(&action.inverse).unwrap();
    assert!(map.block("list").unwrap().alive());
    assert!(map.block("c1").unwrap().alive());
    assert!(map.block("c2").unwrap().alive());
    assert_eq!(
        map.block("root").unwrap().content_ids().collect::<Vec<_>>(),
        ["before", "list", "after"]
    );
    assert_eq!(map.block("t2").unwrap().parent_id(), Some("c2"));
}

#[test]
fn dropping_into_a_column_uses_it_as_parent_and_moving_away_unwraps() {
    let mut map = RecordMap::new();
    root(&mut map, "root", &["list", "other"]);
    let ctx = context();
    add_block(&mut map, "list", "column_list", "root", &["c1", "c2"], &CrdtText::empty());
    add_block(&mut map, "other", "text", "root", &[], &CrdtText::empty());
    map.insert(Pointer::block("c1", SPACE), column_record("c1", "list", Some(0.5), &["t1"]));
    map.insert(Pointer::block("c2", SPACE), column_record("c2", "list", Some(0.5), &["t2"]));
    map.insert(Pointer::block("t1", SPACE), text_block("t1", "c1", "one"));
    map.insert(Pointer::block("t2", SPACE), text_block("t2", "c2", "two"));
    // Drop a page block after the block inside the second column: it joins that column.
    let into = actions::drop_blocks(&map, &ctx, &["other"], "t2", actions::DropSide::After).unwrap();
    into.apply(&mut map).unwrap();
    assert_eq!(map.block("other").unwrap().parent_id(), Some("c2"));
    assert_eq!(map.block("c2").unwrap().content_ids().collect::<Vec<_>>(), ["t2", "other"]);
    assert_eq!(map.block("root").unwrap().content_ids().collect::<Vec<_>>(), ["list"]);
    // Moving the only block out of the first column empties and removes it; the sole
    // remaining column unwraps in the column_list's place.
    let out = actions::drop_blocks(&map, &ctx, &["t1"], "list", actions::DropSide::Before).unwrap();
    assert!(out.follow_up.is_empty());
    out.apply(&mut map).unwrap();
    assert!(!map.block("list").unwrap().alive());
    assert!(!map.block("c1").unwrap().alive());
    assert!(!map.block("c2").unwrap().alive());
    assert_eq!(
        map.block("root").unwrap().content_ids().collect::<Vec<_>>(),
        ["t1", "t2", "other"]
    );
    for id in ["t1", "t2", "other"] {
        assert_eq!(map.block(id).unwrap().parent_id(), Some("root"));
    }
}
