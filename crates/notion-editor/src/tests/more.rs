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
    // One undo step restores both blocks.
    assert_eq!(value(&rt.state, "block"), "abc");
    assert_eq!(value(&rt.state, "next"), "def");
    assert!(!rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Toast(_))));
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
#[test]
fn slash_basic_commands_accept_with_tab_and_page_navigates() {
    for (query, expected) in [
        ("/page", "page"),
        ("/callout", "callout"),
        ("/divider", "divider"),
        ("/code", "code"),
        ("/quote", "quote"),
        ("/toggle", "toggle"),
    ] {
        let mut rt = setup();
        rt.update(|s, _| {
            s.records.insert(
                Pointer::block("block", "space"),
                editable("block", "text", "", &[]),
            );
            s.editor.selection = Some(input::Selection::caret("block".into(), 0));
        });
        rt.frame(0.0);
        for c in query.chars() {
            send(&mut rt, Key::Text(c.to_string()), Mods::default());
        }
        send(&mut rt, Key::Tab, Mods::default());
        let ids: Vec<_> = rt
            .state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            rt.state.records.block(&ids[0]).unwrap().block_type(),
            expected,
            "{query}"
        );
        if expected == "page" {
            assert!(rt.state.editor.effects.iter().any(
                |e| matches!(e, EditorEffect::OpenPage { page_id, .. } if page_id == &ids[0])
            ));
        }
        assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.len() == 2)));
    }
}
#[test]
fn slash_escape_keeps_text_and_unmatched_filter_closes() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 0));
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("/".into()), Mods::default());
    send(&mut rt, Key::Escape, Mods::default());
    assert_eq!(value(&rt.state, "block"), "/");
    assert!(rt.state.editor.slash.is_none());
    for c in "zzzz".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert!(rt.state.editor.slash.is_none());
    assert_eq!(value(&rt.state, "block"), "/zzzz");
}
#[test]
fn gutter_plus_inserts_below_and_opens_slash() {
    let mut rt = setup();
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    let (gx, gy) = rt.find("gutter-plus-block").unwrap();
    rt.pointer_move(gx, gy);
    rt.frame(0.15);
    rt.pointer_down(gx, gy);
    rt.pointer_up(gx, gy);
    rt.frame(0.1);
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(value(&rt.state, &ids[1]), "/");
    assert!(rt.find("slash-menu").is_some());
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "listAfter"))));
}
#[test]
fn gutter_menu_closes_on_outside_click() {
    let mut rt = setup();
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    let (gx, gy) = rt.find("gutter-handle-block").unwrap();
    rt.pointer_move(gx, gy);
    rt.frame(0.15);
    rt.pointer_down(gx, gy);
    rt.pointer_up(gx, gy);
    rt.frame(0.1);
    assert!(rt.state.editor.block_menu.is_some());
    // Click far away from the menu.
    rt.pointer_down(700.0, 560.0);
    rt.pointer_up(700.0, 560.0);
    rt.frame(0.1);
    assert!(rt.state.editor.block_menu.is_none(), "outside click dismisses the block menu");
}
#[test]
fn gutter_menu_turn_and_color() {
    let mut rt = setup();
    let (x, y) = rt.find("text-block").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    let (gx, gy) = rt.find("gutter-handle-block").unwrap();
    rt.pointer_move(gx, gy);
    rt.frame(0.15);
    rt.pointer_down(gx, gy);
    rt.pointer_up(gx, gy);
    rt.frame(0.1);
    assert!(rt.find("block-menu").is_some());
    let (x, y) = rt.find("block-menu-turn").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    let (x, y) = rt.find("block-turn-header").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert_eq!(
        rt.state.records.block("block").unwrap().block_type(),
        "header"
    );
}
#[test]
fn drop_reparents_and_undo_restores() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "next", &[]),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| {
        gutter::relocate(
            lens(s),
            &gutter::BlockDrag {
                source: "next".into(),
                target: "block".into(),
                side: gutter::DropSide::Child,
            },
            tx.clock(),
        );
    });
    rt.frame(0.1);
    assert_eq!(
        rt.state.records.block("next").unwrap().parent_id(),
        Some("block"),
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
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now:true } if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "listRemove"))));
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    rt.update(|s, _| s.editor.selection = Some(input::Selection::caret("next".into(), 0)));
    rt.frame(0.0);
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(
        rt.state.records.block("next").unwrap().parent_id(),
        Some("page")
    );
}
#[test]
fn gutter_drag_reorders_blocks() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "next"]),
    );
    s.records.insert(
        Pointer::block("next", "space"),
        editable("next", "text", "next", &[]),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-next").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    let (gx, gy) = rt.find("gutter-handle-next").unwrap();
    rt.pointer_move(gx, gy);
    rt.frame(0.15);
    rt.pointer_down(gx, gy);
    rt.frame(0.02);
    let (rect, _) = rt.presented("block").unwrap();
    let px = rect[0] + 3.0;
    let py = rect[1] + 4.0;
    rt.pointer_move(px, py);
    rt.frame(0.03);
    rt.frame(0.03);
    rt.pointer_up(px, py);
    rt.frame(0.05);
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .collect();
    assert_eq!(ids, ["next", "block"], "{:?}", rt.state.editor.block_drag);
}
/// Like Notion, only the pointer's height picks where a dragged block goes: moving it up
/// the left margin beside the blocks, or down right of the text, shows the drop line and
/// drops there.
#[test]
fn gutter_drag_beside_the_blocks_reorders_by_height() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "mid", "next"]),
    );
    for id in ["mid", "next"] {
        s.records.insert(Pointer::block(id, "space"), editable(id, "text", id, &[]));
    }
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let order = |rt: &Runtime<State>| -> Vec<String> {
        rt.state.records.block("page").unwrap().content_ids().map(str::to_owned).collect()
    };
    let drag = |rt: &mut Runtime<State>, id: &str, to: &str, x: f32, top: bool| {
        let (tx_, ty) = rt.find(&format!("text-{id}")).unwrap();
        rt.pointer_move(tx_, ty);
        rt.frame(0.15);
        let (gx, gy) = rt.find(&format!("gutter-handle-{id}")).unwrap();
        rt.pointer_move(gx, gy);
        rt.frame(0.15);
        rt.pointer_down(gx, gy);
        rt.frame(0.02);
        let (rect, _) = rt.presented(to).unwrap();
        let y = if top { rect[1] + 4.0 } else { rect[1] + rect[3] - 4.0 };
        // Straight to `x` first, then vertically: the pointer never crosses another block.
        for step in 1..=6 {
            let t = step as f32 / 6.0;
            rt.pointer_move(gx + (x - gx) * t.min(0.5) * 2.0, gy + (y - gy) * t);
            rt.frame(0.03);
        }
        rt.frame(0.03);
        assert!(rt.find("block-drop-line").is_some(), "drop line beside the blocks");
        rt.pointer_up(x, y);
        rt.frame(0.05);
    };
    // Up the left margin, far left of the handles.
    drag(&mut rt, "next", "block", 20.0, true);
    assert_eq!(order(&rt), ["next", "block", "mid"]);
    // Down, right of the text column.
    drag(&mut rt, "next", "mid", 990.0, false);
    assert_eq!(order(&rt), ["block", "mid", "next"]);
}
#[test]
fn selection_toolbar_toggles_bold_on_and_off() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        })
    });
    rt.frame(0.0);
    let (x, y) = rt.find("toolbar-bold").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    let count = rt.state.editor.effects.len();
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| s.mark == notion_model::Mark::Bold)
    );
    let (x, y) = rt.find("toolbar-bold").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    assert!(rt.state.editor.effects.len() > count, "second press commits a removeAnnotation");
    let text = rt.state.records.block("block").unwrap().crdt().unwrap();
    assert!(!text.spans().iter().any(|s| s.mark == notion_model::Mark::Bold));
    let ops = rt.state.editor.effects.iter().rev().find_map(|e| match e {
        EditorEffect::Commit { transactions, .. } => Some(transactions.clone()),
        _ => None,
    }).unwrap();
    let json = serde_json::to_string(&ops).unwrap();
    assert!(json.contains("removeAnnotation") && json.contains("\"annotationKey\":\"b\""));
}
#[test]
fn selection_toolbar_sets_and_clears_background() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::Text { block: "block".into(), anchor: 0, focus: 3 })
    });
    rt.frame(0.0);
    macro_rules! press {
        ($key:expr, $t:expr) => {{
            let (x, y) = rt.find($key).unwrap_or_else(|| panic!("{} not found", $key));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame($t);
        }};
    }
    macro_rules! background {
        () => {
            rt.state.records.block("block").unwrap().crdt().unwrap().spans().iter()
                .any(|s| matches!(&s.mark, notion_model::Mark::Color(c) if c.ends_with("_background")))
        };
    }
    press!("toolbar-color", 0.05);
    press!("inline-color-blue_background", 0.1);
    assert!(background!());
    press!("toolbar-color", 0.15);
    press!("inline-color-no-background", 0.2);
    assert!(!background!(), "no-background clears the hb layer");
}
#[test]
fn command_k_link_prompt_commits_link() {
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
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(rt.find("editor-link-input").is_some());
    send(
        &mut rt,
        Key::Text("https://example.com".into()),
        Mods::default(),
    );
    send(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| s.mark == notion_model::Mark::Link("https://example.com".into()))
    );
}
#[test]
fn mention_search_prefers_local_results_ignores_stale_and_inserts_atomic_page() {
    let mut s = state();
    s.records.insert(
        Pointer::block("child", "space"),
        editable("child", "page", "Project Roadmap", &[]),
    );
    s.editor.selection = Some(input::Selection::caret("block".into(), 3));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    send(&mut rt, Key::Text(" ".into()), Mods::default());
    for c in "[[Project".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert!(rt.find("mention-menu").is_some());
    let req = rt.state.editor.mention.as_ref().unwrap().req;
    assert!(rt.state.editor.effects.iter().any(
        |e| matches!(e,EditorEffect::SearchMentions { req:r, query } if *r==req && query=="Project")
    ));
    rt.update(|s, _| {
        s.editor.set_mention_results(
            req - 1,
            vec![MentionResult {
                kind: MentionKind::Page,
                id: "stale".into(),
                title: "stale".into(),
                icon: None,
            }],
        )
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.editor.mention.as_ref().unwrap().results[0].id,
        "child"
    );
    assert!(
        !rt.state
            .editor
            .mention
            .as_ref()
            .unwrap()
            .results
            .iter()
            .any(|r| r.id == "stale")
    );
    send(&mut rt, Key::Enter, Mods::default());
    let t = rt.state.records.block("block").unwrap().crdt().unwrap();
    assert!(
        t.spans()
            .iter()
            .any(|s| matches!(&s.mark, notion_model::Mark::Page { id,.. } if id=="child"))
    );
    assert!(rt.elements().iter().any(|e| {
        e.key.as_deref() == Some("text-block")
            && e.text
                .as_ref()
                .is_some_and(|t| t.replace('\u{00a0}', " ").contains("Project Roadmap"))
    }));
    let span = t.spans().into_iter().find(|s| s.mark.is_mention()).unwrap();
    rt.update(|s, _| {
        s.editor.selection = Some(input::Selection::caret("block".into(), span.range.end))
    });
    rt.frame(0.0);
    send(&mut rt, Key::Backspace, Mods::default());
    assert!(
        !rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| s.mark.is_mention())
    );
}
#[test]
fn mention_today_is_a_local_date_result() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    send(&mut rt, Key::Text(" @today".into()), Mods::default());
    assert!(
        rt.state
            .editor
            .mention
            .as_ref()
            .unwrap()
            .results
            .iter()
            .any(|r| r.kind == MentionKind::Date && r.title == "Today")
    );
    send(&mut rt, Key::Enter, Mods::default());
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| matches!(s.mark, notion_model::Mark::Date(_)))
    );
}
#[test]
fn clipboard_copy_cut_and_url_paste() {
    let board = rune::clipboard::memory();
    let mut rt = setup();
    rt.use_clipboard(&board);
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
        Key::Command('c'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(board.content().unwrap().text(), "abc");
    assert!(
        board
            .content()
            .unwrap()
            .html()
            .unwrap()
            .contains("<p>abc</p>")
    );
    board.set_text("https://example.com");
    send(
        &mut rt,
        Key::Command('v'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    rt.frame(0.05);
    rt.frame(0.05);
    assert_eq!(value(&rt.state, "block"), "abc");
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(
                |s| matches!(&s.mark, notion_model::Mark::Link(url) if url=="https://example.com")
            )
    );
    send(
        &mut rt,
        Key::Command('x'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "");
}
#[test]
fn multiline_markdown_paste_builds_blocks_and_undoes() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    rt.paste("one\n## Heading\n- item");
    rt.frame(0.05);
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids.len(), 3);
    assert_eq!(value(&rt.state, "block"), "abcone");
    assert_eq!(
        rt.state.records.block(&ids[1]).unwrap().block_type(),
        "sub_header"
    );
    assert_eq!(value(&rt.state, &ids[1]), "Heading");
    assert_eq!(
        rt.state.records.block(&ids[2]).unwrap().block_type(),
        "bulleted_list"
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
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
}
#[test]
fn inline_markdown_converts_in_middle_of_block_and_undoes() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "left  right", &[]),
        );
        s.editor.selection = Some(input::Selection::caret("block".into(), 5));
    });
    rt.frame(0.0);
    for c in "**bold**".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(value(&rt.state, "block"), "left bold right");
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| s.mark == notion_model::Mark::Bold)
    );
    send(
        &mut rt,
        Key::Command('z'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "left **bold** right");
}

