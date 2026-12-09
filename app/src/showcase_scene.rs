//! Showcase scenes for the website: a fictional, fully filled workspace
//! ("Northwind Studio") with favourites, two teamspaces, private pages, several
//! tabs, a page with many block types and a task database. Every name in it is
//! made up, and there are no emoji icons. Run with --scene showcase,
//! showcase-db, showcase-weekly, showcase-roadmap or showcase-toggle.
use crate::state::{AppState, Phase, SpaceInfo};
use crate::tabs::Location;
use notion_api::Session;
use serde_json::{Value, json};

const ROWS: [&str; 7] = ["t-1", "t-2", "t-3", "t-4", "t-5", "t-6", "t-7"];

pub fn page(s: &mut AppState) {
    install(s);
}

pub fn database(s: &mut AppState) {
    show_tab(s, 1);
}

pub fn weekly(s: &mut AppState) {
    show_tab(s, 2);
}

pub fn roadmap(s: &mut AppState) {
    show_tab(s, 3);
}

/// The page scene with the legacy-export toggle closed (the website's
/// interactive screenshot opens and closes it).
pub fn toggle_closed(s: &mut AppState) {
    install(s);
    s.toggles_open.remove("b-q1");
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn show_tab(s: &mut AppState, index: usize) {
    install(s);
    s.tabs.active = index;
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn install(s: &mut AppState) {
    s.phase = Phase::Ready;
    let mut session = Session::new("showcase-token", "u-1");
    session.expires_at = Some(i64::MAX / 2);
    s.session = Some(session);
    s.client_id = Some(notion_model::ClientId::new());
    s.merge_records(&world());
    s.spaces = vec![SpaceInfo {
        id: "sp-1".into(),
        name: "Northwind Studio".into(),
        icon: None,
        space_view_id: Some("sv-1".into()),
    }];
    s.active_space = Some("sp-1".into());
    for open in ["team-product", "p-specs"] {
        s.sidebar.expanded.insert(open.into());
    }
    s.toggles_open.insert("b-q1".into());

    // Real CRDT titles on the rows, as the live app has them.
    for id in ROWS {
        let title = s.records.block(id).unwrap().title();
        let mut crdt = notion_model::CrdtText::for_block_property(id, "title");
        crdt.insert_text(&s.edit_context().client_id, 0, &title).unwrap();
        s.records
            .apply_operations(&[notion_model::Operation::update(
                notion_model::Pointer::block(id, "sp-1"),
                json!({"crdt_data": crdt.to_data(), "crdt_format_version": 1}),
            )])
            .unwrap();
    }
    for block in ["p-tasks", "b-tasks"] {
        let mut state = crate::db::DbState::default();
        state.rows = ROWS.iter().map(|id| (*id).to_owned()).collect();
        state.loading = false;
        s.db.insert(block.into(), state);
    }

    s.tabs = crate::tabs::Tabs::default();
    crate::flows::set_tab_location(s, Location::Page("p-launch".into()));
    for location in [
        Location::Db("p-tasks".into()),
        Location::Page("p-weekly".into()),
        Location::Page("p-roadmap".into()),
    ] {
        s.tabs.open_new(location);
    }
    s.tabs.active = 0;
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn page_record(id: &str, parent: &str, title: &str, content: &[&str]) -> (String, Value) {
    (id.to_owned(), json!({ "value": { "value": {
        "id": id, "version": 3, "type": "page", "alive": true, "space_id": "sp-1",
        "parent_id": parent, "parent_table": if parent == "sp-1" { "space" } else { "block" },
        "properties": { "title": [[title]] },
        "content": content,
    } } }))
}

fn block(id: &str, kind: &str, title: Value, extra: Value) -> (String, Value) {
    let mut value = json!({
        "id": id, "type": kind, "version": 1, "alive": true, "space_id": "sp-1",
        "parent_id": "p-launch", "parent_table": "block",
        "properties": { "title": title },
    });
    if let (Some(target), Some(source)) = (value.as_object_mut(), extra.as_object()) {
        for (key, field) in source {
            target.insert(key.clone(), field.clone());
        }
    }
    (id.to_owned(), json!({ "value": { "value": value } }))
}

fn weekly_block(id: &str, kind: &str, title: Value) -> (String, Value) {
    block(id, kind, title, json!({ "parent_id": "p-weekly" }))
}

fn weekly_to_do(id: &str, title: &str, checked: bool) -> (String, Value) {
    let checked = if checked { "Yes" } else { "No" };
    block(id, "to_do", json!([[title]]), json!({
        "parent_id": "p-weekly",
        "properties": { "title": [[title]], "checked": [[checked]] },
    }))
}

fn roadmap_block(id: &str, kind: &str, title: Value) -> (String, Value) {
    block(id, kind, title, json!({ "parent_id": "p-roadmap" }))
}

fn row(id: &str, title: &str, status: &str, tags: &[&str], owner: &str, due: &str, points: &str) -> (String, Value) {
    let tags: Vec<Value> = tags.iter().map(|t| json!([t])).collect();
    (id.to_owned(), json!({ "value": { "value": {
        "id": id, "type": "page", "alive": true, "version": 2, "space_id": "sp-1",
        "parent_id": "col-1", "parent_table": "collection",
        "properties": {
            "title": [[title]],
            "status": [[status]],
            "tags": tags,
            "owner": [[owner]],
            "due": [["‣", [["d", { "start_date": due }]]]],
            "pts": [[points]],
        },
    } } }))
}

fn world() -> Value {
    let mut blocks = serde_json::Map::new();
    for (id, value) in [
        page_record("p-home", "sp-1", "Home", &[]),
        page_record("p-launch", "sp-1", "Atlas 2.0 launch plan", &[
            "b-intro", "b-tasks", "b-q1", "b-h-milestones", "b-m1", "b-m2",
            "b-m3", "b-m4", "b-h-scope", "b-l1", "b-l2", "b-l3", "b-callout", "b-quote",
            "b-code", "b-div",
        ]),
        page_record("p-weekly", "sp-1", "Weekly sync", &[
            "w-intro", "w-h-agenda", "w-a1", "w-a2", "w-a3", "w-h-notes", "w-n1", "w-n2", "w-n3",
            "w-h-actions", "w-t1", "w-t2", "w-t3", "w-t4", "w-quote",
        ]),
        page_record("p-roadmap", "sp-1", "Roadmap 2027", &[
            "r-intro", "r-h-q1", "r-q1-1", "r-q1-2", "r-q1-3", "r-h-q2", "r-q2-1", "r-q2-2",
            "r-h-h2", "r-h2-1", "r-h2-2", "r-h2-3", "r-div", "r-quote",
        ]),
        page_record("p-specs", "sp-1", "Specs", &["p-offline", "p-sharing", "p-search"]),
        page_record("p-offline", "p-specs", "Offline mode", &[]),
        page_record("p-sharing", "p-specs", "Sharing v2", &[]),
        page_record("p-search", "p-specs", "Search", &[]),
        page_record("p-research", "sp-1", "User research", &[]),
        page_record("p-brand", "sp-1", "Brand guidelines", &[]),
        page_record("p-reviews", "sp-1", "Design reviews", &[]),
        page_record("p-reading", "sp-1", "Reading list", &[]),
        page_record("p-journal", "sp-1", "Journal", &[]),
        page_record("p-lisbon", "sp-1", "Trip to Lisbon", &[]),
        page_record("p-recipes", "sp-1", "Recipes", &[]),
        block("b-intro", "text", json!([
            ["Everything we need to ship "], ["Atlas 2.0", [["b"]]], [" on "], ["March 12", [["c"]]],
            [". Owners are listed next to each task; anything "], ["blocked", [["h", "red"]]],
            [" goes to the weekly sync."],
        ]), json!({})),
        block("b-callout", "text", json!([["Launch week is frozen for new features. Fixes only after February 26."]]),
            json!({})),
        block("b-h-milestones", "header", json!([["Milestones"]]), json!({})),
        block("b-m1", "to_do", json!([["Private beta with 40 teams"]]), json!({ "properties": { "title": [["Private beta with 40 teams"]], "checked": [["Yes"]] } })),
        block("b-m2", "to_do", json!([["Pricing page copy final"]]), json!({ "properties": { "title": [["Pricing page copy final"]], "checked": [["Yes"]] } })),
        block("b-m3", "to_do", json!([["Migration guide for 1.x workspaces"]]), json!({ "properties": { "title": [["Migration guide for 1.x workspaces"]], "checked": [["No"]] } })),
        block("b-m4", "to_do", json!([["Press kit and screenshots"]]), json!({ "properties": { "title": [["Press kit and screenshots"]], "checked": [["No"]] } })),
        block("b-h-scope", "sub_header", json!([["In scope"]]), json!({})),
        block("b-l1", "bulleted_list", json!([["Onboarding checklist in the empty state"]]), json!({})),
        block("b-l2", "bulleted_list", json!([["Keyboard shortcut sheet, opened with "], ["⌘ /", [["c"]]]]), json!({})),
        block("b-l3", "bulleted_list", json!([["Status page linked from the help menu"]]), json!({})),
        block("b-q1", "toggle", json!([["Do we keep the legacy export format?"]]), json!({ "content": ["b-q1-a"] })),
        block("b-q1-a", "text", json!([["Read-only for one release, removed in 2.1. Support has 12 open tickets that depend on it."]]),
            json!({ "parent_id": "b-q1" })),
        block("b-quote", "quote", json!([["Ship the boring version first. Make it fast, then make it clever."]]), json!({})),
        block("b-code", "code", json!([["atlas migrate --from 1.x --dry-run"]]), json!({ "properties": { "title": [["atlas migrate --from 1.x --dry-run"]], "language": [["Shell"]] } })),
        block("b-div", "divider", json!([]), json!({})),
        block("b-tasks", "collection_view", json!([]), json!({ "collection_id": "col-1", "view_ids": ["v-launch"], "format": { "hide_inline_collection_name": true } })),
        weekly_block("w-intro", "text", json!([
            ["Thursdays, 10:00 in the big room. Notes by "], ["Priya", [["b"]]], [", decisions in "], ["bold", [["b"]]], ["."],
        ])),
        weekly_block("w-h-agenda", "header", json!([["Agenda"]])),
        weekly_block("w-a1", "numbered_list", json!([["Launch readiness: what is still red"]])),
        weekly_block("w-a2", "numbered_list", json!([["Offline conflict banner, who picks it up"]])),
        weekly_block("w-a3", "numbered_list", json!([["Press kit review"]])),
        weekly_block("w-h-notes", "header", json!([["Notes"]])),
        weekly_block("w-n1", "bulleted_list", json!([["Sync QA is two days behind; "], ["launch date holds", [["b"]]], ["."]])),
        weekly_block("w-n2", "bulleted_list", json!([["The conflict banner is "], ["blocked", [["h", "red"]]], [" on the new merge rules."]])),
        weekly_block("w-n3", "bulleted_list", json!([["Screenshots come from the release build, not from mockups."]])),
        weekly_block("w-h-actions", "sub_header", json!([["Action items"]])),
        weekly_to_do("w-t1", "Jonah pairs with Theo on the merge rules", true),
        weekly_to_do("w-t2", "Mara sends the press kit draft by Monday", true),
        weekly_to_do("w-t3", "Priya books the accessibility review", false),
        weekly_to_do("w-t4", "Move the retro to the week after launch", false),
        weekly_block("w-quote", "quote", json!([["If it is not in the notes, it was not decided."]])),
        roadmap_block("r-intro", "text", json!([
            ["Where Atlas goes after "], ["2.0", [["c"]]], [". Ordered by quarter; everything past Q2 is a direction, not a promise."],
        ])),
        roadmap_block("r-h-q1", "header", json!([["Q1 · Atlas 2.0"]])),
        roadmap_block("r-q1-1", "bulleted_list", json!([["Offline mode for every page type"]])),
        roadmap_block("r-q1-2", "bulleted_list", json!([["Sharing v2 with guest roles"]])),
        roadmap_block("r-q1-3", "bulleted_list", json!([["Migration from 1.x in one click"]])),
        roadmap_block("r-h-q2", "header", json!([["Q2 · Search"]])),
        roadmap_block("r-q2-1", "bulleted_list", json!([["Search that answers in under 50 ms on a cold start"]])),
        roadmap_block("r-q2-2", "bulleted_list", json!([["Filters for owner, date and teamspace"]])),
        roadmap_block("r-h-h2", "header", json!([["Second half"]])),
        roadmap_block("r-h2-1", "bulleted_list", json!([["Public API with webhooks"]])),
        roadmap_block("r-h2-2", "bulleted_list", json!([["Templates gallery, curated by the design team"]])),
        roadmap_block("r-h2-3", "bulleted_list", json!([["A real "], ["undo history", [["b"]]], [" across devices"]])),
        roadmap_block("r-div", "divider", json!([])),
        roadmap_block("r-quote", "quote", json!([["Fewer features, each one finished."]])),
        row("t-1", "Final QA pass on sync", "prog", &["eng"], "theo", "2027-03-02", "8"),
        row("t-2", "Write the migration guide", "review", &["docs"], "priya", "2027-02-27", "5"),
        row("t-3", "Record the product walkthrough", "todo", &["mkt", "design"], "mara", "2027-03-05", "3"),
        row("t-4", "Fix the offline conflict banner", "blocked", &["eng"], "jonah", "2027-02-28", "5"),
        row("t-5", "Pricing page copy", "done", &["mkt"], "mara", "2027-02-20", "2"),
        row("t-6", "Accessibility audit", "prog", &["design", "eng"], "priya", "2027-03-03", "8"),
        row("t-7", "Status page and incident template", "done", &["docs"], "theo", "2027-02-18", "1"),
    ] {
        blocks.insert(id, value);
    }
    blocks.insert("p-tasks".into(), json!({ "value": { "value": {
        "id": "p-tasks", "version": 8, "type": "collection_view_page", "alive": true, "space_id": "sp-1",
        "parent_id": "sp-1", "parent_table": "space",
        "properties": { "title": [["Launch tasks"]] },
        "collection_id": "col-1",
        "view_ids": ["v-all", "v-board", "v-mine"],
    } } }));

    let columns = json!([
        { "property": "status", "visible": true, "width": 130.0 },
        { "property": "owner", "visible": true, "width": 120.0 },
        { "property": "tags", "visible": true, "width": 150.0 },
        { "property": "due", "visible": true, "width": 150.0 },
        { "property": "pts", "visible": true, "width": 80.0 },
    ]);
    // Narrower set for the inline view on the launch plan, so it fits the page width.
    let inline_columns = json!([
        { "property": "status", "visible": true, "width": 120.0 },
        { "property": "owner", "visible": true, "width": 105.0 },
        { "property": "tags", "visible": true, "width": 160.0 },
    ]);

    json!({ "recordMap": {
        "space": { "sp-1": { "value": { "value": { "id": "sp-1", "version": 3, "name": [["Northwind Studio"]] } } } },
        "user_root": { "u-1": { "value": { "value": {
            "id": "u-1", "version": 1,
            "space_view_pointers": [ { "id": "sv-1", "table": "space_view", "spaceId": "sp-1" } ],
        } } } },
        "space_view": { "sv-1": { "value": { "value": {
            "id": "sv-1", "version": 1, "space_id": "sp-1",
            "bookmarked_pages": ["p-launch", "p-weekly"],
            "joined_teams": ["team-product", "team-design"],
            "private_pages": ["p-home", "p-tasks", "p-reading", "p-journal", "p-lisbon", "p-recipes"],
        } } } },
        "team": {
            "team-product": { "value": { "value": { "id": "team-product", "version": 1, "name": [["Product"]],
                "team_pages": ["p-roadmap", "p-specs", "p-research"] } } },
            "team-design": { "value": { "value": { "id": "team-design", "version": 1, "name": [["Design"]],
                "team_pages": ["p-brand", "p-reviews"] } } },
        },
        "collection": { "col-1": { "value": { "value": {
            "id": "col-1", "version": 4, "name": [["Launch tasks"]],
            "parent_id": "p-tasks", "parent_table": "block",
            "schema": {
                "title": { "name": "Task", "type": "title" },
                "status": { "name": "Status", "type": "select", "options": [
                    { "id": "todo", "color": "gray", "value": "Not started" },
                    { "id": "prog", "color": "blue", "value": "In progress" },
                    { "id": "review", "color": "purple", "value": "In review" },
                    { "id": "blocked", "color": "red", "value": "Blocked" },
                    { "id": "done", "color": "green", "value": "Done" },
                ] },
                "owner": { "name": "Owner", "type": "select", "options": [
                    { "id": "mara", "color": "orange", "value": "Mara K." },
                    { "id": "theo", "color": "brown", "value": "Theo L." },
                    { "id": "priya", "color": "pink", "value": "Priya S." },
                    { "id": "jonah", "color": "yellow", "value": "Jonah B." },
                ] },
                "tags": { "name": "Area", "type": "multi_select", "options": [
                    { "id": "eng", "color": "blue", "value": "engineering" },
                    { "id": "design", "color": "purple", "value": "design" },
                    { "id": "docs", "color": "yellow", "value": "docs" },
                    { "id": "mkt", "color": "pink", "value": "marketing" },
                ] },
                "due": { "name": "Due", "type": "date" },
                "pts": { "name": "Points", "type": "number" },
            },
        } } } },
        "collection_view": {
            "v-all": { "value": { "value": { "id": "v-all", "version": 2, "type": "table", "name": [["All tasks"]],
                "format": { "table_properties": columns } } } },
            "v-board": { "value": { "value": { "id": "v-board", "version": 1, "type": "board", "name": [["By status"]] } } },
            "v-mine": { "value": { "value": { "id": "v-mine", "version": 1, "type": "table", "name": [["My tasks"]],
                "format": { "table_properties": columns } } } },
            "v-launch": { "value": { "value": { "id": "v-launch", "version": 1, "type": "table", "name": [["Launch"]],
                "format": { "table_properties": inline_columns } } } },
        },
        "block": Value::Object(blocks),
    } })
}