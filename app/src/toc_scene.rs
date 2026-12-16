//! Editor scene for the table of contents block and the floating outline: a page
//! whose first block is a table of contents, with H1/H2/H3 headings (one inside a
//! closed toggle) and enough paragraphs to scroll. Run with --scene toc.
use crate::{state::AppState, tabs::Location};
use serde_json::{Value, json};

pub fn install(s: &mut AppState) {
    crate::scene::install_world(s);
    s.merge_records(&fixture());
    crate::flows::set_tab_location(s, Location::Page("toc-page".into()));
    // Start slightly scrolled so the first heading is in view and its floating dash is
    // active, while the title and table of contents block still show at the top.
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.set_scroll_y(45.0);
    }
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn block(id: &str, kind: &str, parent: &str, title: &str, content: &[&str], format: Value) -> (String, Value) {
    let mut crdt = notion_model::CrdtText::empty();
    if !title.is_empty() {
        let _ = crdt.insert_text(&notion_model::ClientId::new(), 0, title);
    }
    (
        id.to_owned(),
        json!({"value": {
            "id": id, "type": kind, "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": parent, "parent_table": "block",
            "properties": {"title": [[title]]}, "content": content, "format": format,
            "crdt_data": crdt.to_data(), "crdt_format_version": 1,
        }}),
    )
}

fn fixture() -> Value {
    let long = "A table of contents lists every heading in the page in document order, \
        including headings inside columns and closed toggles, and scrolls a heading \
        near the top of the viewport when its entry is clicked.";
    let more = "The floating outline on the right mirrors the same headings as a small \
        stack of dashes: the current section is dark, and hovering the stack opens a \
        card with every entry. Both stay out of the way until they are needed.";
    let tail = "This paragraph is only here to make the page tall enough to scroll, so the \
        current section marker in the floating outline changes as the reader moves down \
        the page. Everything follows Notion's measured metrics and stays quiet.";
    let blocks = [
        block(
            "toc-page",
            "page",
            "space-1",
            "Field guide",
            &[
                "toc-block",
                "h1-overview",
                "p-overview-1",
                "p-overview-2",
                "h2-details",
                "p-details-1",
                "toggle-deep",
                "p-long-1",
                "p-long-2",
                "p-long-3",
                "p-long-4",
                "p-long-5",
            ],
            json!({}),
        ),
        block(
            "toc-block",
            "table_of_contents",
            "toc-page",
            "",
            &[],
            json!({"block_color": "gray"}),
        ),
        block("h1-overview", "header", "toc-page", "Overview", &[], json!({})),
        block("p-overview-1", "text", "toc-page", long, &[], json!({})),
        block("p-overview-2", "text", "toc-page", more, &[], json!({})),
        block("h2-details", "sub_header", "toc-page", "Details", &[], json!({})),
        block("p-details-1", "text", "toc-page", tail, &[], json!({})),
        block(
            "toggle-deep",
            "toggle",
            "toc-page",
            "Advanced",
            &["h3-inside", "p-inside"],
            json!({}),
        ),
        block("h3-inside", "sub_sub_header", "toggle-deep", "Inside the toggle", &[], json!({})),
        block("p-inside", "text", "toggle-deep", long, &[], json!({})),
        block("p-long-1", "text", "toc-page", more, &[], json!({})),
        block("p-long-2", "text", "toc-page", tail, &[], json!({})),
        block("p-long-3", "text", "toc-page", long, &[], json!({})),
        block("p-long-4", "text", "toc-page", more, &[], json!({})),
        block("p-long-5", "text", "toc-page", tail, &[], json!({})),
    ];
    let map: serde_json::Map<String, Value> = blocks.into_iter().collect();
    json!({"recordMap": {"block": map}})
}