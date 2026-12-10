use super::*;
use notion_model::{ClientId, CrdtText, Pointer, Record};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
mod word_drag;
mod blocks;
mod clipboard;
mod table;
mod icon;
struct State {
    editor: Editor,
    records: RecordMap,
    env: EditorEnvOwned,
}
fn editable(id: &str, kind: &str, text: &str, content: &[&str]) -> Record {
    let mut crdt = CrdtText::empty();
    if !text.is_empty() {
        crdt.insert_text(&ClientId::new(), 0, text).unwrap();
    }
    Record::new(
        json!({"id":id,"type":kind,"space_id":"space","parent_id":"page","parent_table":"block","alive":true,"properties":{"title":[[text]]},"content":content,"crdt_data":crdt.to_data(),"crdt_format_version":1}),
        None,
    )
}
fn state() -> State {
    let mut records = RecordMap::new();
    records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block"]),
    );
    records.insert(
        Pointer::block("block", "space"),
        editable("block", "text", "abc", &[]),
    );
    State {
        editor: Editor::new("page"),
        records,
        env: EditorEnvOwned {
            ctx: EditContext::new("space", "user", ClientId::new(), 0),
            toggles_open: FxHashSet::default(),
            read_only: false,
        },
    }
}
fn lens(s: &mut State) -> EditorMut<'_> {
    EditorMut {
        editor: &mut s.editor,
        records: &mut s.records,
        env: s.env.clone(),
    }
}
fn view(s: &State, cx: &mut Cx<State>) -> El {
    let env = EditorEnv {
        ctx: &s.env.ctx,
        toggles_open: &s.env.toggles_open,
        read_only: s.env.read_only,
    };
    s.editor
        .view(&s.records, &env, notion_ui::Pal::from_cx(cx), cx, lens)
}
fn setup() -> Runtime<State> {
    let mut rt = Runtime::new(state(), view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt
}
fn send(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(0.02);
}
fn value(s: &State, id: &str) -> String {
    s.records.block(id).unwrap().crdt().unwrap().visible_text()
}
#[test]
fn typing_emits_insert_and_undo_redo_restores() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    send(&mut rt, Key::Text("x".into()), Mods::default());
    assert_eq!(value(&rt.state, "block"), "abcx");
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:false } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "insertText"))));
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "abc");
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "abcx");
}
#[test]
fn enter_splits_then_backspace_merges() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    send(&mut rt, Key::Enter, Mods::default());
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "listAfter"))));
    send(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
    assert_eq!(value(&rt.state, "block"), "abc");
}
#[test]
fn goal_column_survives_short_and_empty_blocks() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable(
            "page",
            "page",
            "Title",
            &["block", "short", "empty", "long"],
        ),
    );
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "text", "abcdefghijklmnop", &[]),
    );
    s.records.insert(
        Pointer::block("short", "space"),
        editable("short", "text", "abc", &[]),
    );
    s.records.insert(
        Pointer::block("empty", "space"),
        editable("empty", "text", "", &[]),
    );
    s.records.insert(
        Pointer::block("long", "space"),
        editable("long", "text", "abcdefghijklmnop", &[]),
    );
    s.editor.selection = Some(input::Selection::caret("block".into(), 12));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    for _ in 0..3 {
        send(&mut rt, Key::Down, Mods::default());
    }
    assert_eq!(
        rt.state.editor.selection,
        Some(input::Selection::caret("long".into(), 12))
    );
    for _ in 0..3 {
        send(&mut rt, Key::Up, Mods::default());
    }
    assert_eq!(
        rt.state.editor.selection,
        Some(input::Selection::caret("block".into(), 12))
    );
}
#[test]
fn layout_matches_presented_geometry() {
    let rt = setup();
    let shown = rt.text_flow("text-block").unwrap();
    let cache = rt.state.editor.layouts.borrow();
    let layout = &cache.get("block").unwrap().layout;
    let painted =
        shown
            .layout
            .view()
            .caret(2, rune::text::parley::Affinity::Downstream, shown.scale);
    let measured = layout
        .view()
        .caret(2, rune::text::parley::Affinity::Downstream, shown.scale);
    assert!((painted.x0 - measured.x0).abs() < 0.01);
    assert!((painted.y0 - measured.y0).abs() < 0.01);
}
#[test]
fn markdown_heading_produces_update_and_delete() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("#".into()), Mods::default());
    send(&mut rt, Key::Text(" ".into()), Mods::default());
    assert_eq!(
        rt.state.records.block("block").unwrap().block_type(),
        "header"
    );
    assert_eq!(value(&rt.state, "block"), "");
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "deleteText"))));
}
#[test]
fn shift_selection_crosses_blocks_and_replacement_is_atomic_and_undoable() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "def", &[]),
    );
    s.editor.selection = Some(input::Selection::caret("block".into(), 2));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    for _ in 0..4 {
        send(&mut rt, Key::Right, shift);
    }
    // Leaving the block selects whole blocks, like Notion.
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block", "next"]),
        "{:?}",
        rt.state.editor.selection
    );
    // A cross-block text range (still produced by e.g. paste flows) replaces atomically.
    rt.state.editor.selection = Some(input::Selection::Cross {
        anchor_block: "block".into(),
        anchor: 2,
        focus_block: "next".into(),
        focus: 2,
    });
    send(&mut rt, Key::Text("X".into()), Mods::default());
    assert_eq!(value(&rt.state, "block"), "abXf");
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        value(&rt.state, "block"),
        "abc",
        "{:?}",
        rt.state
            .editor
            .effects
            .iter()
            .filter_map(|e| if let EditorEffect::Toast(m) = e {
                Some(m)
            } else {
                None
            })
            .collect::<Vec<_>>()
    );
    assert_eq!(value(&rt.state, "next"), "def");
}
#[test]
fn slash_heading_replaces_block_and_emits_two_transactions() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    for c in "/h2".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert!(rt.find("slash-menu").is_some());
    send(&mut rt, Key::Enter, Mods::default());
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids.len(), 1);
    assert_ne!(ids[0], "block");
    assert_eq!(
        rt.state.records.block(&ids[0]).unwrap().block_type(),
        "sub_header"
    );
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.len() == 2)));
}
#[test]
fn enter_midpoint_split_and_undo() {
    let mut rt = setup();
    rt.update(|s, _| s.editor.selection = Some(input::Selection::caret("block".into(), 1)));
    rt.frame(0.0);
    send(&mut rt, Key::Enter, Mods::default());
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(value(&rt.state, "block"), "a");
    assert_eq!(value(&rt.state, &ids[1]), "bc");
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    // Undo merges the split-off slice back (captured merge shape).
    assert_eq!(value(&rt.state, "block"), "abc");
    assert!(!rt.state.records.block("page").unwrap().content_ids().any(|id| id == ids[1]));
    assert!(!rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Toast(_))));
}
#[test]
fn ime_preedit_is_uncommitted_then_commit_emits_insert() {
    let mut rt = setup();
    rt.update(|s, tx| {
        lens(s).on_ime(&rune::Ime::Preedit("かな".into(), Some((6, 6)), vec![]), tx);
    });
    rt.frame(0.0);
    assert_eq!(value(&rt.state, "block"), "abc");
    assert!(
        rt.elements()
            .iter()
            .any(|el| el.key.as_deref() == Some("text-block")
                && el.text.as_ref().is_some_and(|s| s.contains("かな")))
    );
    rt.update(|s, tx| {
        lens(s).on_ime(&rune::Ime::Commit("家".into()), tx);
    });
    rt.frame(0.0);
    assert!(value(&rt.state, "block").contains("家"));
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, .. } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "insertText"))));
}
#[test]
fn nonempty_backspace_merge_undo() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "def", &[]),
    );
    s.editor.selection = Some(input::Selection::caret("next".into(), 0));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    send(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(value(&rt.state, "block"), "abcdef");
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        value(&rt.state, "block"),
        "abc",
        "{:?}",
        rt.state
            .editor
            .effects
            .iter()
            .filter_map(|e| if let EditorEffect::Toast(m) = e {
                Some(m)
            } else {
                None
            })
            .collect::<Vec<_>>()
    );
    assert_eq!(value(&rt.state, "next"), "def");
}
#[test]
fn clicks_and_editing_keys_reach_the_activity_log_without_text() {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &["block", "next"]));
    s.records.insert(Pointer::block("next", "space"), editable("next", "text", "def", &[]));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-next").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt.state.editor.selection = Some(input::Selection::caret("next".into(), 0));
    send(&mut rt, Key::Text("x".into()), Mods::default());
    rt.state.editor.selection = Some(input::Selection::caret("next".into(), 0));
    send(&mut rt, Key::Backspace, Mods::default());
    let log = rt.state.editor.drain_activity();
    assert!(log[0].starts_with("Clicked into text block …next at "), "{log:?}");
    assert_eq!(log[1], "Pressed Backspace in text block …next at 0 of 4", "{log:?}");
    assert_eq!(log.len(), 2, "typed characters stay out: {log:?}");
    assert!(rt.state.editor.drain_activity().is_empty());
}
#[test]
fn bold_selection_emits_annotation() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        })
    });
    rt.frame(0.0);
    send(
        &mut rt,
        Key::Command('b'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|span| matches!(span.mark, notion_model::Mark::Bold))
    );
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "addAnnotation"))));
}
#[test]
fn time_groups_end_after_750ms_even_if_typing_continuously() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    for _ in 0..6 {
        send(&mut rt, Key::Text("x".into()), Mods::default());
        rt.frame(0.2);
    }
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    let remaining = value(&rt.state, "block");
    assert!(remaining.len() > 3 && remaining.len() < 9, "{remaining}");
}
#[test]
fn drag_between_text_blocks_selects_across() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "def", &[]),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-block").unwrap();
    let (x2, y2) = rt.find("text-next").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_move(x2, y2);
    rt.frame(0.01);
    rt.frame(0.01);
    rt.frame(0.01);
    rt.pointer_up(x2, y2);
    rt.frame(0.01);
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block", "next"]),
        "{:?}",
        rt.state.editor.selection
    );
    // Back into the anchor block: text selection again.
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_move(x2, y2);
    rt.frame(0.01);
    rt.pointer_move(x + 4.0, y);
    rt.frame(0.01);
    rt.frame(0.01);
    rt.pointer_up(x + 4.0, y);
    rt.frame(0.01);
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Text { block, .. }) if block == "block"),
        "{:?}",
        rt.state.editor.selection
    );
}
#[test]
fn empty_list_enter_keeps_id_and_turns_to_text() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "bulleted_list", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.state.records.block("block").unwrap().block_type(),
        "text"
    );
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .collect::<Vec<_>>(),
        ["block"]
    );
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "update" && o.args["type"] == "text"))));
}
fn nested_state() -> State {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "after"]),
    );
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "toggle", "abc", &["kid"]),
    );
    let mut kid = editable("kid", "text", "child", &[]);
    kid.value["parent_id"] = json!("block");
    s.records.insert(Pointer::block("kid", "space"), kid);
    s.records.insert(
        Pointer::block("after", "space"),
        editable("after", "text", "def", &[]),
    );
    s.env.toggles_open.insert("block".into());
    s
}
fn drag(rt: &mut Runtime<State>, from: &str, to: &str) {
    let (x, y) = rt.find(from).unwrap();
    let (x2, y2) = rt.find(to).unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_move(x2, y2);
    rt.frame(0.01);
    rt.frame(0.01);
    rt.pointer_up(x2, y2);
    rt.frame(0.01);
}
#[test]
fn nested_block_selection_lifts_to_common_parent_like_notion() {
    let mut rt = Runtime::new(nested_state(), view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    // From a toggle's child out to the next block: the toggle (with its child) and that block.
    drag(&mut rt, "text-kid", "text-after");
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block", "after"]),
        "{:?}",
        rt.state.editor.selection
    );
    // From a block into its own child: just that block.
    drag(&mut rt, "text-block", "text-kid");
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block"]),
        "{:?}",
        rt.state.editor.selection
    );
    // Shift+Down from the selected toggle skips its child.
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    send(&mut rt, Key::Down, Mods { shift: true, ..Mods::default() });
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block", "after"]),
        "{:?}",
        rt.state.editor.selection
    );
}
#[test]
fn open_toggle_enter_adds_first_child() {
    let mut s = state();
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "toggle", "abc", &[]),
    );
    s.env.toggles_open.insert("block".into());
    s.editor.selection = Some(input::Selection::caret("block".into(), 3));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "listBefore" && o.pointer.id == "block"))));
}
#[test]
fn select_all_twice_on_empty_block_selects_top_level() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    let mods = Mods {
        cmd: true,
        ..Mods::default()
    };
    send(&mut rt, Key::Command('a'), mods);
    send(&mut rt, Key::Command('a'), mods);
    assert_eq!(
        rt.state.editor.selection,
        Some(input::Selection::Blocks(vec!["block".into()]))
    );
}
#[test]
fn dragging_at_viewport_edge_scrolls_and_reports_offset() {
    let mut s = state();
    let ids: Vec<String> = (0..40).map(|i| format!("row{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &refs),
    );
    for id in &ids {
        s.records.insert(
            Pointer::block(id.as_str(), "space"),
            editable(id, "text", "Test text", &[]),
        );
    }
    let mut rt = Runtime::new(s, view, (1000.0, 250.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-row0").unwrap();
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_move(x, 245.0);
    rt.frame(0.02);
    for _ in 0..8 {
        rt.update(|s, tx| {
            s.editor.poll(tx, lens);
        });
        rt.frame(0.02);
    }
    assert!(
        rt.state.editor.scroll_y() > 0.0,
        "{}",
        rt.state.editor.scroll_y()
    );
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Cross { focus_block, .. }) if focus_block != "row0")
            || matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids.len() > 1),
        "{:?}",
        rt.state.editor.selection
    );
    rt.pointer_up(x, 245.0);
    rt.frame(0.02);
}
#[test]
fn inline_bold_markdown_and_typography() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    for c in "**bold**".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(value(&rt.state, "block"), "bold");
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|span| matches!(span.mark, notion_model::Mark::Bold))
    );
    send(&mut rt, Key::Text("-".into()), Mods::default());
    send(&mut rt, Key::Text("-".into()), Mods::default());
    assert_eq!(value(&rt.state, "block"), "bold—");
}
#[test]
fn undo_inline_markdown_restores_delimiters() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    for c in "**bold**".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        value(&rt.state, "block"),
        "**bold**",
        "{:?}",
        rt.state
            .editor
            .effects
            .iter()
            .filter_map(|e| if let EditorEffect::Toast(m) = e {
                Some(m)
            } else {
                None
            })
            .collect::<Vec<_>>()
    );
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "bold");
}

