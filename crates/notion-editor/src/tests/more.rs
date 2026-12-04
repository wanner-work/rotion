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
