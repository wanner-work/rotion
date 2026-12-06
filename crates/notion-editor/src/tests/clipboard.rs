//! Copy/paste keeps block types, like Notion.
use super::*;

fn cmd() -> Mods {
    Mods { cmd: true, ..Mods::default() }
}

fn rec(id: &str, kind: &str, parent: &str, text: &str, content: &[&str], extra: serde_json::Value) -> Record {
    let mut crdt = CrdtText::empty();
    if !text.is_empty() {
        crdt.insert_text(&ClientId::new(), 0, text).unwrap();
    }
    let mut value = json!({"id":id,"type":kind,"space_id":"space","parent_id":parent,"parent_table":"block","alive":true,
        "properties":{"title":[[text]]},"content":content,"crdt_data":crdt.to_data(),"crdt_format_version":1});
    for (key, v) in extra.as_object().cloned().unwrap_or_default() {
        if key == "properties" {
            for (p, pv) in v.as_object().unwrap() {
                value["properties"][p] = pv.clone();
            }
        } else {
            value[&key] = v;
        }
    }
    Record::new(value, None)
}

/// A page with a mix of block types, an empty line at the end and a memory clipboard.
fn page() -> (Runtime<State>, rune::clipboard::MemoryClipboard) {
    let mut s = state();
    let top = ["h", "todo", "list", "code", "callout", "para", "empty"];
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &top));
    for record in [
        rec("h", "sub_header", "page", "Heading", &[], json!({})),
        rec("todo", "to_do", "page", "Done task", &[], json!({"properties":{"checked":[["Yes"]]}})),
        rec("list", "bulleted_list", "page", "Parent", &["child"], json!({"format":{"block_color":"red"}})),
        rec("child", "numbered_list", "list", "Child", &[], json!({})),
        rec("code", "code", "page", "let x = 1;", &[], json!({"properties":{"language":[["Rust"]]}})),
        rec("callout", "callout", "page", "Note", &[], json!({"format":{"page_icon":"💡","block_color":"gray_background"}})),
        rec("para", "text", "page", "Hello world", &[], json!({})),
        rec("empty", "text", "page", "", &[], json!({})),
    ] {
        let id = record.value["id"].as_str().unwrap().to_owned();
        s.records.insert(Pointer::block(&id, "space"), record);
    }
    let board = rune::clipboard::memory();
    let mut rt = Runtime::new(s, view, (1000.0, 1200.0), Env::new(false, 1.0));
    rt.use_clipboard(&board);
    rt.frame(0.0);
    rt.update(|_, tx| tx.focus("editor-scroll-page", false));
    rt.update(|s, _| s.editor.focused = true);
    rt.frame(0.0);
    (rt, board)
}

fn select(rt: &mut Runtime<State>, selection: input::Selection) {
    rt.update(move |s, _| s.editor.selection = Some(selection));
    rt.frame(0.0);
}
fn copy(rt: &mut Runtime<State>) {
    send(rt, Key::Command('c'), cmd());
}
fn paste_at(rt: &mut Runtime<State>, block: &str, offset: usize) {
    select(rt, input::Selection::caret(block.into(), offset));
    send(rt, Key::Command('v'), cmd());
    rt.frame(0.05);
    rt.frame(0.05);
}
fn top(s: &State) -> Vec<String> {
    s.records.block("page").unwrap().content_ids().map(str::to_owned).collect()
}
fn kind(s: &State, id: &str) -> String {
    s.records.block(id).unwrap().block_type().to_owned()
}
fn children(s: &State, id: &str) -> Vec<String> {
    s.records.block(id).unwrap().content_ids().map(str::to_owned).collect()
}
fn undo(rt: &mut Runtime<State>) {
    send(rt, Key::Command('z'), cmd());
}

