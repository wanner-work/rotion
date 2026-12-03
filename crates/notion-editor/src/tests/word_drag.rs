use super::*;
use crate::input::{Selection, begin_text_drag, extend_text_drag};

fn words() -> State {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["before", "block", "after"]),
    );
    for (id, body) in [
        ("before", "Earlier words"),
        ("block", "Äpfel, schöne Wörter!"),
        ("after", "Later words"),
    ] {
        s.records
            .insert(Pointer::block(id, "space"), editable(id, "text", body, &[]));
    }
    s
}

fn selected(s: &State, anchor: usize, focus: usize) {
    assert_eq!(
        s.editor.selection,
        Some(Selection::Text {
            block: "block".into(),
            anchor,
            focus
        })
    );
}

#[test]
fn word_drag_keeps_original_word_when_reversing() {
    let mut s = words();
    let body = "Äpfel, schöne Wörter!";
    let start = body.find("schöne").unwrap();
    let end = start + "schöne".len();
    begin_text_drag(&mut lens(&mut s), "block".into(), start + 2, 2);
    selected(&s, start, end);
    extend_text_drag(
        &mut lens(&mut s),
        "block".into(),
        body.find("Wörter").unwrap() + 2,
    );
    selected(&s, start, body.len() - 1);
    extend_text_drag(&mut lens(&mut s), "block".into(), 2);
    selected(&s, end, 0);
    extend_text_drag(&mut lens(&mut s), "block".into(), start + 1);
    selected(&s, start, end);
}

#[test]
fn unicode_words_punctuation_combining_marks_and_empty_text() {
    let mut s = words();
    let body = "Grüße don't e\u{301}lan, foo_bar";
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "text", body, &[]),
    );
    for word in ["Grüße", "don't", "e\u{301}lan", ",", " ", "foo_bar"] {
        let start = body.find(word).unwrap();
        begin_text_drag(&mut lens(&mut s), "block".into(), start, 2);
        selected(&s, start, start + word.len());
    }
    begin_text_drag(&mut lens(&mut s), "block".into(), body.len(), 2);
    selected(&s, body.find("foo_bar").unwrap(), body.len());
    s.records.insert(
        Pointer::block("block", "space"),
        editable("block", "text", "", &[]),
    );
    begin_text_drag(&mut lens(&mut s), "block".into(), 0, 2);
    selected(&s, 0, 0);
}

#[test]
fn word_drag_across_blocks_in_both_directions_and_back() {
    let mut s = words();
    let start = "Äpfel, ".len();
    let end = start + "schöne".len();
    begin_text_drag(&mut lens(&mut s), "block".into(), start + 2, 2);
    extend_text_drag(&mut lens(&mut s), "after".into(), 2);
    assert_eq!(
        s.editor.selection,
        Some(Selection::Cross {
            anchor_block: "block".into(),
            anchor: start,
            focus_block: "after".into(),
            focus: 5
        })
    );
    extend_text_drag(&mut lens(&mut s), "before".into(), 10);
    assert_eq!(
        s.editor.selection,
        Some(Selection::Cross {
            anchor_block: "block".into(),
            anchor: end,
            focus_block: "before".into(),
            focus: 8
        })
    );
    extend_text_drag(&mut lens(&mut s), "block".into(), start + 2);
    selected(&s, start, end);
}

#[test]
fn triple_click_drag_extends_full_text_and_single_click_stays_character_granular() {
    let mut s = words();
    begin_text_drag(&mut lens(&mut s), "block".into(), 9, 3);
    assert_eq!(
        s.editor.selection,
        Some(Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: "Äpfel, schöne Wörter!".len()
        })
    );
    extend_text_drag(&mut lens(&mut s), "before".into(), 1);
    assert_eq!(
        s.editor.selection,
        Some(Selection::Cross {
            anchor_block: "block".into(),
            anchor: "Äpfel, schöne Wörter!".len(),
            focus_block: "before".into(),
            focus: 0
        })
    );
    extend_text_drag(&mut lens(&mut s), "after".into(), 1);
    assert_eq!(
        s.editor.selection,
        Some(Selection::Cross {
            anchor_block: "block".into(),
            anchor: 0,
            focus_block: "after".into(),
            focus: "Later words".len()
        })
    );
    extend_text_drag(&mut lens(&mut s), "block".into(), 12);
    selected(&s, 0, "Äpfel, schöne Wörter!".len());
    begin_text_drag(&mut lens(&mut s), "block".into(), 9, 1);
    extend_text_drag(&mut lens(&mut s), "block".into(), 12);
    selected(&s, 9, 12);
}

