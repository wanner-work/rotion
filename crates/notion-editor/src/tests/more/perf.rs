use super::*;

#[test]
fn perf_2000_blocks_type_and_scroll() {
    let mut s = state();
    let ids: Vec<String> = (0..2000).map(|i| format!("p{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Large page", &refs),
    );
    for id in &ids {
        s.records.insert(
            Pointer::block(id.as_str(), "space"),
            editable(id, "text", "A short editable paragraph.", &[]),
        );
    }
    s.editor.selection = Some(input::Selection::caret("p0".into(), 10));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    for _ in 0..3 {
        rt.frame(0.02);
    }
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.02);
    let mut typing = Vec::new();
    for _ in 0..20 {
        let start = std::time::Instant::now();
        rt.key(KeyEvent {
            key: Key::Text("x".into()),
            mods: Mods::default(),
        });
        rt.frame(0.02);
        typing.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let mut scrolling = Vec::new();
    for i in 1..=20 {
        let start = std::time::Instant::now();
        rt.update(|_, tx| tx.scroll_to_y("editor-scroll-page", (i as f32) * 100.0));
        rt.frame(0.02);
        scrolling.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    typing.sort_by(f64::total_cmp);
    scrolling.sort_by(f64::total_cmp);
    eprintln!(
        "PERF 2000 blocks: type median {:.3}ms p95 {:.3}ms max {:.3}ms; scroll median {:.3}ms p95 {:.3}ms max {:.3}ms",
        typing[10], typing[18], typing[19], scrolling[10], scrolling[18], scrolling[19]
    );
    assert!(value(&rt.state, "p0").contains("xxxxxxxx"));
    assert!(rt.state.editor.scroll_y() > 0.0);
}
#[test]
fn paste_fenced_code_and_following_text() {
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
    rt.paste("```rust\nlet x = 1;\n```\nAfter");
    rt.frame(0.05);
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(
        rt.state.records.block(&ids[0]).unwrap().block_type(),
        "code"
    );
    assert_eq!(value(&rt.state, &ids[0]), "let x = 1;");
    assert_eq!(value(&rt.state, &ids[1]), "After");
}
#[test]
fn shift_paste_keeps_markdown_literal() {
    let board = rune::clipboard::memory();
    let mut rt = setup();
    rt.use_clipboard(&board);
    send(&mut rt, Key::End, Mods::default());
    board.set_text("# title\n- item");
    send(
        &mut rt,
        Key::Command('v'),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    );
    rt.frame(0.05);
    rt.frame(0.05);
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(value(&rt.state, &ids[0]), "abc# title");
    assert_eq!(value(&rt.state, &ids[1]), "- item");
    assert_eq!(
        rt.state.records.block(&ids[1]).unwrap().block_type(),
        "text"
    );
}
#[test]
fn child_page_click_and_command_enter_emit_navigation() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["child"]),
    );
    s.records.insert(
        Pointer::block("child", "space"),
        editable("child", "page", "Child", &[]),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("child").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    assert!(
        rt.state
            .editor
            .effects
            .iter()
            .any(|e| matches!(e,EditorEffect::OpenPage { page_id, .. } if page_id=="child"))
    );
    rt.update(|s, tx| {
        s.editor.selection = Some(input::Selection::caret("child".into(), 0));
        tx.focus("editor-scroll-page", false);
    });
    rt.frame(0.0);
    let count = rt.state.editor.effects.len();
    send(
        &mut rt,
        Key::Enter,
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(
        rt.state.editor.effects[count..]
            .iter()
            .any(|e| matches!(e,EditorEffect::OpenPage { page_id, .. } if page_id=="child"))
    );
}
#[test]
fn gutter_color_duplicate_and_delete_emit_transactions() {
    let mut rt = setup();
    rt.update(|s, tx| gutter::color(lens(s), "block", "red_background", tx.clock()));
    rt.frame(0.0);
    assert_eq!(
        rt.state.records.block("block").unwrap().format()["block_color"],
        "red_background"
    );
    rt.update(|s, tx| gutter::duplicate(lens(s), "block", tx.clock()));
    rt.frame(0.0);
    let ids: Vec<_> = rt
        .state
        .records
        .block("page")
        .unwrap()
        .content_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids.len(), 2);
    let duplicate = ids[1].clone();
    rt.update(move |s, tx| gutter::delete(lens(s), &duplicate, tx.clock()));
    rt.frame(0.0);
    assert_eq!(
        rt.state
            .records
            .block("page")
            .unwrap()
            .content_ids()
            .count(),
        1
    );
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e,EditorEffect::Commit{transactions,flush_now:true} if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command=="insertChildrenAfter"))));
}
#[test]
fn cached_document_revalidates_on_remote_and_local_edits() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "text", "remote", &[]),
        );
        s.editor.records_changed(&["block".into()]);
    });
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("text-block") && e.text.as_deref() == Some("remote"))
    );
    rt.update(|s, _| s.editor.selection = Some(input::Selection::caret("block".into(), 6)));
    rt.frame(0.0);
    send(&mut rt, Key::Text("!".into()), Mods::default());
    assert!(rt.elements().iter().any(|e| e.key.as_deref()==Some("text-block") && e.text.as_deref()==Some("remote!")));
}
#[test]
fn inline_delimiters_in_middle_apply_all_requested_marks() {
    for (input, expected) in [
        ("*x*", notion_model::Mark::Italic),
        ("`x`", notion_model::Mark::Code),
        ("~x~", notion_model::Mark::Strikethrough),
    ] {
        let mut rt = setup();
        rt.update(|s, _| {
            s.records.insert(
                Pointer::block("block", "space"),
                editable("block", "text", "left  right", &[]),
            );
            s.editor.records_changed(&["block".into()]);
            s.editor.selection = Some(input::Selection::caret("block".into(), 5));
        });
        rt.frame(0.0);
        for c in input.chars() {
            send(&mut rt, Key::Text(c.to_string()), Mods::default());
        }
        assert_eq!(value(&rt.state, "block"), "left x right", "{input}");
        assert!(
            rt.state
                .records
                .block("block")
                .unwrap()
                .crdt()
                .unwrap()
                .spans()
                .iter()
                .any(|s| s.mark == expected),
            "{input}"
        );
    }
}
#[test]
fn read_only_blocks_gutter_clipboard_and_format_mutations() {
    let mut rt = setup();
    rt.update(|s, _| {
        s.env.read_only = true;
        s.editor.selection = Some(input::Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: 3,
        });
    });
    rt.frame(0.0);
    send(&mut rt, Key::Text("x".into()), Mods::default());
    rt.paste("text");
    rt.frame(0.02);
    send(
        &mut rt,
        Key::Command('b'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert_eq!(value(&rt.state, "block"), "abc");
    assert!(
        !rt.state
            .editor
            .effects
            .iter()
            .any(|e| matches!(e, EditorEffect::Commit { .. }))
    );
}
#[test]
fn command_k_at_caret_inserts_link() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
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
        Key::Text("https://example.org".into()),
        Mods::default(),
    );
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(value(&rt.state, "block"), "abchttps://example.org");
    assert!(
        rt.state
            .records
            .block("block")
            .unwrap()
            .crdt()
            .unwrap()
            .spans()
            .iter()
            .any(|s| matches!(&s.mark,notion_model::Mark::Link(url) if url=="https://example.org"))
    );
}
#[test]
fn gutter_drag_at_edge_autoscrolls() {
    let mut s = state();
    let ids: Vec<String> = (0..40).map(|i| format!("d{i}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &refs),
    );
    for id in &ids {
        s.records.insert(
            Pointer::block(id.as_str(), "space"),
            editable(id, "text", "Block", &[]),
        );
    }
    let mut rt = Runtime::new(s, view, (1000.0, 250.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find("text-d0").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.1);
    let (hx, hy) = rt.find("gutter-handle-d0").unwrap();
    rt.pointer_move(hx, hy);
    rt.frame(0.1);
    rt.pointer_down(hx, hy);
    rt.frame(0.02);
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
        "point={:?}, drag={:?}, viewport={:?}",
        rt.state.editor.drag_point,
        rt.state.editor.block_drag,
        rt.state.editor.viewport
    );
    assert!(
        rt.state
            .editor
            .block_drag
            .as_ref()
            .is_some_and(|d| d.target != "d0")
    );
    rt.pointer_up(x, 245.0);
    rt.frame(0.02);
}
#[test]
fn remote_user_mention_keeps_resolved_label_without_record() {
    let mut rt = setup();
    send(&mut rt, Key::End, Mods::default());
    for c in " @Ada".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    let req = rt.state.editor.mention.as_ref().unwrap().req;
    rt.update(|s, _| {
        s.editor.set_mention_results(
            req,
            vec![MentionResult {
                kind: MentionKind::User,
                id: "remote-user".into(),
                title: "Ada Lovelace".into(),
                icon: None,
            }],
        )
    });
    rt.frame(0.0);
    send(&mut rt, Key::Enter, Mods::default());
    assert!(rt.elements().iter().any(|e| {
        e.key.as_deref() == Some("text-block")
            && e.text
                .as_ref()
                .is_some_and(|s| s.replace('\u{00a0}', " ").contains("Ada Lovelace"))
    }));
}
#[test]
fn copying_selected_parent_includes_child_markdown_and_html() {
    let board = rune::clipboard::memory();
    let mut s = state();
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "bulleted_list", "parent", &["nested"]),
    );
    let mut child = editable("nested", "text", "child", &[]);
    child.value["parent_id"] = serde_json::json!("block");
    s.records.insert(Pointer::block("nested", "space"), child);
    s.editor.selection = Some(input::Selection::Blocks(vec!["block".into()]));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.use_clipboard(&board);
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.frame(0.0);
    send(
        &mut rt,
        Key::Command('c'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    let content = board.content().unwrap();
    assert_eq!(content.text(), "- parent\n  child");
    assert!(content.html().unwrap().contains("<p>child</p>"));
}