mod perf;
/// Dragging a block right of a target's text start nests it as the target's first child:
/// into a toggle heading, an empty toggle's "drop blocks inside" hint, and a block nested
/// inside a toggle (not the toggle around it).
#[test]
fn gutter_drag_nests_into_toggle_headings_and_nested_blocks() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "tog", "hd", "next"]),
    );
    s.records.insert(Pointer::block("tog", "space"), editable("tog", "toggle", "tog", &["kid"]));
    let mut kid = editable("kid", "bulleted_list", "kid", &[]).value.clone();
    kid["parent_id"] = json!("tog");
    s.records.insert(Pointer::block("kid", "space"), Record::new(kid, None));
    let mut hd = editable("hd", "header", "hd", &[]).value.clone();
    hd["format"] = json!({"toggleable": true});
    s.records.insert(Pointer::block("hd", "space"), Record::new(hd, None));
    s.records.insert(Pointer::block("next", "space"), editable("next", "text", "next", &[]));
    s.env.toggles_open.insert("tog".into());
    s.env.toggles_open.insert("hd".into());
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    // Drag `id` by its handle to (x, y) given by `at`, report the pending drop, then drop.
    let drag = |rt: &mut Runtime<State>, id: &str, at: &dyn Fn(&Runtime<State>) -> (f32, f32)| {
        let (tx_, ty) = rt.find(&format!("text-{id}")).unwrap();
        rt.pointer_move(tx_, ty);
        rt.frame(0.15);
        let (gx, gy) = rt.find(&format!("gutter-handle-{id}")).unwrap();
        rt.pointer_move(gx, gy);
        rt.frame(0.15);
        rt.pointer_down(gx, gy);
        rt.frame(0.02);
        let (x, y) = at(rt);
        for step in 1..=6 {
            let t = step as f32 / 6.0;
            rt.pointer_move(gx + (x - gx) * t, gy + (y - gy) * t);
            rt.frame(0.03);
        }
        let pending = rt.state.editor.block_drag.clone();
        rt.pointer_up(x, y);
        rt.frame(0.05);
        pending
    };
    let parent = |rt: &Runtime<State>, id: &str| {
        rt.state.records.block(id).unwrap().parent_id().map(str::to_owned)
    };
    // Over the empty toggle heading's hint.
    let pending = drag(&mut rt, "next", &|rt| rt.find("toggle-empty-hd").unwrap());
    assert_eq!(pending.map(|d| (d.target, d.side)), Some(("hd".into(), gutter::DropSide::Child)));
    assert_eq!(parent(&rt, "next").as_deref(), Some("hd"));
    // Indented under the nested list item: into it, not into the toggle around it.
    let pending = drag(&mut rt, "block", &|rt| {
        let (x, y) = rt.find("text-kid").unwrap();
        (x + 60.0, y + 8.0)
    });
    assert_eq!(pending.map(|d| (d.target, d.side)), Some(("kid".into(), gutter::DropSide::Child)));
    assert_eq!(parent(&rt, "block").as_deref(), Some("kid"));
    // Indented under a toggle heading with children: becomes its first child.
    let pending = drag(&mut rt, "tog", &|rt| {
        let (x, y) = rt.find("text-hd").unwrap();
        (x + 80.0, y + 10.0)
    });
    assert_eq!(pending.map(|d| (d.target, d.side)), Some(("hd".into(), gutter::DropSide::Child)));
    let order: Vec<String> =
        rt.state.records.block("hd").unwrap().content_ids().map(str::to_owned).collect();
    assert_eq!(order, ["tog", "next"]);
}
/// Blocks move into and out of callouts and quotes: indented under a callout's or quote's
/// text, below the first line of one with children, and beside a row inside its box.
#[test]
fn gutter_drag_moves_blocks_into_callouts_and_quotes() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "cal", "q", "co", "a", "b", "c"]),
    );
    for (id, content) in [("cal", &[][..]), ("co", &["ck"][..])] {
        let mut v = editable(id, "callout", id, content).value.clone();
        v["format"] = json!({"page_icon": "💡"});
        s.records.insert(Pointer::block(id, "space"), Record::new(v, None));
    }
    s.records.insert(Pointer::block("q", "space"), editable("q", "quote", "q", &["qk"]));
    for (id, parent) in [("qk", "q"), ("ck", "co")] {
        let mut v = editable(id, "text", id, &[]).value.clone();
        v["parent_id"] = json!(parent);
        s.records.insert(Pointer::block(id, "space"), Record::new(v, None));
    }
    for id in ["a", "b", "c"] {
        s.records.insert(Pointer::block(id, "space"), editable(id, "text", id, &[]));
    }
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let drag = |rt: &mut Runtime<State>, id: &str, at: &dyn Fn(&Runtime<State>) -> (f32, f32)| {
        let (tx_, ty) = rt.find(&format!("text-{id}")).unwrap();
        rt.pointer_move(tx_, ty);
        rt.frame(0.15);
        let (gx, gy) = rt.find(&format!("gutter-handle-{id}")).unwrap();
        rt.pointer_move(gx, gy);
        rt.frame(0.15);
        rt.pointer_down(gx, gy);
        rt.frame(0.02);
        let (x, y) = at(rt);
        for step in 1..=6 {
            let t = step as f32 / 6.0;
            rt.pointer_move(gx + (x - gx) * t, gy + (y - gy) * t);
            rt.frame(0.03);
        }
        let pending = rt.state.editor.block_drag.clone().map(|d| (d.target, d.side));
        rt.pointer_up(x, y);
        rt.frame(0.05);
        pending
    };
    let content = |rt: &Runtime<State>, id: &str| -> Vec<String> {
        rt.state.records.block(id).unwrap().content_ids().map(str::to_owned).collect()
    };
    use gutter::DropSide::*;
    // Indented under a callout's text: into the callout.
    let pending = drag(&mut rt, "a", &|rt| {
        let (x, y) = rt.find("text-cal").unwrap();
        (x + 60.0, y + 6.0)
    });
    assert_eq!(pending, Some(("cal".into(), Child)));
    assert_eq!(content(&rt, "cal"), ["a"]);
    // Indented under a quote with children: its first child.
    let pending = drag(&mut rt, "b", &|rt| {
        let (x, y) = rt.find("text-q").unwrap();
        (x + 60.0, y + 6.0)
    });
    assert_eq!(pending, Some(("q".into(), Child)));
    assert_eq!(content(&rt, "q"), ["b", "qk"]);
    // Below a row inside a callout's box: stays in the box, after it.
    let pending = drag(&mut rt, "c", &|rt| {
        // Near the text start inside the box (after the 💡), not indented further.
        let ([x, ..], _) = rt.presented("text-ck").unwrap();
        let (_, y) = rt.find("text-ck").unwrap();
        (x + 8.0, y + 8.0)
    });
    assert_eq!(pending, Some(("ck".into(), After)));
    assert_eq!(content(&rt, "co"), ["ck", "c"]);
    // And back out of the box, above the first block of the page.
    let pending = drag(&mut rt, "ck", &|rt| {
        let (_, y) = rt.find("text-block").unwrap();
        (150.0, y - 8.0)
    });
    assert_eq!(pending, Some(("block".into(), Before)));
    assert_eq!(content(&rt, "co"), ["c"]);
    assert_eq!(content(&rt, "page")[0], "ck");
}
/// A page with a callout (v2: its text in children `ck`, `ck2`) and a legacy callout `cal`
/// with its own text, both with the 💡 icon.
fn callout_page() -> Runtime<State> {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["block", "co", "cal"]),
    );
    let mut co = editable("co", "callout", "", &["ck", "ck2"]).value.clone();
    co["format"] = json!({"callout_version": 2, "page_icon": "💡"});
    s.records.insert(Pointer::block("co", "space"), Record::new(co, None));
    let mut cal = editable("cal", "callout", "legacy", &[]).value.clone();
    cal["format"] = json!({"page_icon": "💡"});
    s.records.insert(Pointer::block("cal", "space"), Record::new(cal, None));
    for id in ["ck", "ck2"] {
        let mut v = editable(id, "text", id, &[]).value.clone();
        v["parent_id"] = json!("co");
        s.records.insert(Pointer::block(id, "space"), Record::new(v, None));
    }
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}
fn click_at(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    rt.pointer_move(x, y);
    rt.frame(0.15);
    rt.pointer_down(x, y);
    rt.frame(0.02);
    rt.pointer_up(x, y);
    rt.frame(0.1);
}
/// A callout's icon opens the icon picker: an emoji replaces it, Remove takes it away.
/// The gutter buttons of the lines inside sit left of the box, clear of the icon.
#[test]
fn callout_icon_changes_and_removes() {
    let mut rt = callout_page();
    let icon = |rt: &Runtime<State>, id: &str| {
        rt.state.records.block(id).unwrap().icon().map(str::to_owned)
    };
    let (ix, _) = rt.find("callout-icon-co").unwrap();
    let (hx, _) = rt.find("gutter-handle-ck").unwrap();
    assert!(hx + M_HANDLE_HALF < ix - 12.0, "handle {hx} clear of the icon {ix}");
    for id in ["co", "cal"] {
        let at = rt.find(&format!("callout-icon-{id}")).unwrap();
        click_at(&mut rt, at);
        assert!(rt.find("icon-picker").is_some(), "picker opens on {id}'s icon");
        let at = rt.find("icon-emoji-😀").expect("emoji cell");
        click_at(&mut rt, at);
        assert_eq!(icon(&rt, id).as_deref(), Some("😀"), "{id}");
        assert!(rt.find("icon-picker").is_none());
        let at = rt.find(&format!("callout-icon-{id}")).unwrap();
        click_at(&mut rt, at);
        let at = rt.find("icon-picker-remove").unwrap();
        click_at(&mut rt, at);
        assert_eq!(icon(&rt, id), None, "{id}");
        assert!(rt.find(&format!("callout-icon-{id}")).is_none());
    }
}
#[test]
fn callout_layout_reclaims_the_icon_column_and_can_restore_it_on_hover() {
    let mut rt = callout_page();
    let rect = |rt: &Runtime<State>, key: &str| rt.presented(key).unwrap().0;
    let [left, _, width, line] = rect(&rt, "block");
    for (id, first, count) in [("co", "ck", 2.0), ("cal", "cal", 1.0)] {
        let surface = format!("callout-surface-{id}");
        let text = format!("text-{first}");
        let handle = format!("gutter-handle-{first}");
        let add = format!("callout-add-icon-{id}");
        let [x, y, w, h] = rect(&rt, &surface);
        assert_eq!((x, w, h), (left + 8.0, width - 16.0, line * count + 26.0));
        let before = rect(&rt, &text);
        let gutter = rect(&rt, &handle);
        assert_eq!(before[0], x + 13.0 + 32.0);
        let at = rt.find(&format!("callout-icon-{id}")).unwrap();
        assert!((at.1 - rt.find(&text).unwrap().1).abs() <= 1.0);
        click_at(&mut rt, at);
        let at = rt.find("icon-picker-remove").unwrap();
        click_at(&mut rt, at);
        rt.frame(0.3);
        assert_eq!(rect(&rt, &surface), [x, y, w, h]);
        assert_eq!(rect(&rt, &handle), gutter);
        assert_eq!(rect(&rt, &text), [x + 13.0, before[1], before[2] + 32.0, before[3]]);
        rt.pointer_move(10.0, 10.0);
        rt.frame(0.3);
        assert!(rt.presented(&add).unwrap().1 < 0.1, "{:?}", rt.presented(&add));
        rt.pointer_move(x + 4.0, y + 24.0);
        rt.frame(0.3);
        assert!(rt.presented(&add).unwrap().1 > 0.9);
        let at = rt.find(&add).unwrap();
        click_at(&mut rt, at);
        assert!(rt.find("icon-picker-remove").is_none());
        let at = rt.find("icon-emoji-😀").expect("add an emoji");
        click_at(&mut rt, at);
        rt.frame(0.3);
        assert_eq!(rect(&rt, &text), before);
        assert_eq!(rt.state.records.block(id).unwrap().icon(), Some("😀"));
    }
}
const M_HANDLE_HALF: f32 = 9.0;
/// The handle of a callout's first line belongs to the callout: its menu deletes the whole
/// callout, and dragging it moves the callout with its lines.
#[test]
fn callout_first_line_handle_moves_and_deletes_the_callout() {
    let mut rt = callout_page();
    let content = |rt: &Runtime<State>, id: &str| -> Vec<String> {
        rt.state.records.block(id).unwrap().content_ids().map(str::to_owned).collect()
    };
    // Drag above the first block of the page.
    let (tx_, ty) = rt.find("text-ck").unwrap();
    rt.pointer_move(tx_, ty);
    rt.frame(0.15);
    let (gx, gy) = rt.find("gutter-handle-ck").unwrap();
    rt.pointer_move(gx, gy);
    rt.frame(0.15);
    rt.pointer_down(gx, gy);
    rt.frame(0.02);
    let (_, by) = rt.find("text-block").unwrap();
    for step in 1..=6 {
        let t = step as f32 / 6.0;
        rt.pointer_move(gx, gy + (by - 8.0 - gy) * t);
        rt.frame(0.03);
    }
    assert_eq!(
        rt.state.editor.block_drag.as_ref().map(|d| (d.source.as_str(), d.target.as_str())),
        Some(("co", "block"))
    );
    rt.pointer_up(gx, by - 8.0);
    rt.frame(0.05);
    assert_eq!(content(&rt, "page"), ["co", "block", "cal"]);
    assert_eq!(content(&rt, "co"), ["ck", "ck2"]);
    // A click on the handle opens the callout's menu; Delete removes the callout.
    let (tx_, ty) = rt.find("text-ck").unwrap();
    rt.pointer_move(tx_, ty);
    rt.frame(0.15);
    let at = rt.find("gutter-handle-ck").unwrap();
        click_at(&mut rt, at);
    assert_eq!(rt.state.editor.block_menu.as_ref().map(|m| m.id.as_str()), Some("co"));
    let at = rt.find("block-menu-delete").unwrap();
        click_at(&mut rt, at);
    assert_eq!(content(&rt, "page"), ["block", "cal"]);
    assert!(rt.find("text-ck").is_none());
    // The second line keeps its own handle.
    let mut rt = callout_page();
    let (tx_, ty) = rt.find("text-ck2").unwrap();
    rt.pointer_move(tx_, ty);
    rt.frame(0.15);
    let at = rt.find("gutter-handle-ck2").unwrap();
        click_at(&mut rt, at);
    assert_eq!(rt.state.editor.block_menu.as_ref().map(|m| m.id.as_str()), Some("ck2"));
}
/// Deleting the last lines of a callout (v2) deletes the callout too: no empty box stays
/// behind. A callout that is already empty shows as a row of its own with a handle, so it
/// can still be deleted.
#[test]
fn emptied_callout_is_deleted_and_empty_callout_stays_deletable() {
    let mut rt = callout_page();
    let content = |rt: &Runtime<State>, id: &str| -> Vec<String> {
        rt.state.records.block(id).unwrap().content_ids().map(str::to_owned).collect()
    };
    rt.update(|s, tx| gutter::delete(lens(s), "ck2", tx.clock()));
    rt.frame(0.1);
    assert_eq!(content(&rt, "page"), ["block", "co", "cal"]);
    rt.update(|s, tx| gutter::delete(lens(s), "ck", tx.clock()));
    rt.frame(0.1);
    assert_eq!(content(&rt, "page"), ["block", "cal"]);
    // Both lines at once (a block selection).
    let mut rt = callout_page();
    rt.update(|s, tx| {
        let state = lens(s);
        let action = notion_model::actions::delete_blocks(state.records, &state.env.ctx, &["ck", "ck2"]);
        crate::input::apply(&mut { state }, action.unwrap(), true, tx.clock());
    });
    rt.frame(0.1);
    assert_eq!(content(&rt, "page"), ["block", "cal"]);
    // An empty callout from elsewhere: its own row, handle and menu.
    let mut rt = callout_page();
    rt.update(|s, _| {
        let mut v = s.records.block("co").unwrap().value().clone();
        v["content"] = json!([]);
        s.records.insert(Pointer::block("co", "space"), Record::new(v, None));
        s.editor.invalidate_structure();
    });
    rt.frame(0.1);
    let (tx_, ty) = rt.find("text-co").expect("empty callout row");
    rt.pointer_move(tx_, ty);
    rt.frame(0.15);
    let at = rt.find("gutter-handle-co").unwrap();
    click_at(&mut rt, at);
    let at = rt.find("block-menu-delete").unwrap();
    click_at(&mut rt, at);
    assert_eq!(content(&rt, "page"), ["block", "cal"]);
}

