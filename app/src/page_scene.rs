//! Full-width page and page-menu scenes: the "Layout Lab" page with text, a table,
//! an image placeholder and an inline database, either full width or normal with the
//! ••• page menu open on its Appearance & layout switches.

use crate::state::AppState;
use crate::tabs::Location;
use serde_json::{Value, json};

fn text(id: &str, kind: &str, parent: &str, body: &str, format: Value) -> (String, Value) {
    let mut crdt = notion_model::CrdtText::empty();
    if !body.is_empty() {
        let _ = crdt.insert_text(&notion_model::ClientId::new(), 0, body);
    }
    (
        id.to_owned(),
        json!({"value": {
            "id": id, "type": kind, "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": parent, "parent_table": "block",
            "properties": {"title": [[body]]},
            "format": format,
            "crdt_data": crdt.to_data(), "crdt_format_version": 1,
        }}),
    )
}

fn table_row(id: &str, values: [&str; 3]) -> (String, Value) {
    (
        id.to_owned(),
        json!({"value": {
            "id": id, "type": "table_row", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "fw-table", "parent_table": "block",
            "properties": {
                "lc1": [[values[0]]],
                "lc2": [[values[1]]],
                "lc3": [[values[2]]],
            },
        }}),
    )
}

fn fixture() -> Value {
    let blocks = [
        (
            "fw-page".to_owned(),
            json!({"value": {"value": {
                "id": "fw-page", "type": "page", "version": 1, "alive": true, "space_id": "space-1",
                "parent_id": "space-1", "parent_table": "space",
                "properties": {"title": [["Layout Lab"]]},
                "content": [
                    "fw-intro", "fw-h1", "fw-body", "fw-table", "fw-db", "fw-image",
                    "fw-note",
                ],
                "format": {},
            }}}),
        ),
        text(
            "fw-intro",
            "text",
            "fw-page",
            "This page is laid out full width: the text column runs from 96 pt inside the editor's left edge to 96 pt inside its right edge, with no 708 pt maximum. A normal page keeps the 708 pt column and centres it.",
            json!({}),
        ),
        text("fw-h1", "sub_header", "fw-page", "Quarterly plan", json!({})),
        text(
            "fw-body",
            "text",
            "fw-page",
            "Paragraphs wrap to the wider column, and tables, pictures and inline databases fill it edge to edge between the 96 pt margins.",
            json!({}),
        ),
        (
            "fw-table".to_owned(),
            json!({"value": {"value": {
                "id": "fw-table", "type": "table", "version": 1, "alive": true, "space_id": "space-1",
                "parent_id": "fw-page", "parent_table": "block",
                "content": ["fw-tr0", "fw-tr1", "fw-tr2", "fw-tr3"],
                "format": {
                    "table_block_column_order": ["lc1", "lc2", "lc3"],
                    "table_block_column_header": true,
                    "table_block_column_format": {
                        "lc1": {"width": 240}, "lc2": {"width": 240}, "lc3": {"width": 240},
                    },
                },
            }}}),
        ),
        table_row("fw-tr0", ["Area", "Owner", "Status"]),
        table_row("fw-tr1", ["Editor", "Jonas", "In progress"]),
        table_row("fw-tr2", ["Sync", "Mira", "Ready"]),
        table_row("fw-tr3", ["Charts", "Tobias", "Planned"]),
        (
            "fw-image".to_owned(),
            json!({"value": {"value": {
                "id": "fw-image", "type": "image", "version": 1, "alive": true, "space_id": "space-1",
                "parent_id": "fw-page", "parent_table": "block",
                "properties": {
                    "source": [["attachment:file-layout:Layout.png"]],
                    "title": [["Layout.png"]],
                    "caption": [["A 16:9 image placeholder, clipped to the column width."]],
                },
                "format": {"block_page_width": true, "block_aspect_ratio": 0.28},
            }}}),
        ),
        (
            "fw-db".to_owned(),
            json!({"value": {"value": {
                "id": "fw-db", "type": "collection_view", "version": 1, "alive": true, "space_id": "space-1",
                "parent_id": "fw-page", "parent_table": "block",
                "collection_id": "col-1", "view_ids": ["view-1"],
            }}}),
        ),
        text(
            "fw-note",
            "quote",
            "fw-page",
            "Switch Full width from the ••• page menu, or sync a change from Notion: the column applies live.",
            json!({}),
        ),
    ];
    json!({"recordMap": {"block": blocks.into_iter().collect::<serde_json::Map<String, Value>>()}})
}

fn install(s: &mut AppState, full_width: bool) {
    crate::scene::install_world(s);
    s.merge_records(&fixture());
    if full_width {
        let mut page = s.records.get("block", "fw-page").map(|r| r.value.clone()).unwrap_or_default();
        page["format"]["page_full_width"] = json!(true);
        page["version"] = json!(page["version"].as_u64().unwrap_or(0) + 1);
        s.merge_records(&json!({"recordMap": {"block": {"fw-page": {"value": {"value": page}}}}}));
    }
    let mut state = crate::db::DbState::default();
    state.rows = vec!["row-1".into(), "row-2".into(), "row-3".into()];
    state.loading = false;
    s.db.insert("fw-db".into(), state);
    crate::flows::set_tab_location(s, Location::Page("fw-page".into()));
    s.flattened = crate::page_host::flattened_blocks(s);
}

/// A full-width page with text, a table, an image placeholder and an inline database.
pub fn full_width(s: &mut AppState) {
    install(s, true);
}

/// The open page's ••• menu with its Appearance & layout switches (Full width off,
/// Table of contents on).
pub fn page_menu(s: &mut AppState) {
    install(s, false);
    s.row_menu = Some(crate::state::RowMenu {
        page_id: "fw-page".into(),
        row_key: "page-more".into(),
    });
}