#[test]
fn copied_heading_pasted_into_empty_line_becomes_heading_and_undoes_in_one_step() {
    let (mut rt, board) = page();
    select(&mut rt, input::Selection::Blocks(vec!["h".into()]));
    copy(&mut rt);
    let content = board.content().unwrap();
    assert_eq!(content.text(), "## Heading");
    assert!(content.html().unwrap().contains("<h2>Heading</h2>"));
    let undo_before = rt.state.editor.undo.len();
    paste_at(&mut rt, "empty", 0);
    assert_eq!(kind(&rt.state, "empty"), "sub_header");
    assert_eq!(value(&rt.state, "empty"), "Heading");
    assert_eq!(top(&rt.state).len(), 7, "the empty line itself became the heading");
    assert_eq!(rt.state.editor.undo.len(), undo_before + 1);
    // The edit goes out as transactions (the sync write path).
    assert!(rt.state.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, flush_now: true }
        if transactions.iter().flat_map(|t| &t.operations).any(|o| o.command == "insertText"))));
    undo(&mut rt);
    assert_eq!(kind(&rt.state, "empty"), "text");
    assert_eq!(value(&rt.state, "empty"), "");
}

#[test]
fn whole_text_of_a_heading_keeps_its_type_but_a_part_merges_as_text() {
    let (mut rt, board) = page();
    select(&mut rt, input::Selection::Text { block: "h".into(), anchor: 0, focus: 7 });
    copy(&mut rt);
    assert_eq!(board.content().unwrap().text(), "Heading");
    paste_at(&mut rt, "empty", 0);
    assert_eq!(kind(&rt.state, "empty"), "sub_header");
    assert_eq!(value(&rt.state, "empty"), "Heading");
    // A part of the heading's text pasted into a paragraph merges inline.
    select(&mut rt, input::Selection::Text { block: "h".into(), anchor: 0, focus: 4 });
    copy(&mut rt);
    paste_at(&mut rt, "para", 5);
    assert_eq!(value(&rt.state, "para"), "HelloHead world");
    assert_eq!(kind(&rt.state, "para"), "text");
    assert_eq!(top(&rt.state).len(), 7);
}

#[test]
fn block_selection_round_trips_types_properties_format_and_children() {
    let (mut rt, board) = page();
    let ids = ["h", "todo", "list", "code", "callout"].map(String::from).to_vec();
    select(&mut rt, input::Selection::Blocks(ids));
    copy(&mut rt);
    let content = board.content().unwrap();
    assert_eq!(
        content.text(),
        "## Heading\n- [x] Done task\n- Parent\n  1. Child\n```rust\nlet x = 1;\n```\nNote"
    );
    let html = content.html().unwrap();
    assert!(html.contains("<ul><li>[x] Done task</li><li>Parent<ol><li>Child</li></ol></li></ul>"), "{html}");
    assert!(html.contains("<pre><code class=\"language-rust\">let x = 1;</code></pre>"), "{html}");
    assert!(html.contains("<aside>💡 Note</aside>"), "{html}");

    let undo_before = rt.state.editor.undo.len();
    paste_at(&mut rt, "empty", 0);
    let s = &rt.state;
    let top = top(s);
    assert_eq!(top.len(), 11);
    // The empty line became the heading, the others follow it.
    assert_eq!(top[6], "empty");
    let pasted = &top[6..];
    let kinds: Vec<_> = pasted.iter().map(|id| kind(s, id)).collect();
    assert_eq!(kinds, ["sub_header", "to_do", "bulleted_list", "code", "callout"]);
    let texts: Vec<_> = pasted.iter().map(|id| value(s, id)).collect();
    assert_eq!(texts, ["Heading", "Done task", "Parent", "let x = 1;", "Note"]);
    assert!(s.records.block(&pasted[1]).unwrap().checked());
    assert_eq!(s.records.block(&pasted[2]).unwrap().format()["block_color"], "red");
    let nested = children(s, &pasted[2]);
    assert_eq!(nested.len(), 1);
    assert_eq!(kind(s, &nested[0]), "numbered_list");
    assert_eq!(value(s, &nested[0]), "Child");
    assert_eq!(s.records.block(&nested[0]).unwrap().parent_id(), Some(pasted[2].as_str()));
    assert_eq!(s.records.block(&pasted[3]).unwrap().properties()["language"], json!([["Rust"]]));
    assert_eq!(s.records.block(&pasted[4]).unwrap().format()["page_icon"], "💡");
    assert_eq!(s.records.block(&pasted[4]).unwrap().format()["block_color"], "gray_background");
    // The caret ends in the last pasted block.
    assert_eq!(s.editor.selection, Some(input::Selection::caret(pasted[4].clone(), 4)));
    // One undo step removes everything.
    assert_eq!(s.editor.undo.len(), undo_before + 1);
    undo(&mut rt);
    let s = &rt.state;
    let alive: Vec<_> = s.records.block("page").unwrap().content_ids()
        .filter(|id| s.records.block(id).unwrap().alive()).map(str::to_owned).collect();
    assert_eq!(alive, ["h", "todo", "list", "code", "callout", "para", "empty"]);
    assert_eq!(kind(s, "empty"), "text");
    assert_eq!(value(s, "empty"), "");
}

