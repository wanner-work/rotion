//! Block-type editing: code, callouts, quotes, equations.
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

/// A page with the given blocks (id, kind, parent, text, children, format); the caret
/// goes into `focus` by a click.
fn page(blocks: &[(&str, &str, &str, &str, &[&str], serde_json::Value)], top: &[&str], focus: &str) -> Runtime<State> {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", top));
    for (id, kind, parent, text, content, format) in blocks {
        s.records.insert(Pointer::block(*id, "space"), rec(id, kind, parent, text, content, format.clone()));
    }
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let (x, y) = rt.find(&format!("text-{focus}")).or_else(|| rt.find(&format!("equation-{focus}"))).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    rt
}

fn children(s: &State, id: &str) -> Vec<String> {
    s.records.block(id).unwrap().content_ids().map(str::to_owned).collect()
}
fn kind(s: &State, id: &str) -> String {
    s.records.block(id).unwrap().block_type().to_owned()
}
fn alive(s: &State, id: &str) -> bool {
    s.records.block(id).unwrap().alive()
}
fn caret(s: &State) -> Option<(String, usize)> {
    match &s.editor.selection {
        Some(input::Selection::Text { block, focus, .. }) => Some((block.clone(), *focus)),
        _ => None,
    }
}
fn press(rt: &mut Runtime<State>, key: Key) {
    send(rt, key, Mods::default());
}
fn shift(rt: &mut Runtime<State>, key: Key) {
    send(rt, key, Mods { shift: true, ..Mods::default() });
}

#[test]
fn empty_page_shows_a_placeholder_only_when_editable() {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "", &[]));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("empty-page-placeholder").is_some(), "editable empty page shows a hint");
    let a11y = rt.accessibility_json().to_string();
    assert!(a11y.contains("Press Enter to continue…"), "placeholder text is rendered: {a11y}");
    rt.update(|s, tx| { s.env.read_only = true; tx.instant(); });
    rt.frame(0.02);
    assert!(rt.find("empty-page-placeholder").is_none(), "read-only empty page has no placeholder");
}

#[test]
fn code_tab_indents_and_enter_keeps_indentation() {
    let mut rt = page(&[("code", "code", "page", "fn main() {", &[], json!({}))], &["code"], "code");
    press(&mut rt, Key::End);
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Tab);
    press(&mut rt, Key::Text("x".into()));
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Text("y".into()));
    assert_eq!(value(&rt.state, "code"), "fn main() {\n  x\n  y");
    assert_eq!(children(&rt.state, "page"), ["code"], "Enter stays inside the code block");
    shift(&mut rt, Key::Tab);
    assert_eq!(value(&rt.state, "code"), "fn main() {\n  x\ny");
    assert_eq!(caret(&rt.state), Some(("code".into(), "fn main() {\n  x\ny".len())));
}

#[test]
fn code_backspace_at_start_never_merges_and_empty_turns_into_text() {
    let mut rt = page(&[
        ("above", "text", "page", "Above", &[], json!({})),
        ("code", "code", "page", "let a = 1;", &[], json!({})),
    ], &["above", "code"], "code");
    press(&mut rt, Key::Home);
    press(&mut rt, Key::Backspace);
    assert_eq!(value(&rt.state, "above"), "Above");
    assert_eq!(value(&rt.state, "code"), "let a = 1;");
    assert_eq!(kind(&rt.state, "code"), "code");
}

#[test]
fn backspace_at_start_of_a_callout_unwraps_it() {
    let v2 = json!({"callout_version": 2, "page_icon": "💡", "block_color": "gray_background"});
    let mut rt = page(&[
        ("above", "text", "page", "Above", &[], json!({})),
        ("callout", "callout", "page", "", &["first", "second"], v2),
        ("first", "text", "callout", "First", &[], json!({})),
        ("second", "text", "callout", "Second", &[], json!({})),
    ], &["above", "callout"], "first");
    press(&mut rt, Key::Home);
    press(&mut rt, Key::Backspace);
    assert_eq!(children(&rt.state, "page"), ["above", "first", "second"]);
    assert!(!alive(&rt.state, "callout"));
    assert_eq!(value(&rt.state, "above"), "Above", "no merge into the block above");
    assert_eq!(caret(&rt.state), Some(("first".into(), 0)));
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Mods::default() });
    assert_eq!(children(&rt.state, "page"), ["above", "callout"]);
    assert_eq!(children(&rt.state, "callout"), ["first", "second"]);
}

