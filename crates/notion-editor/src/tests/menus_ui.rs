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
fn toolbar_conversion_menu_drops_from_its_button_and_keeps_the_toolbar() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        });
    });
    rt.frame(0.0);
    let at = rt.find("toolbar-turn").unwrap();
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(0.1);
    let rect = |rt: &mut Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    };
    let button = rect(&mut rt, "selection-toolbar").expect("the toolbar stays up while the menu is open");
    let menu = rect(&mut rt, "block-menu").expect("menu open");
    assert!(menu[1] >= button[1] + button[3], "the menu opens below the toolbar: {menu:?} {button:?}");
    assert!((menu[0] - button[0]).abs() < 0.5, "the menu is flush with the toolbar's left edge: {menu:?} {button:?}");
    let (x, y) = rt.find("block-turn-header").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.records.block("block").unwrap().block_type(), "header");
    assert!(rt.state.editor.block_menu.is_none());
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

fn open_handle_menu(rt: &mut Runtime<State>) {
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    let (gx, gy) = rt.find("gutter-handle-block").unwrap();
    rt.pointer_move(gx, gy);
    rt.frame(0.15);
    rt.pointer_down(gx, gy);
    rt.pointer_up(gx, gy);
    rt.frame(0.1);
}
fn rect_of(rt: &mut Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
}

#[test]
fn handle_click_selects_the_block_and_opens_the_menu_beside_it() {
    let mut rt = setup();
    open_handle_menu(&mut rt);
    assert!(matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block".to_owned()]));
    let menu = rect_of(&mut rt, "block-menu").expect("menu open");
    let handle = rect_of(&mut rt, "gutter-handle-block").unwrap();
    // Left of the handle, or right of it when the window has no room on the left.
    assert!(menu[0] + menu[2] <= handle[0] + 0.5 || menu[0] >= handle[0] + handle[2] - 0.5, "the menu opens beside the handle: {menu:?} {handle:?}");
    for key in ["block-menu-search", "block-menu-turn", "block-menu-color", "block-menu-copy-link", "block-menu-duplicate", "block-menu-delete"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Text")), "the block's type heads the menu");
}

#[test]
fn hovering_turn_into_opens_its_submenu() {
    let mut rt = setup();
    open_handle_menu(&mut rt);
    let (x, y) = rt.find("block-menu-turn").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.1);
    let sub = rect_of(&mut rt, "block-submenu").expect("submenu");
    let menu = rect_of(&mut rt, "block-menu").unwrap();
    assert!(sub[0] >= menu[0] + menu[2] - 0.5, "beside the menu: {sub:?} {menu:?}");
    let (x, y) = rt.find("block-turn-header").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.05);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.records.block("block").unwrap().block_type(), "header");
    assert!(rt.state.editor.block_menu.is_none());
    // Hovering Color instead shows the colours, Copy link closes any submenu.
    open_handle_menu(&mut rt);
    let (x, y) = rt.find("block-menu-color").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.1);
    assert!(rt.find("block-color-red_background").is_some());
    let (x, y) = rt.find("block-menu-copy-link").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.1);
    assert!(rt.find("block-submenu").is_none());
}

#[test]
fn block_menu_search_and_keyboard() {
    let mut rt = setup();
    open_handle_menu(&mut rt);
    for c in "head".chars() {
        rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        rt.frame(0.02);
    }
    assert_eq!(rt.state.editor.block_menu.as_ref().unwrap().query(), "head");
    assert!(rt.find("block-turn-header").is_some(), "matching block types are listed");
    assert!(rt.find("block-menu-duplicate").is_none());
    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(0.02);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.1);
    assert_eq!(rt.state.records.block("block").unwrap().block_type(), "sub_header", "Down then Enter picks Heading 2");
    // → opens a submenu, Enter runs its row; Esc closes the menu and keeps the block selected.
    open_handle_menu(&mut rt);
    rt.key(KeyEvent { key: Key::Right, mods: Mods::default() });
    rt.frame(0.05);
    assert!(rt.find("block-submenu").is_some());
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    rt.frame(0.1);
    assert_eq!(rt.state.records.block("block").unwrap().block_type(), "text");
    open_handle_menu(&mut rt);
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    rt.frame(0.05);
    assert!(rt.state.editor.block_menu.is_none());
    assert!(matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(_))));
}

#[test]
fn block_menu_duplicate_delete_and_copy_link() {
    let mut rt = setup();
    open_handle_menu(&mut rt);
    let (x, y) = rt.find("block-menu-copy-link").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert!(rt.state.editor.block_menu.is_none());
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Toast(t) if t.contains("Copied link"))));
    open_handle_menu(&mut rt);
    let (x, y) = rt.find("block-menu-duplicate").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    let count = || rt.state.records.block("page").unwrap().content_ids().count();
    let before = count();
    assert!(before >= 2, "duplicated");
    open_handle_menu(&mut rt);
    let (x, y) = rt.find("block-menu-delete").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(rt.state.records.block("page").unwrap().content_ids().count(), before - 1);
}

