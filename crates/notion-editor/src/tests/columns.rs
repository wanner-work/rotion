//! Columns: flattening, rendering side by side, editing inside a column and slash insert.
use super::*;

fn rec(id: &str, kind: &str, parent: &str, text: &str, content: &[&str], format: serde_json::Value) -> Record {
    let mut crdt = CrdtText::empty();
    if !text.is_empty() {
        crdt.insert_text(&ClientId::new(), 0, text).unwrap();
    }
    Record::new(
        json!({"id":id,"type":kind,"space_id":"space","parent_id":parent,"parent_table":"block","alive":true,
            "properties":{"title":[[text]]},"content":content,"format":format,"crdt_data":crdt.to_data(),"crdt_format_version":1}),
        None,
    )
}

fn columns_state(blocks: Vec<(&str, &str, &str, &str, Vec<&str>, serde_json::Value)>, top: &[&str]) -> State {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", top));
    for (id, kind, parent, text, content, format) in blocks {
        s.records.insert(Pointer::block(id, "space"), rec(id, kind, parent, text, &content, format));
    }
    s
}

fn two_columns() -> State {
    columns_state(
        vec![
            ("list", "column_list", "page", "", vec!["c1", "c2"], json!({})),
            ("c1", "column", "list", "", vec!["a"], json!({"column_ratio": 0.5})),
            ("c2", "column", "list", "", vec!["c"], json!({"column_ratio": 0.5})),
            ("a", "text", "c1", "Left column", vec![], json!({})),
            ("c", "text", "c2", "Right column", vec![], json!({})),
        ],
        &["list"],
    )
}

fn open(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

fn press(rt: &mut Runtime<State>, key: Key) {
    send(rt, key, Mods::default());
}

fn children(s: &State, id: &str) -> Vec<String> {
    s.records.block(id).unwrap().content_ids().map(str::to_owned).collect()
}

fn caret(s: &State) -> Option<(String, usize)> {
    match &s.editor.selection {
        Some(input::Selection::Text { block, focus, .. }) => Some((block.clone(), *focus)),
        _ => None,
    }
}

#[test]
fn render_finds_rows_in_both_columns_side_by_side() {
    let mut rt = open(two_columns());
    let left = rt.find("text-a").expect("left column row");
    let right = rt.find("text-c").expect("right column row");
    assert!(rt.find("column-c1").is_some());
    assert!(rt.find("column-c2").is_some());
    assert!(right.0 > left.0 + 150.0, "right column sits beside the left one: {left:?} {right:?}");
    assert!((right.1 - left.1).abs() < 2.0, "columns are top aligned: {left:?} {right:?}");
}

#[test]
fn enter_inside_a_column_creates_the_next_block_in_that_column() {
    let mut rt = open(two_columns());
    click(&mut rt, "text-a");
    press(&mut rt, Key::End);
    press(&mut rt, Key::Enter);
    assert_eq!(children(&rt.state, "page"), ["list"]);
    assert_eq!(children(&rt.state, "list"), ["c1", "c2"]);
    let inside = children(&rt.state, "c1");
    assert_eq!(inside.len(), 2, "Enter stays inside the column: {inside:?}");
    let new_block = inside[1].clone();
    assert_eq!(rt.state.records.block(&new_block).unwrap().parent_id(), Some("c1"));
    press(&mut rt, Key::Text("next".into()));
    assert_eq!(value(&rt.state, &new_block), "next");
    assert_eq!(caret(&rt.state), Some((new_block, 4)));
    assert_eq!(value(&rt.state, "a"), "Left column");
}

#[test]
fn backspace_at_start_of_a_column_does_not_merge_into_the_left_column() {
    let mut rt = open(two_columns());
    click(&mut rt, "text-c");
    press(&mut rt, Key::Home);
    press(&mut rt, Key::Backspace);
    assert_eq!(value(&rt.state, "a"), "Left column");
    assert_eq!(value(&rt.state, "c"), "Right column");
    assert_eq!(children(&rt.state, "list"), ["c1", "c2"]);
    assert!(rt.state.records.block("c1").unwrap().alive());
    assert!(rt.state.records.block("c2").unwrap().alive());
}

#[test]
fn deleting_the_last_block_of_a_column_unwraps_the_remaining_one() {
    let mut rt = open(two_columns());
    click(&mut rt, "text-a");
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::Blocks(vec!["a".into()]));
    });
    rt.frame(0.0);
    press(&mut rt, Key::Backspace);
    assert_eq!(children(&rt.state, "page"), ["c"]);
    assert!(!rt.state.records.block("list").unwrap().alive());
    assert!(!rt.state.records.block("c1").unwrap().alive());
    assert!(!rt.state.records.block("c2").unwrap().alive());
    assert_eq!(rt.state.records.block("c").unwrap().parent_id(), Some("page"));
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Mods::default() });
    assert_eq!(children(&rt.state, "page"), ["list"]);
    assert!(rt.state.records.block("list").unwrap().alive());
    assert!(rt.state.records.block("c1").unwrap().alive());
    assert!(rt.state.records.block("c2").unwrap().alive());
}