#[test]
fn enter_on_an_empty_last_callout_line_steps_out() {
    let v2 = json!({"callout_version": 2, "page_icon": "💡", "block_color": "gray_background"});
    let mut rt = page(&[
        ("callout", "callout", "page", "", &["first"], v2),
        ("first", "text", "callout", "Inside", &[], json!({})),
    ], &["callout"], "first");
    press(&mut rt, Key::End);
    press(&mut rt, Key::Enter);
    let inside = children(&rt.state, "callout");
    assert_eq!(inside.len(), 2, "Enter adds a line inside the callout");
    let new_line = inside[1].clone();
    press(&mut rt, Key::Enter);
    assert_eq!(children(&rt.state, "callout"), ["first"]);
    assert_eq!(children(&rt.state, "page"), ["callout".to_owned(), new_line.clone()]);
    assert_eq!(caret(&rt.state), Some((new_line, 0)));
}

#[test]
fn enter_in_a_legacy_callout_continues_inside() {
    let mut rt = page(&[("callout", "callout", "page", "Note", &[], json!({"page_icon": "🗒️"}))], &["callout"], "callout");
    press(&mut rt, Key::End);
    press(&mut rt, Key::Enter);
    assert_eq!(children(&rt.state, "page"), ["callout"]);
    let inside = children(&rt.state, "callout");
    assert_eq!(inside.len(), 1);
    assert_eq!(caret(&rt.state), Some((inside[0].clone(), 0)));
}

#[test]
fn quote_enter_continues_with_text_and_empty_quote_becomes_text() {
    let mut rt = page(&[("quote", "quote", "page", "Said", &[], json!({}))], &["quote"], "quote");
    press(&mut rt, Key::End);
    shift(&mut rt, Key::Enter);
    press(&mut rt, Key::Text("more".into()));
    assert_eq!(value(&rt.state, "quote"), "Said\nmore", "Shift+Enter breaks the line inside");
    press(&mut rt, Key::Enter);
    let ids = children(&rt.state, "page");
    assert_eq!(ids.len(), 2);
    assert_eq!(kind(&rt.state, &ids[1]), "text");

    let mut rt = page(&[("quote", "quote", "page", "", &[], json!({}))], &["quote"], "quote");
    press(&mut rt, Key::Enter);
    assert_eq!(kind(&rt.state, "quote"), "text");
    assert_eq!(children(&rt.state, "page"), ["quote"]);
}

#[test]
fn typed_list_marker_sets_the_list_format() {
    for (typed, format) in [("1. ", json!(null)), ("a. ", json!("letters")), ("i. ", json!("roman"))] {
        let mut rt = page(&[("b", "text", "page", "", &[], json!({}))], &["b"], "b");
        for c in typed.chars() {
            press(&mut rt, Key::Text(c.to_string()));
        }
        assert_eq!(kind(&rt.state, "b"), "numbered_list", "{typed:?}");
        assert_eq!(rt.state.records.block("b").unwrap().format()["list_format"], format, "{typed:?}");

        // Typed in front of existing text, too.
        let mut rt = page(&[("b", "text", "page", "Einkaufen", &[], json!({}))], &["b"], "b");
        press(&mut rt, Key::Home);
        for c in typed.chars() {
            press(&mut rt, Key::Text(c.to_string()));
        }
        assert_eq!(kind(&rt.state, "b"), "numbered_list", "{typed:?}");
        assert_eq!(value(&rt.state, "b"), "Einkaufen", "{typed:?}");
        assert_eq!(rt.state.records.block("b").unwrap().format()["list_format"], format, "{typed:?}");
    }
}

