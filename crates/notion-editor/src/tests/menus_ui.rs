use super::*;
use notion_model::Mark;

#[test]
fn toolbar_shows_current_block_and_still_opens_conversion_menu() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "bulleted_list", "abc", &[]),
        );
        s.editor.records_changed(&["block".into()]);
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        });
    });
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Bulleted list"))
    );
    let toolbar = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("selection-toolbar"))
        .unwrap();
    assert!(toolbar.rect[2] < 400.0, "toolbar should remain compact");
    let at = rt.find("toolbar-turn").unwrap();
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(0.02);
    assert!(rt.find("block-turn-header").is_some());
}

#[test]
fn toolbar_highlights_only_fully_formatted_selection() {
    let mut rt = setup();
    rt.update(|s, _| {
        let action = notion_model::actions::toggle_annotation(
            &s.records,
            &s.env.ctx,
            "block",
            0..2,
            &Mark::Bold,
        )
        .unwrap();
        action.apply(&mut s.records).unwrap();
        s.editor.records_changed(&["block".into()]);
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 2,
        });
    });
    rt.frame(0.0);
    let bold = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("toolbar-bold"))
        .unwrap();
    assert!(bold.fill.a > 0.0);
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        })
    });
    rt.frame(0.5);
    let bold = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("toolbar-bold"))
        .unwrap();
    assert_eq!(bold.fill.a, 0.0);
}

#[test]
fn slash_p_stays_compact_and_enter_creates_page() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.records_changed(&["block".into()]);
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("/".into()), Mods::default());
    send(&mut rt, Key::Text("p".into()), Mods::default());
    let elements = rt.elements();
    let results: Vec<_> = elements
        .iter()
        .filter_map(|e| {
            e.key
                .as_deref()
                .filter(|key| key.starts_with("slash-item-"))
        })
        .collect();
    assert_eq!(results.first().copied(), Some("slash-item-page"));
    assert!(results.contains(&"slash-item-text"));
    assert!(results.contains(&"slash-item-code"));
    assert!(
        elements
            .iter()
            .any(|e| e.key.as_deref() == Some("slash-item-page")
                && e.label.as_deref() == Some("Page: Create a sub-page."))
    );
    send(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state
            .editor
            .effects
            .iter()
            .any(|e| matches!(e, EditorEffect::OpenPage { .. }))
    );
}

#[test]
fn slash_catalog_has_bounded_height_and_keyboard_reveals_last_result() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.records_changed(&["block".into()]);
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("/".into()), Mods::default());
    let panel = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("slash-menu"))
        .unwrap();
    assert!(panel.rect[2] <= 220.0);
    assert!(panel.rect[3] <= 206.0);
    send(&mut rt, Key::Up, Mods::default());
    rt.frame(0.5);
    let last = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("slash-item-table"))
        .unwrap();
    assert!(
        last.visible[3] >= 27.0,
        "keyboard selection must scroll into view"
    );
    send(&mut rt, Key::Down, Mods::default());
    rt.frame(0.8);
    let first = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("slash-item-text"))
        .unwrap();
    assert!(first.visible[3] >= 27.0);
}

#[test]
fn bold_toggle_works_after_another_session_removed_formatting() {
    let mut rt = setup();
    rt.update(|s, _| {
        let mut text = CrdtText::with_identity("imported-text", "");
        let old = ClientId::from("old-session");
        text.insert_text(&old, 0, "abc").unwrap();
        text.add_annotation(&old, 0..3, &Mark::Bold).unwrap();
        text.remove_annotation(&old, 0..3, &Mark::Bold).unwrap();
        let mut record = editable("block", "text", "abc", &[]);
        record.value["crdt_data"] = text.to_data();
        s.records.insert(Pointer::block("block", "space"), record);
        s.editor.records_changed(&["block".into()]);
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        });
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
            .range_has_mark(&(0..3), &Mark::Bold)
            .unwrap()
    );
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(
        !rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .range_has_mark(&(0..3), &Mark::Bold)
            .unwrap()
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
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .range_has_mark(&(0..3), &Mark::Bold)
            .unwrap()
    );
    send(
        &mut rt,
        Key::Command('b'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(
        !rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .range_has_mark(&(0..3), &Mark::Bold)
            .unwrap()
    );
    assert_eq!(value(&rt.state, "block"), "abc");
}