#[test]
fn slash_two_columns_creates_notions_structure_and_caret_in_first_column() {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &["block"]));
    s.records.insert(Pointer::block("block", "space"), editable("block", "text", "", &[]));
    let mut rt = open(s);
    click(&mut rt, "text-block");
    send(&mut rt, Key::Text("/2 columns".into()), Mods::default());
    assert!(rt.find("slash-item-columns_2").is_some(), "the slash menu offers 2 columns");
    press(&mut rt, Key::Enter);
    let top = children(&rt.state, "page");
    assert_eq!(top.len(), 1);
    let list = top[0].clone();
    assert_eq!(rt.state.records.block(&list).unwrap().block_type(), "column_list");
    let cols = children(&rt.state, &list);
    assert_eq!(cols.len(), 2);
    for col in &cols {
        assert_eq!(rt.state.records.block(col).unwrap().block_type(), "column");
        let inside = children(&rt.state, col);
        assert_eq!(inside.len(), 1);
        assert_eq!(rt.state.records.block(&inside[0]).unwrap().block_type(), "text");
        assert_eq!(rt.state.records.block(&inside[0]).unwrap().parent_id(), Some(col.as_str()));
    }
    let first = children(&rt.state, &cols[0])[0].clone();
    assert_eq!(caret(&rt.state), Some((first, 0)));
    assert!(rt.state.records.block("block").is_none_or(|b| !b.alive() || b.parent_id() == Some("page")));
}

#[test]
fn dragging_the_gap_resizes_both_neighbours_and_undo_restores_them() {
    let mut rt = open(two_columns());
    let (x, y) = rt.find("column-resize-c1-c2").expect("resize handle in the gap");
    rt.pointer_move(x, y);
    rt.frame(0.02);
    rt.pointer_down(x, y);
    rt.frame(0.02);
    for step in 1..=4 {
        rt.pointer_move(x + 15.0 * step as f32, y);
        rt.frame(0.03);
    }
    rt.pointer_up(x + 60.0, y);
    rt.frame(0.06);
    let r1 = rt.state.records.block("c1").unwrap().format()["column_ratio"].as_f64().unwrap();
    let r2 = rt.state.records.block("c2").unwrap().format()["column_ratio"].as_f64().unwrap();
    assert!(r1 > 0.55, "left column grew: {r1}");
    assert!(r2 < 0.45, "right column shrank: {r2}");
    assert!((r1 + r2 - 1.0).abs() < 1e-6);
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Mods::default() });
    let r1 = rt.state.records.block("c1").unwrap().format()["column_ratio"].as_f64().unwrap();
    let r2 = rt.state.records.block("c2").unwrap().format()["column_ratio"].as_f64().unwrap();
    assert!((r1 - 0.5).abs() < 1e-6 && (r2 - 0.5).abs() < 1e-6, "undo restores ratios: {r1} {r2}");
}