fn block_order(rt: &Runtime<State>, parent: &str) -> Vec<String> {
    rt.state.records.block(parent).unwrap().content_ids().map(str::to_owned).collect()
}

fn start_handle_drag(rt: &mut Runtime<State>, id: &str) {
    let (x, y) = rt.find(&format!("text-{id}")).unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    let (x, y) = rt.find(&format!("gutter-handle-{id}")).unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.15);
    rt.pointer_down(x, y);
    rt.frame(0.02);
}

#[test]
fn marquee_and_drag_whole_callout_with_neighbor_then_undo() {
    let mut rt = callout_page();
    let (_, top) = rt.find("text-block").unwrap();
    let (x, bottom) = rt.find("text-ck").unwrap();
    rt.pointer_down(40.0, top);
    rt.pointer_move(x, bottom);
    rt.frame(0.03);
    rt.pointer_up(x, bottom);
    rt.frame(0.03);
    assert_eq!(rt.state.editor.selection, Some(input::Selection::Blocks(vec!["block".into(), "co".into()])));
    start_handle_drag(&mut rt, "ck");
    let (_, y) = rt.find("text-cal").unwrap();
    rt.pointer_move(40.0, y + 8.0);
    rt.frame(0.03);
    assert!(rt.find("block-drop-line").is_some());
    rt.pointer_up(40.0, y + 8.0);
    rt.frame(0.05);
    assert_eq!(block_order(&rt, "page"), ["cal", "block", "co"]);
    assert_eq!(block_order(&rt, "co"), ["ck", "ck2"]);
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Default::default() });
    assert_eq!(block_order(&rt, "page"), ["block", "co", "cal"]);
}