mod more;

#[test]
fn nested_slice_allows_typing_deleting_and_formatting() {
    let root = "root-ti,\"start\",\"end\"";
    let child = "source-ti,[\"client\",10],\"end\"";
    let data = json!({"title":{"r":root,"n":{
        (root):{"s":{"x":"root-ti","l":"","i":[{"t":"s"},{"t":"e"}]},"c":[child]},
        (child):{"s":{"x":"source-ti","l":"l","i":[
            {"t":"p","i":["client",10],"o":["old",2]},
            {"t":"t","i":["old",3],"o":["old",2],"l":3,"c":"abc"},{"t":"e"}]},"c":[]}
    }}});
    let mut rt = setup();
    rt.update(|s, _| {
        let mut record = editable("block", "text", "abc", &[]);
        record.value["crdt_data"] = data.clone();
        s.records.insert(Pointer::block("block", "space"), record);
        s.editor.selection = Some(input::Selection::caret("block".into(), 3));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("x".into()), Mods::default());
    assert_eq!(value(&rt.state, "block"), "abcx");
    send(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(value(&rt.state, "block"), "abc");
    rt.update(|s, _| s.editor.selection = Some(input::Selection::Text { block: "block".into(), anchor: 0, focus: 3 }));
    rt.frame(0.0);
    let (x, y) = rt.find("toolbar-bold").unwrap();
    rt.pointer_down(x, y); rt.pointer_up(x, y); rt.frame(0.05);
    assert!(rt.state.records.block("block").unwrap().crdt().unwrap().spans().iter().any(|span| span.mark == notion_model::Mark::Bold));
    assert!(!rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Toast(m) if m.contains("nested text slices"))));
}