#[test]
fn multi_block_paste_into_text_merges_first_and_moves_the_tail() {
    let (mut rt, _board) = page();
    select(&mut rt, input::Selection::Blocks(vec!["h".into(), "todo".into()]));
    copy(&mut rt);
    paste_at(&mut rt, "para", 6); // "Hello |world"
    let s = &rt.state;
    let top = top(s);
    assert_eq!(top.len(), 8);
    assert_eq!(value(s, "para"), "Hello Heading");
    assert_eq!(kind(s, "para"), "text");
    assert_eq!(kind(s, &top[6]), "to_do");
    assert_eq!(value(s, &top[6]), "Done taskworld");
    assert_eq!(s.editor.selection, Some(input::Selection::caret(top[6].clone(), 9)));
    undo(&mut rt);
    assert_eq!(value(&rt.state, "para"), "Hello world");
}

#[test]
fn paste_into_the_page_title_is_plain_text_only() {
    let (mut rt, _board) = page();
    let ids = ["h", "todo", "list"].map(String::from).to_vec();
    select(&mut rt, input::Selection::Blocks(ids));
    copy(&mut rt);
    let undo_before = rt.state.editor.undo.len();
    paste_at(&mut rt, "page", 5); // "Title|"
    let s = &rt.state;
    assert_eq!(value(s, "page"), "TitleHeading Done task Parent Child");
    assert_eq!(kind(s, "page"), "page");
    assert_eq!(top(s).len(), 7, "no blocks were added");
    assert_eq!(s.editor.undo.len(), undo_before + 1);
    // Formatting does not come along either.
    let page = s.records.block("page").unwrap();
    let segments = page.crdt().map(|t| t.segments()).unwrap_or_else(|_| page.title_segments());
    assert!(segments.iter().all(|seg| seg.marks.is_empty()), "{segments:?}");
    undo(&mut rt);
    assert_eq!(value(&rt.state, "page"), "Title");
}

#[test]
fn pasting_with_blocks_selected_inserts_after_them() {
    let (mut rt, _board) = page();
    select(&mut rt, input::Selection::Blocks(vec!["h".into()]));
    copy(&mut rt);
    select(&mut rt, input::Selection::Blocks(vec!["para".into()]));
    send(&mut rt, Key::Command('v'), cmd());
    rt.frame(0.05);
    rt.frame(0.05);
    let top = top(&rt.state);
    assert_eq!(top[5], "para");
    assert_eq!(kind(&rt.state, &top[6]), "sub_header");
    assert_eq!(value(&rt.state, &top[6]), "Heading");
}

#[test]
fn notion_html_pastes_as_blocks() {
    let (mut rt, board) = page();
    // Notion's web client clipboard for a block selection (captured 2026-12), plus its markdown.
    board.set_content(
        rune::ClipboardContent::new("### Aufgaben\n\n- [x]  Keycloak\n- [ ]  Rollen")
            .with_html("<h3>Aufgaben</h3>\n<ul>\n<li>[x]  Keycloak</li>\n<li>[ ]  <strong>Rollen</strong></li>\n</ul>\n<!-- notionvc: a8ae -->"),
    );
    paste_at(&mut rt, "empty", 0);
    let s = &rt.state;
    let top = top(s);
    assert_eq!(top.len(), 9);
    assert_eq!(kind(s, "empty"), "sub_sub_header");
    assert_eq!(value(s, "empty"), "Aufgaben");
    assert_eq!((kind(s, &top[7]), value(s, &top[7])), ("to_do".into(), "Keycloak".into()));
    assert!(s.records.block(&top[7]).unwrap().checked());
    assert!(!s.records.block(&top[8]).unwrap().checked());
    assert!(s.records.block(&top[8]).unwrap().crdt().unwrap().spans().iter().any(|span| span.mark == notion_model::Mark::Bold));
}