#[test]
fn margin_targets_callout_boundary_and_return_to_source_cancels() {
    let mut rt = callout_page();
    start_handle_drag(&mut rt, "block");
    let (_, y) = rt.find("text-ck2").unwrap();
    rt.pointer_move(40.0, y);
    rt.frame(0.03);
    let drag = rt.state.editor.block_drag.as_ref().unwrap();
    assert_eq!((&*drag.target, drag.side), ("co", gutter::DropSide::After));
    assert!(rt.find("block-drop-line").is_some());
    let (_, y) = rt.find("text-block").unwrap();
    rt.pointer_move(40.0, y);
    rt.frame(0.03);
    assert!(rt.find("block-drop-line").is_none());
    rt.pointer_up(40.0, y);
    rt.frame(0.03);
    assert_eq!(block_order(&rt, "page"), ["block", "co", "cal"]);
    assert!(rt.state.editor.undo.is_empty());
}

#[test]
fn multi_drop_into_callout_orders_roots_and_rejects_cycles() {
    let mut rt = callout_page();
    rt.update(|s, tx| {
        let state = lens(s);
        assert!(notion_model::actions::drop_blocks(state.records, &state.env.ctx, &["block", "co"], "ck2", gutter::DropSide::Child).is_err());
        state.editor.selection = Some(input::Selection::Blocks(vec!["cal".into(), "block".into()]));
        gutter::relocate(state, &gutter::BlockDrag {
            source: "cal".into(), target: "co".into(), side: gutter::DropSide::Child,
        }, tx.clock());
    });
    assert_eq!(block_order(&rt, "page"), ["co"]);
    assert_eq!(block_order(&rt, "co"), ["block", "cal", "ck", "ck2"]);
    assert_eq!(rt.state.editor.undo.len(), 1);
    rt.update(|s, tx| input::history(&mut lens(s), false, tx.clock()));
    assert_eq!(block_order(&rt, "page"), ["block", "co", "cal"]);
    assert_eq!(block_order(&rt, "co"), ["ck", "ck2"]);
}