#[test]
fn block_link_points_at_the_block_on_its_page() {
    let mut rt = setup();
    rt.update(|s, _| {
        let link = crate::gutter::block_link(&lens(s), "ab-cd");
        assert!(link.starts_with("https://www.notion.so/") && link.ends_with("#abcd"), "{link}");
    });
}

#[test]
fn dragging_beside_the_blocks_selects_the_blocks_the_rectangle_touches() {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &["block", "middle", "last"]));
    s.records.insert(Pointer::block("middle", "space"), editable("middle", "text", "middle", &[]));
    s.records.insert(Pointer::block("last", "space"), editable("last", "text", "last", &[]));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let row = |rt: &mut Runtime<State>, id: &str| rect_of(rt, &format!("text-{id}")).unwrap();
    let (first, middle) = (row(&mut rt, "block"), row(&mut rt, "middle"));
    // From the left margin, down into the first two blocks' text.
    let start = [first[0] - 40.0, first[1] - 4.0];
    let end = [first[0] + 20.0, middle[1] + middle[3] / 2.0];
    rt.pointer_move(start[0], start[1]);
    rt.pointer_down(start[0], start[1]);
    for i in 1..=6 {
        let f = i as f32 / 6.0;
        rt.pointer_move(start[0] + (end[0] - start[0]) * f, start[1] + (end[1] - start[1]) * f);
        rt.frame(0.016);
    }
    rt.frame(0.016);
    assert!(rect_of(&mut rt, "editor-marquee").is_some(), "the rectangle shows while dragging");
    assert!(
        matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["block".to_owned(), "middle".to_owned()]),
        "{:?}",
        rt.state.editor.selection
    );
    let marquee = rect_of(&mut rt, "editor-marquee").unwrap();
    assert!((marquee[0] - start[0]).abs() < 1.0 && (marquee[1] - start[1]).abs() < 1.0, "drawn from where the drag started: {marquee:?} {start:?}");
    rt.pointer_up(end[0], end[1]);
    rt.frame(0.05);
    assert!(rect_of(&mut rt, "editor-marquee").is_none());
    assert!(matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids.len() == 2), "the selection stays");
}

/// The rectangle drawn over the scroller must not disturb the page's growth stack: on a
/// scrolled page the page stays put and the rectangle stays under the pointer.
#[test]
fn marquee_from_the_margin_keeps_the_scroll_position() {
    let mut s = state();
    let ids: Vec<String> = (0..60).map(|i| format!("row{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &refs));
    for id in &ids {
        s.records.insert(Pointer::block(id.as_str(), "space"), editable(id, "text", "Test text", &[]));
    }
    let mut rt = Runtime::new(s, view, (1000.0, 600.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|s, _| s.editor.set_scroll_y(800.0));
    for _ in 0..5 {
        rt.frame(0.05);
    }
    let before = rt.state.editor.scroll_y();
    assert!(before > 700.0, "scrolled: {before}");
    let row = rt.elements().into_iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("text-row")))
        .find(|e| e.rect[1] > 200.0)
        .unwrap();
    let start = [row.rect[0] - 60.0, row.rect[1]];
    rt.pointer_move(start[0], start[1]);
    rt.pointer_down(start[0], start[1]);
    rt.frame(0.016);
    let end = [row.rect[0] + 20.0, start[1] + 60.0];
    for i in 1..=6 {
        let f = i as f32 / 6.0;
        rt.pointer_move(start[0] + (end[0] - start[0]) * f, start[1] + (end[1] - start[1]) * f);
        rt.frame(0.016);
        rt.update(|s, tx| {
            s.editor.poll(tx, lens);
        });
        rt.frame(0.016);
        assert!((rt.state.editor.scroll_y() - before).abs() < 1.0, "step {i}: {before} -> {}", rt.state.editor.scroll_y());
    }
    let marquee = rect_of(&mut rt, "editor-marquee").expect("the rectangle shows");
    assert!((marquee[0] - start[0]).abs() < 1.0 && (marquee[1] - start[1]).abs() < 1.0, "{marquee:?} {start:?}");
    assert!((marquee[1] + marquee[3] - end[1]).abs() < 1.0, "reaches the pointer: {marquee:?} {end:?}");
    rt.pointer_up(end[0], end[1]);
    rt.frame(0.05);
    assert!((rt.state.editor.scroll_y() - before).abs() < 1.0, "{before} -> {}", rt.state.editor.scroll_y());
    assert!(matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if !ids.is_empty()));
}