#[test]
fn markdown_text_pastes_as_nested_blocks() {
    let (mut rt, _board) = page();
    select(&mut rt, input::Selection::caret("empty".into(), 0));
    rt.paste("# Title\n\n- one\n  - two\n- [x] done\n---\n1. first");
    rt.frame(0.05);
    let s = &rt.state;
    let top = top(s);
    assert_eq!(kind(s, "empty"), "header");
    let kinds: Vec<_> = top[7..].iter().map(|id| kind(s, id)).collect();
    assert_eq!(kinds, ["bulleted_list", "to_do", "divider", "numbered_list"]);
    let nested = children(s, &top[7]);
    assert_eq!((kind(s, &nested[0]), value(s, &nested[0])), ("bulleted_list".into(), "two".into()));
}

#[test]
fn paste_over_a_cross_block_selection_is_one_undo_step() {
    let (mut rt, _board) = page();
    select(&mut rt, input::Selection::Blocks(vec!["h".into()]));
    copy(&mut rt);
    let undo_before = rt.state.editor.undo.len();
    select(&mut rt, input::Selection::Cross { anchor_block: "callout".into(), anchor: 2, focus_block: "para".into(), focus: 5 });
    send(&mut rt, Key::Command('v'), cmd());
    rt.frame(0.05);
    rt.frame(0.05);
    assert_eq!(rt.state.editor.undo.len(), undo_before + 1);
    assert_eq!(value(&rt.state, "callout"), "NoHeading world");
    undo(&mut rt);
    assert_eq!(value(&rt.state, "callout"), "Note");
    assert_eq!(value(&rt.state, "para"), "Hello world");
}
#[test]
fn copy_synced_block_pastes_a_synced_reference() {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &["sync", "para", "empty"]));
    for record in [
        rec("sync", "transclusion_container", "page", "", &["sa"], json!({})),
        rec("sa", "text", "sync", "Shared text", &[], json!({})),
        rec("para", "text", "page", "Hello", &[], json!({})),
        rec("empty", "text", "page", "", &[], json!({})),
    ] {
        let id = record.value["id"].as_str().unwrap().to_owned();
        s.records.insert(Pointer::block(&id, "space"), record);
    }
    let board = rune::clipboard::memory();
    let mut rt = Runtime::new(s, view, (1000.0, 1200.0), Env::new(false, 1.0));
    rt.use_clipboard(&board);
    rt.frame(0.0);
    rt.update(|s, _| s.editor.focused = true);
    // The caret inside the synced block shows its toolbar; its copy button copies it.
    select(&mut rt, input::Selection::caret("sa".into(), 2));
    let (x, y) = rt.find("synced-sync-1-copy").expect("copy button");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
    let content = board.content().unwrap();
    assert_eq!(content.text(), "Shared text", "other apps get the content");

    // Into an empty line: a synced reference above it, the caret stays in the line.
    paste_at(&mut rt, "empty", 0);
    let ids = top(&rt.state);
    assert_eq!(ids.len(), 4);
    let reference = ids[2].clone();
    assert_eq!(ids[3], "empty");
    assert_eq!(kind(&rt.state, &reference), "transclusion_reference");
    let block = rt.state.records.block(&reference).unwrap();
    assert_eq!(block.format()["transclusion_reference_pointer"], json!({"id":"sync","spaceId":"space","table":"block"}));
    assert!(matches!(&rt.state.editor.selection, Some(input::Selection::Text { block, .. }) if block == "empty"));

    // Into a line with text: below it.
    paste_at(&mut rt, "para", 5);
    let ids = top(&rt.state);
    assert_eq!(ids.len(), 5);
    assert_eq!(ids[1], "para");
    assert_eq!(kind(&rt.state, &ids[2]), "transclusion_reference");
    assert_eq!(value(&rt.state, "para"), "Hello");
}