#[test]
fn typing_immediately_after_midpoint_split_uses_source_slice() {
    let mut rt = setup();
    rt.update(|s, _| s.editor.selection = Some(input::Selection::caret("block".into(), 1)));
    rt.frame(0.0);
    send(&mut rt, Key::Enter, Mods::default());
    let ids: Vec<_> = rt.state.records.block("page").unwrap().content_ids().map(str::to_owned).collect();
    send(&mut rt, Key::Text("X".into()), Mods::default());
    assert_eq!(value(&rt.state, &ids[1]), "Xbc");
    let args = rt.state.editor.effects.iter().rev().find_map(|effect| match effect {
        EditorEffect::Commit { transactions, .. } => transactions.iter().flat_map(|tx| &tx.operations).find(|op| op.command == "insertText").map(|op| &op.args),
        _ => None,
    }).unwrap();
    assert_eq!(args["searchLabel"], "");
    assert_eq!(args["prevItems"][0]["type"], "split");
}

#[test]
fn caret_is_shorter_than_the_line_and_keeps_an_ime_anchor() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    let caret = rt.presented("caret-block").expect("caret");
    assert_eq!(caret.0[3], 18.0);
    assert!(rt.find("ime-anchor-block").is_some());
}

#[test]
fn typing_restarts_the_blink_cooldown() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    let blink = |rt: &Runtime<State>| (0..10_000u64).find(|n| rt.find(&format!("caret-blink-block-{n}")).is_some());
    let before = blink(&rt);
    assert!(before.is_some());
    send(&mut rt, Key::Text("x".into()), Mods::default());
    let after = blink(&rt);
    assert!(after.is_some());
    assert_ne!(before, after);
}