#[test]
fn block_navigation_walks_callout_lines_and_enter_edits_first_line() {
    let mut rt = callout_page();
    let at = rt.find("text-cal").unwrap();
    click_at(&mut rt, at);
    send(&mut rt, Key::Escape, Mods::default());
    for id in ["ck2", "ck", "co"] {
        send(&mut rt, Key::Up, Mods::default());
        assert_eq!(rt.state.editor.selection, Some(input::Selection::Blocks(vec![id.into()])));
    }
    send(&mut rt, Key::Down, Mods { shift: true, ..Default::default() });
    assert_eq!(rt.state.editor.selection, Some(input::Selection::Blocks(vec!["co".into(), "cal".into()])));
    rt.update(|s, _| assert!(input::select_click(lens(s), "cal", true)));
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.editor.selection, Some(input::Selection::caret("ck".into(), 0)));
}

#[test]
fn callout_padding_lines_and_reversing_shift_selection() {
    let mut rt = callout_page();
    let [x, y, ..] = rt.elements().into_iter()
        .find(|e| e.key.as_deref() == Some("co")).unwrap().rect;
    click_at(&mut rt, (x + 12.0, y + 12.0));
    let selected = |rt: &Runtime<State>, ids: &[&str]| {
        assert_eq!(rt.state.editor.selection, Some(input::Selection::Blocks(
            ids.iter().map(|s| s.to_string()).collect()
        )));
    };
    selected(&rt, &["co"]);
    let shift = Mods { shift: true, ..Default::default() };
    send(&mut rt, Key::Down, shift);
    selected(&rt, &["co", "cal"]);
    send(&mut rt, Key::Up, shift);
    selected(&rt, &["co"]);
    send(&mut rt, Key::Up, shift);
    selected(&rt, &["block", "co"]);
    send(&mut rt, Key::Down, shift);
    selected(&rt, &["co"]);
    let (end, bottom) = rt.find("text-ck2").unwrap();
    let (_, top) = rt.find("text-ck").unwrap();
    rt.pointer_down(40.0, top);
    rt.pointer_move(end, bottom);
    rt.frame(0.03);
    rt.pointer_up(end, bottom);
    rt.frame(0.03);
    selected(&rt, &["ck", "ck2"]);
    send(&mut rt, Key::Up, shift);
    selected(&rt, &["ck"]);
    send(&mut rt, Key::Down, Mods::default());
    selected(&rt, &["ck2"]);
    send(&mut rt, Key::Down, shift);
    selected(&rt, &["ck2", "cal"]);
    send(&mut rt, Key::Up, shift);
    selected(&rt, &["ck2"]);
}
