//! Headless scenes for every database view type, from a real Notion database (the
//! "Project Tracker" in fixtures/, ids anonymised): `--scene dbv-<view>` shows the
//! database as a full page, `--scene dbv-inline-<view>` embedded in a page between
//! paragraphs. Views: board, board-priority, table, table-grouped, gallery, list, calendar, timeline, chart, feed, map, form, dashboard.
//! Today is pinned to 2026-12-15 so calendars and timelines snapshot the same every run.

use crate::state::AppState;
use crate::tabs::Location;
use serde_json::{Value, json};

/// Scene names and installers (registered in `crate::scene::scenes`).
pub const SCENES: &[(&str, fn(&mut AppState))] = &[
    ("dbv-board", page_board),
    ("dbv-inline-board", inline_board),
    ("dbv-board-priority", page_board_priority),
    ("dbv-inline-board-priority", inline_board_priority),
    ("dbv-table", page_table),
    ("dbv-inline-table", inline_table),
    ("dbv-table-grouped", page_table_grouped),
    ("dbv-inline-table-grouped", inline_table_grouped),
    ("dbv-gallery", page_gallery),
    ("dbv-inline-gallery", inline_gallery),
    ("dbv-list", page_list),
    ("dbv-inline-list", inline_list),
    ("dbv-calendar", page_calendar),
    ("dbv-inline-calendar", inline_calendar),
    ("dbv-timeline", page_timeline),
    ("dbv-inline-timeline", inline_timeline),
    ("dbv-chart", page_chart),
    ("dbv-inline-chart", inline_chart),
    ("dbv-feed", page_feed),
    ("dbv-inline-feed", inline_feed),
    ("dbv-map", page_map),
    ("dbv-inline-map", inline_map),
    ("dbv-form", page_form),
    ("dbv-inline-form", inline_form),
    ("dbv-dashboard", page_dashboard),
    ("dbv-inline-dashboard", inline_dashboard),
];

fn page_board(s: &mut AppState) { install(s, "board", false); }
fn inline_board(s: &mut AppState) { install(s, "board", true); }
fn page_board_priority(s: &mut AppState) { install(s, "board-priority", false); }
fn inline_board_priority(s: &mut AppState) { install(s, "board-priority", true); }
fn page_table(s: &mut AppState) { install(s, "table", false); }
fn inline_table(s: &mut AppState) { install(s, "table", true); }
fn page_table_grouped(s: &mut AppState) { install(s, "table-grouped", false); }
fn inline_table_grouped(s: &mut AppState) { install(s, "table-grouped", true); }
fn page_gallery(s: &mut AppState) { install(s, "gallery", false); }
fn inline_gallery(s: &mut AppState) { install(s, "gallery", true); }
fn page_list(s: &mut AppState) { install(s, "list", false); }
fn inline_list(s: &mut AppState) { install(s, "list", true); }
fn page_calendar(s: &mut AppState) { install(s, "calendar", false); }
fn inline_calendar(s: &mut AppState) { install(s, "calendar", true); }
fn page_timeline(s: &mut AppState) { install(s, "timeline", false); }
fn inline_timeline(s: &mut AppState) { install(s, "timeline", true); }
fn page_chart(s: &mut AppState) { install(s, "chart", false); }
fn inline_chart(s: &mut AppState) { install(s, "chart", true); }
fn page_feed(s: &mut AppState) { install(s, "feed", false); }
fn inline_feed(s: &mut AppState) { install(s, "feed", true); }
fn page_map(s: &mut AppState) { install(s, "map", false); }
fn inline_map(s: &mut AppState) { install(s, "map", true); }
fn page_form(s: &mut AppState) { install(s, "form", false); }
fn inline_form(s: &mut AppState) { install(s, "form", true); }
fn page_dashboard(s: &mut AppState) { install(s, "dashboard", false); }
fn inline_dashboard(s: &mut AppState) { install(s, "dashboard", true); }

/// The fixture's view id for a scene view name.
pub fn view_id(view: &str) -> String {
    match view {
        "form" => "v-form_editor".to_owned(),
        other => format!("v-{other}"),
    }
}

/// The fixture records ({table: {id: record}}).
pub fn records() -> Value {
    serde_json::from_str(include_str!("fixtures/project_tracker.json")).expect("fixture json")
}

/// The fixture query answers per view id ({view: {result, compiledRequest}}).
pub fn queries() -> Value {
    serde_json::from_str(include_str!("fixtures/project_tracker_queries.json")).expect("fixture json")
}

/// Installs the fake world plus the Project Tracker and shows `view` (see [`SCENES`]).
pub fn install(s: &mut AppState, view: &str, inline: bool) {
    crate::scene::install_world(s);
    super::set_today(chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
    let mut records = records();
    // The page that embeds the database (inline scenes) and is its parent.
    records["block"]["page-pt"] = json!({"value": {"value": {
        "id": "page-pt", "version": 3, "type": "page", "alive": true, "space_id": "space-1",
        "parent_id": "space-1", "parent_table": "space",
        "format": {"page_icon": "🧪"},
        "properties": {"title": [["Project space"]]},
        "content": ["pt-intro", "db-pt", "pt-outro"],
    }}});
    records["block"]["pt-intro"] = json!({"value": {"value": {"id": "pt-intro", "type": "text", "alive": true, "version": 1,
        "parent_id": "page-pt", "parent_table": "block",
        "properties": {"title": [["Everything the team is working on this month."]]}}}});
    records["block"]["pt-outro"] = json!({"value": {"value": {"id": "pt-outro", "type": "text", "alive": true, "version": 1,
        "parent_id": "page-pt", "parent_table": "block",
        "properties": {"title": [["Notes below the database stay in the text column."]]}}}});
    if let Some(db) = records["block"]["db-pt"]["value"]["value"].as_object_mut() {
        db.insert("parent_id".into(), json!("page-pt"));
        db.insert("space_id".into(), json!("space-1"));
    }
    s.merge_records(&json!({"recordMap": records}));
    let view_id = view_id(view);
    let views = super::view_ids(&s.records, "db-pt");
    let mut state = super::DbState { view_index: views.iter().position(|v| *v == view_id).unwrap_or(0), ..Default::default() };
    let answer = &queries()[view_id.as_str()];
    let parsed = super::results::parse(answer);
    state.rows = parsed.rows;
    state.groups = parsed.groups;
    state.grouped = parsed.grouped;
    state.has_more = parsed.has_more;
    state.page_size = parsed.limit;
    state.compiled = answer.get("compiledRequest").cloned();
    state.loading = false;
    s.db.insert("db-pt".into(), state);
    let location = if inline { Location::Page("page-pt".into()) } else { Location::Db("db-pt".into()) };
    crate::flows::set_tab_location(s, location);
    s.flattened = crate::page_host::flattened_blocks(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scene builds and lays out without panicking, full-page and inline.
    #[test]
    fn every_view_scene_renders() {
        for (name, install) in SCENES {
            let mut s = AppState::default();
            install(&mut s);
            let state = &s.db["db-pt"];
            let views = crate::db::view_ids(&s.records, "db-pt");
            assert!(state.view_index < views.len(), "{name}");
            let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            assert!(rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.ends_with("db-root"))), "{name} shows a database");
        }
    }
}