#[test]
fn arrow_autoreplace_like_notion_and_undo_restores_raw() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    for c in "a <- b -> c => d <= e >= f != g <-> h... (c)".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(value(&rt.state, "block"), "a ← b → c ⇒ d ≤ e ≥ f ≠ g ↔ h… (c)");
    send(&mut rt, Key::Text(" ".into()), Mods::default());
    for c in "<-".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert!(value(&rt.state, "block").ends_with(" ←"));
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Mods::default() });
    assert!(value(&rt.state, "block").ends_with(" <-"), "{}", value(&rt.state, "block"));
}
#[test]
fn arrow_autoreplace_skips_code_blocks() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "code", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    for c in "a <- b -> c".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(value(&rt.state, "block"), "a <- b -> c");
}

#[test]
fn toggle_headings_from_markdown_and_slash_for_all_levels() {
    for (prefix, kind) in [("# ", "header"), ("## ", "sub_header"), ("### ", "sub_sub_header"), ("#### ", "header_4")] {
        let mut rt = setup();
        rt.update(|s, _| {
            s.records.insert(Pointer::block("block", "space"), editable("block", "text", "", &[]));
            s.editor.selection = Some(input::Selection::caret("block".into(), 0));
        });
        rt.frame(0.0);
        for c in format!("{prefix}> Title").chars() {
            send(&mut rt, Key::Text(c.to_string()), Mods::default());
        }
        let block = rt.state.records.block("block").unwrap();
        assert_eq!(block.block_type(), kind, "{prefix}");
        assert_eq!(block.format()["toggleable"].as_bool(), Some(true), "{prefix}");
        assert_eq!(value(&rt.state, "block"), "Title");
    }
    for (query, kind) in [("/toggle heading 1", "header"), ("/toggle heading 4", "header_4")] {
        let mut rt = setup();
        rt.update(|s, _| {
            s.records.insert(Pointer::block("block", "space"), editable("block", "text", "", &[]));
            s.editor.selection = Some(input::Selection::caret("block".into(), 0));
        });
        rt.frame(0.0);
        for c in query.chars() {
            send(&mut rt, Key::Text(c.to_string()), Mods::default());
        }
        send(&mut rt, Key::Enter, Mods::default());
        let id = rt.state.records.block("page").unwrap().content_ids().next().unwrap().to_owned();
        let block = rt.state.records.block(&id).unwrap();
        assert_eq!(block.block_type(), kind, "{query}");
        assert_eq!(block.format()["toggleable"].as_bool(), Some(true), "{query}");
    }
}

mod uploads;

mod menus_ui;