#[test]
fn list_markers_typed_before_existing_text_convert_the_paragraph() {
    for (typed, expected) in [
        ("- ", "bulleted_list"),
        ("* ", "bulleted_list"),
        ("[]", "to_do"),
        ("1. ", "numbered_list"),
        ("a. ", "numbered_list"),
        ("# ", "header"),
        ("## ", "sub_header"),
        ("### ", "sub_sub_header"),
        ("#### ", "header_4"),
    ] {
        let mut rt = page(&[("b", "text", "page", "Einkaufen", &[], json!({}))], &["b"], "b");
        press(&mut rt, Key::Home);
        for c in typed.chars() {
            press(&mut rt, Key::Text(c.to_string()));
        }
        assert_eq!(kind(&rt.state, "b"), expected, "{typed:?}");
        assert_eq!(value(&rt.state, "b"), "Einkaufen", "{typed:?}");
        assert_eq!(caret(&rt.state), Some(("b".into(), 0)), "{typed:?}");
    }

    // Undo brings back the paragraph with the typed marker.
    let mut rt = page(&[("b", "text", "page", "Einkaufen", &[], json!({}))], &["b"], "b");
    press(&mut rt, Key::Home);
    press(&mut rt, Key::Text("-".into()));
    press(&mut rt, Key::Text(" ".into()));
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Mods::default() });
    assert_eq!(kind(&rt.state, "b"), "text");
    assert_eq!(value(&rt.state, "b"), "- Einkaufen");

    // Not at the very start, or in a block that is already a list: nothing changes.
    let mut rt = page(&[("b", "text", "page", "Ein kaufen", &[], json!({}))], &["b"], "b");
    press(&mut rt, Key::Home);
    press(&mut rt, Key::Right);
    press(&mut rt, Key::Text("-".into()));
    press(&mut rt, Key::Text(" ".into()));
    assert_eq!(kind(&rt.state, "b"), "text");
    assert_eq!(value(&rt.state, "b"), "E- in kaufen");
    let mut rt = page(&[("b", "bulleted_list", "page", "Einkaufen", &[], json!({}))], &["b"], "b");
    press(&mut rt, Key::Home);
    press(&mut rt, Key::Text("[".into()));
    press(&mut rt, Key::Text("]".into()));
    assert_eq!(kind(&rt.state, "b"), "bulleted_list");
    assert_eq!(value(&rt.state, "b"), "[]Einkaufen");
}

#[test]
fn quote_markdown_shortcut_and_slash() {
    let mut rt = page(&[("b", "text", "page", "", &[], json!({}))], &["b"], "b");
    press(&mut rt, Key::Text("\"".into()));
    press(&mut rt, Key::Text(" ".into()));
    assert_eq!(kind(&rt.state, "b"), "quote");
    assert_eq!(value(&rt.state, "b"), "");

    let mut rt = page(&[("b", "text", "page", "", &[], json!({}))], &["b"], "b");
    for c in "/quote".chars() {
        press(&mut rt, Key::Text(c.to_string()));
    }
    press(&mut rt, Key::Enter);
    let ids = children(&rt.state, "page");
    assert_eq!(ids.len(), 1);
    assert_eq!(kind(&rt.state, &ids[0]), "quote");
}

#[test]
fn equation_keeps_tex_and_enter_continues_below() {
    let mut rt = page(&[("eq", "equation", "page", "a", &[], json!({}))], &["eq"], "eq");
    press(&mut rt, Key::End);
    for c in "->b...".chars() {
        press(&mut rt, Key::Text(c.to_string()));
    }
    assert_eq!(value(&rt.state, "eq"), "a->b...", "no typography in TeX");
    press(&mut rt, Key::Enter);
    let ids = children(&rt.state, "page");
    assert_eq!(ids.len(), 2);
    assert_eq!(value(&rt.state, "eq"), "a->b...");
    assert_eq!(kind(&rt.state, &ids[1]), "text");
    assert_eq!(caret(&rt.state), Some((ids[1].clone(), 0)));
}

