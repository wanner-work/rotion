use super::*;

#[test]
fn focus_title_requests_keyboard_focus_on_mount() {
    let mut s = state();
    s.editor.focus_title();
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    for _ in 0..3 {
        rt.frame(0.02);
    }
    send(&mut rt, Key::Text("X".into()), Mods::default());
    assert_eq!(value(&rt.state, "page"), "XTitle");
}
#[test]
fn restored_scroll_is_applied_on_mount() {
    let mut s = state();
    let ids: Vec<String> = (0..40).map(|i| format!("r{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &refs),
    );
    for id in &ids {
        s.records.insert(
            Pointer::block(id.as_str(), "space"),
            editable(id, "text", "Text", &[]),
        );
    }
    s.editor.set_scroll_y(300.0);
    let mut rt = Runtime::new(s, view, (1000.0, 250.0), Env::new(false, 1.0));
    for _ in 0..4 {
        rt.frame(0.02);
    }
    assert!(
        rt.state.editor.scroll_y() > 200.0,
        "{}",
        rt.state.editor.scroll_y()
    );
    assert!(
        rt.presented("text-r0")
            .is_none_or(|(rect, _)| rect[1] + rect[3] < 0.0),
        "{:?}",
        rt.presented("text-r0")
    );
}
#[test]
fn tab_and_shift_tab_move_block_without_changing_id() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "next", &[]),
    );
    s.editor.selection = Some(input::Selection::caret("next".into(), 0));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    send(&mut rt, Key::Tab, Mods::default());
    assert_eq!(
        rt.state.records.block("next").unwrap().parent_id(),
        Some("block")
    );
    send(
        &mut rt,
        Key::Tab,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        rt.state.records.block("next").unwrap().parent_id(),
        Some("page")
    );
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "listRemove"))));
}
#[test]
fn bold_at_caret_applies_to_subsequent_typing() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    send(
        &mut rt,
        Key::Command('b'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    send(&mut rt, Key::Text("Z".into()), Mods::default());
    assert_eq!(value(&rt.state, "block"), "abcZ");
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| s.range == (3..4) && s.mark == notion_model::Mark::Bold)
    );
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "abc");
}
#[test]
fn enter_over_cross_block_selection_is_single_undo_step() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "def", &[]),
    );
    s.editor.selection = Some(input::Selection::Cross {
        anchor_block: "block".into(),
        anchor: 1,
        focus_block: "next".into(),
        focus: 2,
    });
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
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
    assert_eq!(ids.len(), 2);
    assert_eq!(value(&rt.state, "block"), "a");
    assert_eq!(value(&rt.state, &ids[1]), "f");
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "abc");
    assert_eq!(value(&rt.state, "next"), "def");
}
#[test]
fn command_option_two_turns_block_into_heading() {
    let mut rt = setup();
    send(
        &mut rt,
        Key::Command('2'),
        Mods {
            cmd: true,
            alt: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        rt.state.records.block("block").unwrap().block_type(),
        "sub_header"
    );
}
#[test]
fn slash_menu_item_can_be_clicked() {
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
    let (x, y) = rt.find("slash-item-sub_header").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    let id = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .next()
        .unwrap();
    assert_eq!(
        rt.state.records.block(id).unwrap().block_type(),
        "sub_header"
    );
}
