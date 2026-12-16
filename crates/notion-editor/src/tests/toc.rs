//! Table of contents: heading collection, indentation, slash insertion, floating
//! visibility and clicking entries (opening closed toggles, no caret change).
use super::*;
use crate::render::{toc_float, toc_view};
use notion_model::actions;
use notion_ui::Pal;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};

fn rec(id: &str, kind: &str, parent: &str, text: &str, content: &[&str], format: Value) -> Record {
    let mut crdt = CrdtText::empty();
    if !text.is_empty() {
        crdt.insert_text(&ClientId::new(), 0, text).unwrap();
    }
    Record::new(
        json!({
            "id": id, "type": kind, "space_id": "space", "parent_id": parent,
            "parent_table": "block", "alive": true, "format": format,
            "properties": {"title": [[text]]}, "content": content,
            "crdt_data": crdt.to_data(), "crdt_format_version": 1,
        }),
        None,
    )
}

fn map_with(blocks: Vec<Record>) -> RecordMap {
    let mut records = RecordMap::new();
    for block in blocks {
        let id = block.value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(&id, "space"), block);
    }
    records
}

fn toc_page(format: Value, content: &[&str], extra: Vec<Record>) -> RecordMap {
    let mut blocks = vec![
        rec("page", "page", "space", "Title", content, format),
        rec("toc", "table_of_contents", "page", "", &[], json!({"block_color": "gray"})),
    ];
    blocks.extend(extra);
    map_with(blocks)
}

#[test]
fn headings_are_collected_in_document_order_through_columns_and_closed_toggles() {
    let mut dead = rec("dead", "header", "page", "Deleted", &[], json!({}));
    dead.value["alive"] = json!(false);
    let records = map_with(vec![
        rec(
            "page",
            "page",
            "space",
            "Title",
            &["h1", "para", "columns", "toggle", "nested-page", "dead"],
            json!({}),
        ),
        rec("h1", "header", "page", "One", &[], json!({})),
        rec("para", "text", "page", "Paragraph", &[], json!({})),
        rec("columns", "column_list", "page", "", &["col1", "col2"], json!({})),
        rec("col1", "column", "columns", "", &["h2"], json!({"column_ratio": 0.5})),
        rec("col2", "column", "columns", "", &["callout"], json!({"column_ratio": 0.5})),
        rec("h2", "sub_header", "col1", "Two", &[], json!({})),
        rec("callout", "callout", "col2", "", &["h3"], json!({})),
        rec("h3", "sub_sub_header", "callout", "Three", &[], json!({})),
        rec("toggle", "toggle", "page", "Toggle", &["h4"], json!({})),
        rec("h4", "header_4", "toggle", "Four", &[], json!({})),
        rec("nested-page", "page", "page", "Child", &["child-h"], json!({})),
        rec("child-h", "header", "nested-page", "Child heading", &[], json!({})),
        dead,
    ]);
    let list = toc_view::headings(&records, "page");
    assert_eq!(
        list.iter().map(|h| (h.id.as_str(), h.text.as_str(), h.level)).collect::<Vec<_>>(),
        [
            ("h1", "One", 0),
            ("h2", "Two", 1),
            ("h3", "Three", 2),
            ("h4", "Four", 3),
        ],
        "page title and child page excluded; columns and closed toggles included"
    );
    assert_eq!(
        list.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
        ["h1", "h2", "h3", "h4"],
        "document order is pre-order"
    );
}

#[test]
fn toc_indentation_is_relative_to_the_shallowest_heading() {
    let headings = |levels: &[u8]| -> Vec<toc_view::Heading> {
        levels
            .iter()
            .enumerate()
            .map(|(i, &level)| toc_view::Heading { id: format!("h{i}"), text: format!("H{i}"), level })
            .collect()
    };
    let depths = |levels: &[u8]| -> Vec<usize> {
        toc_view::entries(&headings(levels)).iter().map(|e| e.depth).collect()
    };
    assert_eq!(depths(&[0, 1, 2, 3]), [0, 1, 2, 3]);
    // H2/H3 only: H2 starts at the left edge, H3 is one level in.
    assert_eq!(depths(&[1, 2]), [0, 1]);
    // A gap skips an indent level per heading level difference.
    assert_eq!(depths(&[0, 2, 1]), [0, 2, 1]);
}