#[test]
fn youtube_embed_and_bookmark_cards_render_and_open_links() {
    let mut s = state();
    s.records.insert(
        Pointer::block("page", "space"),
        editable("page", "page", "Title", &["yt", "em", "bm"]),
    );
    let mut add = |id: &str, kind: &str, properties: serde_json::Value, format: serde_json::Value| {
        s.records.insert(
            Pointer::block(id, "space"),
            Record::new(
                json!({"id":id,"type":kind,"space_id":"space","parent_id":"page","parent_table":"block","alive":true,
                    "properties":properties,"format":format}),
                None,
            ),
        );
    };
    add(
        "yt",
        "video",
        json!({"source": [["https://youtu.be/aqz-KE-bpKQ"]], "title": [["Product Demo"]]}),
        json!({"display_source": "https://youtu.be/aqz-KE-bpKQ", "block_width": 500}),
    );
    add("em", "embed", json!({"source": [["https://www.openstreetmap.org/export/embed.html"]]}), json!({}));
    add(
        "bm",
        "bookmark",
        json!({"link": [["https://www.rust-lang.org"]], "title": [["Rust Programming Language"]], "description": [["A language empowering everyone."]]}),
        json!({"bookmark_icon": "https://www.rust-lang.org/favicon.ico", "bookmark_cover": "https://www.rust-lang.org/cover.png"}),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 900.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let elements = rt.elements();
    for key in ["file-yt", "youtube-open-yt", "embed-em", "embed-open-em", "bookmark-bm"] {
        assert!(elements.iter().any(|e| e.key.as_deref() == Some(key)), "missing {key}");
    }
    let text_values: Vec<String> = elements.iter().filter_map(|e| e.text.clone()).collect();
    assert!(text_values.iter().any(|t| t == "Product Demo"), "youtube title: {text_values:?}");
    assert!(text_values.iter().any(|t| t == "Open on YouTube"), "youtube action: {text_values:?}");
    assert!(text_values.iter().any(|t| t == "openstreetmap.org"), "embed domain: {text_values:?}");
    assert!(text_values.iter().any(|t| t == "Open"), "embed open button: {text_values:?}");
    assert!(text_values.iter().any(|t| t == "Rust Programming Language"), "bookmark title: {text_values:?}");
    // Clicking the YouTube card and the embed card opens their URLs in the browser.
    for (key, expected) in [
        ("file-yt", "https://youtu.be/aqz-KE-bpKQ"),
        ("embed-em", "https://www.openstreetmap.org/export/embed.html"),
    ] {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(
            rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::OpenUrl(url) if url == expected)),
            "{key} opens {expected}"
        );
    }
}

#[test]
fn slash_menu_offers_every_block_kind_it_lists() {
    for kind in ["quote", "code", "callout", "divider", "equation", "toggle_header"] {
        assert!(menus::matches("").iter().any(|c| c.kind == kind), "{kind}");
    }
}

/// Both features meet in a code block: a double-click drag selects word by word across
/// lines, and Tab then indents every touched line and keeps them selected.
#[test]
fn code_word_drag_then_tab_indents_the_selected_lines() {
    let body = "let alpha = 1;\nlet gamma = 2;";
    let mut rt = page(&[("code", "code", "page", body, &[], json!({}))], &["code"], "code");
    rt.frame(1.0); // past the double-click window of the focusing click
    let point = |rt: &Runtime<State>, at: usize| {
        let flow = rt.text_flow("text-code").unwrap();
        let rect = flow.layout.view().caret(at, rune::text::parley::Affinity::Downstream, flow.scale);
        (flow.origin[0] + rect.x0 as f32 + 2.0, flow.origin[1] + ((rect.y0 + rect.y1) * 0.5) as f32)
    };
    let (x, y) = point(&rt, body.find("alpha").unwrap() + 1);
    let (x2, y2) = point(&rt, body.find("gamma").unwrap() + 1);
    rt.pointer_down(x, y);
    rt.frame(0.05);
    rt.pointer_up(x, y);
    rt.frame(0.05);
    rt.pointer_down(x, y);
    rt.frame(0.01);
    assert_eq!(rt.state.editor.selection, Some(input::Selection::Text { block: "code".into(), anchor: 4, focus: 9 }));
    rt.pointer_move(x2, y2);
    rt.frame(0.01);
    rt.pointer_up(x2, y2);
    rt.frame(0.01);
    let gamma_end = body.find("gamma").unwrap() + "gamma".len();
    assert_eq!(rt.state.editor.selection, Some(input::Selection::Text { block: "code".into(), anchor: 4, focus: gamma_end }));
    press(&mut rt, Key::Tab);
    assert_eq!(value(&rt.state, "code"), "  let alpha = 1;\n  let gamma = 2;");
    assert_eq!(rt.state.editor.selection, Some(input::Selection::Text { block: "code".into(), anchor: 6, focus: gamma_end + 4 }));
    assert_eq!(children(&rt.state, "page"), ["code"], "Tab never nests the code block");
}

#[test]
fn code_wrap_controls_whether_long_lines_wrap() {
    let long = "let value = some_function(argument_one, argument_two); ".repeat(8);
    let nowrap = page(
        &[("code", "code", "page", &long, &[], json!({}))],
        &["code"],
        "code",
    );
    let wrapped = page(
        &[("code", "code", "page", &long, &[], json!({"code_wrap": true}))],
        &["code"],
        "code",
    );
    let nowrap_h = nowrap.presented("text-code").unwrap().0[3];
    let wrapped_h = wrapped.presented("text-code").unwrap().0[3];
    assert!(
        wrapped_h > nowrap_h * 2.0,
        "code_wrap should wrap long code lines: wrapped {wrapped_h} vs nowrap {nowrap_h}"
    );
}