#[test]
fn triple_click_typing_paste_and_backspace_replace_text_preserving_block() {
    for action in ["type", "paste", "backspace"] {
        let mut s = words();
        s.records.insert(
            Pointer::block("block", "space"),
            editable("block", "sub_header", "Äpfel, schöne Wörter!", &[]),
        );
        let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
        rt.frame(0.0);
        let (x, y) = rt.find("text-block").unwrap();
        for _ in 0..3 {
            rt.pointer_down(x, y);
            rt.frame(0.03);
            rt.pointer_up(x, y);
            rt.frame(0.06);
        }
        selected(&rt.state, 0, "Äpfel, schöne Wörter!".len());
        match action {
            "type" => send(&mut rt, Key::Text("Replacement".into()), Mods::default()),
            "paste" => {
                rt.update(|s, tx| {
                    lens(s).on_paste(&rune::ClipboardContent::new("Replacement"), tx)
                });
                rt.frame(0.02);
            }
            _ => send(&mut rt, Key::Backspace, Mods::default()),
        }
        assert_eq!(
            value(&rt.state, "block"),
            if action == "backspace" {
                ""
            } else {
                "Replacement"
            },
            "{action}"
        );
        assert_eq!(
            rt.state.records.block("block").unwrap().block_type(),
            "sub_header",
            "{action}"
        );
        assert_eq!(value(&rt.state, "before"), "Earlier words");
        assert_eq!(value(&rt.state, "after"), "Later words");
    }
}

#[test]
fn held_double_and_triple_clicks_use_granularity_through_mouse_handlers() {
    let mut rt = Runtime::new(words(), view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let point = |rt: &Runtime<State>, at| {
        let flow = rt.text_flow("text-block").unwrap();
        let rect =
            flow.layout
                .view()
                .caret(at, rune::text::parley::Affinity::Downstream, flow.scale);
        (
            flow.origin[0] + rect.x0 as f32,
            flow.origin[1] + ((rect.y0 + rect.y1) * 0.5) as f32,
        )
    };
    let (x, y) = point(&rt, "Äpfel, sch".len());
    let (right, _) = point(&rt, "Äpfel, schöne Wö".len());
    let (left, _) = point(&rt, 2);
    // Use one stable point for the two presses, then move while held.
    rt.pointer_down(x, y);
    rt.frame(0.05);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    rt.pointer_down(x, y);
    rt.frame(0.01);
    assert!(
        matches!(&rt.state.editor.selection, Some(Selection::Text { anchor, focus, .. }) if anchor < focus)
    );
    let original = rt.state.editor.selection.clone();
    rt.pointer_move(right, y);
    rt.frame(0.01);
    assert!(
        matches!(&rt.state.editor.selection, Some(Selection::Text { focus, .. }) if *focus == "Äpfel, schöne Wörter".len()),
        "{:?}",
        rt.state.editor.selection
    );
    rt.pointer_move(left, y);
    rt.frame(0.01);
    assert!(
        matches!(
            &rt.state.editor.selection,
            Some(Selection::Text { focus: 0, .. })
        ),
        "{:?}",
        rt.state.editor.selection
    );
    rt.pointer_move(x, y);
    rt.frame(0.01);
    assert_eq!(rt.state.editor.selection, original);
    let (x2, y2) = rt.find("text-after").unwrap();
    rt.pointer_move(x2, y2);
    rt.frame(0.01);
    rt.frame(0.01);
    assert!(
        matches!(&rt.state.editor.selection, Some(Selection::Cross { focus_block, .. }) if focus_block == "after"),
        "{:?}",
        rt.state.editor.selection
    );
    rt.pointer_move(x, y);
    rt.frame(0.01);
    rt.pointer_up(x, y);
    rt.frame(0.01);
    rt.pointer_down(x, y);
    rt.frame(0.01);
    assert_eq!(
        rt.state.editor.selection,
        Some(Selection::Text {
            block: "block".into(),
            anchor: 0,
            focus: "Äpfel, schöne Wörter!".len()
        })
    );
    rt.pointer_move(x2, y2);
    rt.frame(0.01);
    rt.frame(0.01);
    assert_eq!(
        rt.state.editor.selection,
        Some(Selection::Cross {
            anchor_block: "block".into(),
            anchor: 0,
            focus_block: "after".into(),
            focus: "Later words".len()
        })
    );
}