#[test]
fn slash_command_creates_a_table_of_contents_with_gray_format() {
    for query in ["toc", "contents", "outline"] {
        assert_eq!(
            crate::menus::matches(query)[0].kind,
            "table_of_contents",
            "slash menu finds it with {query:?}"
        );
    }
    let block = |id: &str, text: &str| {
        rec(id, "text", "page", text, &[], json!({}))
    };
    let mut records = map_with(vec![
        rec("page", "page", "space", "Title", &["empty", "turn"], json!({})),
        block("empty", "/toc"),
        block("turn", "Paragraph"),
    ]);
    let ctx = EditContext::new("space", "user", ClientId::new(), 0);
    let action = actions::slash_replace(&records, &ctx, "empty", 0..4, "table_of_contents").unwrap();
    let replacement = action.follow_up.first().expect("replacement transaction");
    let created = replacement
        .operations
        .iter()
        .find_map(|op| {
            (op.command == "set" && op.args["type"] == "table_of_contents")
                .then(|| op.pointer.id.clone())
        })
        .expect("set record of type table_of_contents");
    let format = replacement
        .operations
        .iter()
        .find(|op| op.command == "update" && op.path == ["format"] && op.args["block_color"] == "gray")
        .expect("format update sets block_color gray");
    assert_eq!(format.pointer.id, created);
    action.apply(&mut records).unwrap();
    let toc = records.block(&created).unwrap();
    assert_eq!(toc.block_type(), "table_of_contents");
    assert_eq!(toc.format()["block_color"], "gray");
    assert!(!records.block("empty").unwrap().alive(), "the typed block is replaced");

    let turned = actions::turn_into(&records, &ctx, "turn", "table_of_contents").unwrap();
    assert_eq!(turned.transaction.operations[0].args, json!({"type": "table_of_contents"}));
    assert!(turned.transaction.operations.iter().any(|op| op.command == "update" && op.args["block_color"] == "gray"));
}

#[test]
fn floating_toc_visibility_follows_setting_headings_and_width() {
    let shown = toc_page(json!({}), &["toc"], vec![]);
    assert!(toc_float::visible_for(&shown, "page", 2, 1280.0));
    assert!(!toc_float::visible_for(&shown, "page", 1, 1280.0), "fewer than two headings");
    assert!(!toc_float::visible_for(&shown, "page", 0, 1280.0));
    assert!(!toc_float::visible_for(&shown, "page", 2, 900.0), "the dashes would crowd the text column");
    assert!(!toc_float::wide_enough(0.0));

    let off = toc_page(
        json!({"page_floating_table_of_contents": {"state": "off"}}),
        &["toc"],
        vec![],
    );
    assert!(!toc_float::visible_for(&off, "page", 5, 1280.0), "page setting off hides it");

    let minimal = toc_page(
        json!({"page_floating_table_of_contents": {"state": "minimal"}}),
        &["toc"],
        vec![],
    );
    assert!(toc_float::visible_for(&minimal, "page", 5, 1280.0));
}

#[test]
fn floating_toc_current_section_is_the_last_heading_above_a_third_of_the_viewport() {
    let entries: Vec<toc_view::Entry> = ["a", "b", "c"]
        .iter()
        .map(|id| toc_view::Entry { id: (*id).into(), text: (*id).into(), depth: 0 })
        .collect();
    let offsets = FxHashMap::from_iter([("a".to_owned(), 100.0), ("b".to_owned(), 500.0), ("c".to_owned(), 900.0)]);
    assert_eq!(toc_float::current_section(&entries, &offsets, 0.0, 900.0), Some(0));
    assert_eq!(toc_float::current_section(&entries, &offsets, 400.0, 900.0), Some(1));
    assert_eq!(toc_float::current_section(&entries, &offsets, 800.0, 900.0), Some(2));
    let empty = FxHashMap::default();
    assert_eq!(toc_float::current_section(&entries, &empty, 800.0, 900.0), None);
}

#[test]
fn toc_block_renders_rows_hint_and_clicking_scrolls_without_changing_the_caret() {
    let records = toc_page(
        json!({}),
        &["toc", "h1", "toggle"],
        vec![
            rec("h1", "header", "page", "Overview", &[], json!({})),
            rec("toggle", "toggle", "page", "Advanced", &["h3"], json!({})),
            rec("h3", "sub_sub_header", "toggle", "Inside the toggle", &[], json!({})),
        ],
    );
    let s = State {
        editor: Editor::new("page"),
        records,
        env: EditorEnvOwned {
            ctx: EditContext::new("space", "user", ClientId::new(), 0),
            toggles_open: FxHashSet::default(),
            read_only: false,
        },
    };
    let view = |s: &State, cx: &mut Cx<State>| {
        let env = EditorEnv {
            ctx: &s.env.ctx,
            toggles_open: &s.env.toggles_open,
            read_only: s.env.read_only,
        };
        s.editor.view(&s.records, &env, Pal::from_cx(cx), cx, lens)
    };
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find("toc-item-h1").is_some(), "the TOC lists pages headings");
    assert!(rt.find("toc-item-h3").is_some(), "closed toggle headings are listed too");
    assert!(rt.find("text-toc").is_none(), "no editable text row / placeholder");
    let (x, y) = rt.find("toc-item-h3").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    assert!(rt.state.editor.selection.is_none(), "clicking a TOC entry leaves the caret alone");
    assert!(rt.state.editor.effects.iter().any(|effect| matches!(
        effect,
        EditorEffect::SetToggle { block_id, open: true } if block_id == "toggle"
    )), "the closed toggle around the heading opens");
    assert_eq!(
        rt.state.editor.pending_scroll_to.borrow().as_ref().map(|(id, _)| id.as_str()),
        Some("h3"),
        "scrolls to the heading once the toggle is open"
    );

    // An empty page's TOC shows Notion's hint instead of rows.
    let empty = State {
        editor: Editor::new("page"),
        records: map_with(vec![
            rec("page", "page", "space", "Title", &["toc"], json!({})),
            rec("toc", "table_of_contents", "page", "", &[], json!({"block_color": "gray"})),
        ]),
        env: EditorEnvOwned {
            ctx: EditContext::new("space", "user", ClientId::new(), 0),
            toggles_open: FxHashSet::default(),
            read_only: false,
        },
    };
    let view = |s: &State, cx: &mut Cx<State>| {
        let env = EditorEnv { ctx: &s.env.ctx, toggles_open: &s.env.toggles_open, read_only: s.env.read_only };
        s.editor.view(&s.records, &env, Pal::from_cx(cx), cx, lens)
    };
    let mut rt = Runtime::new(empty, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find("toc-hint-toc").is_some(), "empty TOC shows the hint");
}

#[test]
fn slash_menu_entry_replaces_an_empty_text_block_with_a_toc_block() {
    let mut s = state();
    s.records.insert(Pointer::block("block", "space"), editable("block", "text", "", &[]));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    for c in "/toc".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert!(rt.find("slash-item-table_of_contents").is_some(), "the slash menu lists Table of contents");
    send(&mut rt, Key::Enter, Mods::default());
    let ids: Vec<String> = rt.state.records.block("page").unwrap().content_ids().map(str::to_owned).collect();
    let toc = rt.state.records.block(&ids[0]).unwrap();
    assert_eq!(toc.block_type(), "table_of_contents");
    assert_eq!(toc.format()["block_color"], "gray");
    assert!(!rt.state.records.block("block").unwrap().alive());
}