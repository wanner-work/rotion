use super::*;
use serde_json::json;

/// A record map from a {table: {id: record}} JSON literal.
fn map_json(value: serde_json::Value) -> RecordMap {
    let mut map = RecordMap::new();
    for (table, records) in value.as_object().into_iter().flatten() {
        for (id, record) in records.as_object().into_iter().flatten() {
            map.merge_response(&json!({ table.clone(): { id.clone(): record } }));
        }
    }
    map
}

#[allow(dead_code)]
fn page(id: &str, title: &str) -> serde_json::Value {
    json!({ "value": { "value": {
        "id": id, "type": "page", "alive": true, "version": 2,
        "properties": { "title": [[title]] },
    } } })
}

fn db_records() -> RecordMap {
    map_json(json!({
        "block": {
            "db-1": { "value": { "value": {
                "id": "db-1", "type": "collection_view", "alive": true, "version": 3,
                "collection_id": "col-1", "view_ids": ["view-1"],
            } } },
            "row-1": { "value": { "value": {
                "id": "row-1", "type": "page", "alive": true, "version": 2,
                "properties": {
                    "title": [["Alpha"]],
                    "S:t": [["1"]],
                    "d": [["‣", [["d", { "start_date": "2026-11-26" }]]]],
                    "done": [["Yes"]],
                    "n": [["42"]]
                }
            } } },
            "row-2": { "value": { "value": {
                "id": "row-2", "type": "page", "alive": true, "version": 2,
                "properties": {
                    "title": [["Beta"]],
                    "S:t": [["2"]],
                    "n": [["7"]]
                }
            } } },
            "row-3": { "value": { "value": {
                "id": "row-3", "type": "page", "alive": true, "version": 2,
                "properties": {
                    "title": [["Gamma"]],
                    "S:t": [["3"]],
                    "done": [["No"]],
                    "n": [["13"]]
                }
            } } },
        },
        "collection": {
            "col-1": { "value": { "value": {
                "id": "col-1", "version": 1,
                "name": [["Tasks"]],
                "schema": {
                    "title": { "name": "Name", "type": "title" },
                    "S:t": { "name": "Status", "type": "select", "options": [
                        { "id": "1", "color": "blue", "value": "In progress" },
                        { "id": "2", "color": "red", "value": "Blocked" },
                        { "id": "3", "color": "green", "value": "Done" },
                    ] },
                    "d": { "name": "Date", "type": "date" },
                    "done": { "name": "Done", "type": "checkbox" },
                    "n": { "name": "Score", "type": "number" },
                    "hidden": { "name": "Hidden", "type": "text" },
                }
            } } },
        },
        "collection_view": {
            "view-1": { "value": { "value": {
                "id": "view-1", "version": 1, "type": "table",
                "format": { "table_properties": [
                    { "property": "S:t", "visible": true, "width": 140.0 },
                    { "property": "d", "visible": true, "width": 120.0 },
                    { "property": "done", "visible": true, "width": 90.0 },
                    { "property": "n", "visible": true, "width": 90.0 },
                    { "property": "hidden", "visible": false, "width": 90.0 },
                ] }
            } } },
        },
    }))
}

#[test]
fn columns_join_schema_and_view() {
    let records = db_records();
    let columns = columns(&records, "db-1", "view-1");
    assert_eq!(columns.len(), 5);
    assert_eq!(columns[0].kind, ColumnKind::Title);
    assert_eq!(columns[0].name, "Name");
    assert_eq!(columns[1].name, "Status");
    assert_eq!(columns[1].kind, ColumnKind::Select);
    assert_eq!(columns[1].options[0].2, "In progress");
    // The hidden property stays out.
    assert!(columns.iter().all(|column| column.id != "hidden"));
}

#[test]
fn cells_render_by_type() {
    let records = db_records();
    let columns = columns(&records, "db-1", "view-1");
    let status = &columns[1];
    let date = &columns[2];
    let done = &columns[3];
    let score = &columns[4];
    assert_eq!(
        cell(&records, "row-1", status),
        Cell::Pills(vec![("In progress".into(), "blue".into())])
    );
    assert_eq!(cell(&records, "row-1", date), Cell::Date("November 26, 2026".into()));
    assert_eq!(cell(&records, "row-1", done), Cell::Checkbox(true));
    assert_eq!(cell(&records, "row-2", done), Cell::Checkbox(false));
    assert_eq!(cell(&records, "row-1", score), Cell::Number("42".into()));
    // Unknown option ids fall back to the raw label with the default color.
    assert_eq!(
        cell(&records, "row-2", status),
        Cell::Pills(vec![("Blocked".into(), "red".into())])
    );
}

#[test]
fn number_formats_apply_to_table_columns_and_cells() {
    let records = db_records();
    let mut score = columns(&records, "db-1", "view-1")[4].clone();
    score.number_format = "percent".into();
    assert_eq!(cell(&records, "row-2", &score), Cell::Number("700%".into()));
    score.number_format = "swiss_franc".into();
    assert_eq!(cell(&records, "row-1", &score), Cell::Number("CHF 42.00".into()));
    let schema = json!({"name": "Amount", "type": "number", "number_format": "number_with_commas"});
    assert_eq!(column_of("amount", &schema, 120.0).number_format, "number_with_commas");
    assert!(ColumnKind::Number.is_number());
}

#[test]
fn saved_sort_and_server_order() {
    let mut records = db_records();
    let mut state = DbState::default();
    state.rows = vec!["row-2".into(), "row-1".into(), "row-3".into()];
    assert_eq!(sorted_rows(&records, &state, "db-1", "view-1"), state.rows);
    records.apply_operations(&[notion_model::Operation::update(notion_model::Pointer::new("collection_view", "view-1", None), json!({"query2":{"sort":[{"property":"n","direction":"descending"}]}}))]).unwrap();
    state.optimistic = true;
    assert_eq!(sorted_rows(&records, &state, "db-1", "view-1"), vec!["row-1", "row-3", "row-2"]);
}

#[test]
fn collection_and_view_ids() {
    let records = db_records();
    assert_eq!(collection_id(&records, "db-1").as_deref(), Some("col-1"));
    assert_eq!(view_ids(&records, "db-1"), vec!["view-1"]);
}

#[test]
fn missing_records_render_empty_cells() {
    let records = db_records();
    let columns = columns(&records, "db-1", "view-1");
    assert_eq!(cell(&records, "ghost", &columns[0]), Cell::Text(String::new()));
}

#[test]
fn optimistic_order_empties_last_page_sort_ties_and_hidden_sort_properties() {
    let mut records = db_records();
    let view = notion_model::Pointer::new("collection_view", "view-1", None);
    let mut state = DbState::default();
    state.optimistic = true;
    state.rows = vec!["row-3".into(), "row-2".into(), "row-1".into()];
    records.apply_operations(&[notion_model::Operation::update(view.clone(), json!({"page_sort":["row-2","row-3","row-1"],"query2":{"sort":[{"property":"d","direction":"descending"}]}}))]).unwrap();
    assert_eq!(sorted_rows(&records, &state, "db-1", "view-1"), vec!["row-1","row-2","row-3"]);
    records.apply_operations(&[notion_model::Operation::update(view.clone(), json!({"query2":{"sort":[{"property":"S:t","direction":"ascending"}]}}))]).unwrap();
    assert_eq!(sorted_rows(&records, &state, "db-1", "view-1"), vec!["row-1","row-2","row-3"]);
    // A missing checkbox is false, not an empty value after true.
    records.apply_operations(&[notion_model::Operation::update(view, json!({"query2":{"sort":[{"property":"done","direction":"ascending"}]}})), notion_model::Operation::update(notion_model::Pointer::new("block", "row-3", None),json!({"alive":false}))]).unwrap();
    assert_eq!(sorted_rows(&records, &state, "db-1", "view-1"), vec!["row-2","row-1"]);
}

#[test]
fn table_dates_and_system_times_share_page_property_formatting() {
    let mut records = db_records();
    let date = json!({"start_date":"2026-12-02","start_time":"09:30","end_date":"2026-12-03","end_time":"10:00"});
    records.apply_operations(&[notion_model::Operation::update(notion_model::Pointer::new("block","row-1",None), json!({"created_time":1796194343932_u64,"last_edited_time":1796201543932_u64,"properties":{"d":[["‣",[["d",date]]]]}}))]).unwrap();
    let date_column = columns(&records,"db-1","view-1")[2].clone();
    assert_eq!(cell(&records,"row-1",&date_column), Cell::Date("December 2, 2026 9:30 AM → December 3, 2026 10:00 AM".into()));
    for (name,kind) in [("created_time",ColumnKind::CreatedTime),("last_edited_time",ColumnKind::LastEditedTime)] {
        let mut column = date_column.clone(); column.id = name.into(); column.kind = kind;
        assert_eq!(cell(&records,"row-1",&column),properties::property_cell(&records,"row-1",&column,&json!({"type":name})));
        assert!(matches!(cell(&records,"row-1",&column),Cell::Date(s) if s.starts_with("December 2, 2026 ") && s.ends_with("AM")));
        assert_eq!(cell(&records,"row-2",&column),Cell::Date(String::new()));
    }
}

#[test]
fn column_resize_preserves_view_settings_and_round_trips_undo() {
    use notion_model::{ClientId, actions::{EditContext, resize_database_column}};
    let mut records = db_records();
    let ctx = EditContext::new("space-1", "user-1", ClientId::new(), 1);
    let before = records.get("collection_view", "view-1").unwrap().value.clone();
    let action = resize_database_column(&records, &ctx, "view-1", "title", 420.0).unwrap();
    assert_eq!(action.transaction.operations.len(), 1);
    action.apply(&mut records).unwrap();
    let width_of = |records: &RecordMap, id: &str| {
        columns(records, "db-1", "view-1").into_iter().find(|column| column.id == id).unwrap().width
    };
    assert_eq!(width_of(&records, "title"), 420.0);
    let properties = records.get("collection_view", "view-1").unwrap().value["format"]["table_properties"].as_array().unwrap();
    let old_properties = before["format"]["table_properties"].as_array().unwrap();
    assert_eq!(properties[0]["property"], "title");
    assert_eq!(&properties[1..], old_properties);
    records.apply_operations(&action.inverse).unwrap();
    assert_eq!(records.get("collection_view", "view-1").unwrap().value, before);

    let action = resize_database_column(&records, &ctx, "view-1", "S:t", 220.0).unwrap();
    action.apply(&mut records).unwrap();
    assert_eq!(width_of(&records, "S:t"), 220.0);
    let saved = records.get("collection_view", "view-1").unwrap().value["format"]["table_properties"].as_array().unwrap();
    assert_eq!(saved.len(), old_properties.len());
    assert_eq!(saved[1], old_properties[1]);
    assert_eq!(saved.last(), old_properties.last());
    for width in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(resize_database_column(&records, &ctx, "view-1", "title", width).is_err());
    }
    let action = resize_database_column(&records, &ctx, "view-1", "S:t", -10.0).unwrap();
    action.apply(&mut records).unwrap();
    assert_eq!(width_of(&records, "S:t"), 60.0);
}

#[test]
fn table_property_order_and_visibility_are_respected_including_title() {
    let mut records = db_records();
    records
        .apply_operations(&[notion_model::Operation::new(
            notion_model::Pointer::new("collection_view", "view-1", None),
            &["format"],
            "update",
            json!({"table_properties": [
                {"property": "n", "visible": true, "width": 100},
                {"property": "S:t", "visible": false, "width": 140},
                {"property": "title", "visible": true, "width": 300},
                {"property": "d", "visible": true, "width": 120},
            ]}),
        )])
        .unwrap();
    let columns = columns(&records, "db-1", "view-1");
    let ids: Vec<_> = columns.iter().map(|column| column.id.as_str()).collect();
    assert_eq!(ids, ["n", "title", "d"]);
    assert_eq!(columns[0].width, 100.0);
    assert_eq!(columns[1].width, 300.0);
    assert_eq!(columns[1].kind, ColumnKind::Title);
    assert_eq!(columns[2].width, 120.0);
}

#[test]
fn linked_view_title_is_the_collection_name_with_its_icon() {
    let mut records = db_records();
    records
        .apply_operations(&[notion_model::Operation::update(
            notion_model::Pointer::new("collection", "col-1", None),
            json!({"icon": "📣"}),
        )])
        .unwrap();
    assert_eq!(records.display_title("db-1"), "Tasks");
    assert_eq!(collection_icon(&records, "db-1").as_deref(), Some("📣"));
}

#[test]
fn computed_and_relation_properties_render_their_values() {
    let records = map_json(json!({
        "block": {
            "db-1": { "value": { "value": {
                "id": "db-1", "type": "collection_view", "alive": true, "version": 2,
                "collection_id": "col-1", "view_ids": ["view-1"],
            } } },
            "row-1": { "value": { "value": {
                "id": "row-1", "type": "page", "alive": true, "version": 2,
                "properties": {
                    "title": [["Overdue task"]],
                    "rel": [["‣", [["p", "target-1"]]], ["‣", [["p", "missing"]]]],
                    "formula": [["‣", [["f", "⚠ Überfällig"]]]],
                    "rollup": [["‣", [["r", "3"]]]],
                    "num_formula": [["42"]],
                    "person": [["‣", [["u", "alex"]]], ["‣", [["u", "sam"]]]],
                },
            } } },
            "target-1": { "value": { "value": {
                "id": "target-1", "type": "page", "alive": true, "version": 2,
                "format": { "page_icon": "📖" },
                "properties": { "title": [["Gipfelbuch"]] },
            } } },
        },
        "collection": { "col-1": { "value": { "value": {
            "id": "col-1", "version": 1,
            "schema": {
                "title": { "name": "Name", "type": "title" },
                "rel": { "name": "Project", "type": "relation" },
                "formula": { "name": "Warning", "type": "formula" },
                "rollup": { "name": "Rollup", "type": "rollup" },
                "num_formula": { "name": "Computed", "type": "formula" },
                "person": { "name": "Assign", "type": "person" },
            },
        } } } },
        "collection_view": { "view-1": { "value": { "value": {
            "id": "view-1", "version": 1, "type": "board",
            "format": {
                "board_properties": [
                    { "property": "rel", "visible": true },
                    { "property": "formula", "visible": true },
                    { "property": "rollup", "visible": true },
                    { "property": "num_formula", "visible": true },
                    { "property": "person", "visible": true },
                ],
            },
        } } } },
        "notion_user": {
            "alex": { "value": { "value": { "id": "alex", "version": 1, "name": "Alex Morgan" } } },
            "sam": { "value": { "value": { "id": "sam", "version": 1, "given_name": "Sam", "family_name": "Lee" } } },
        },
    }));
    let columns = view_properties(&records, "db-1", "view-1", "board_properties");
    let by_id = |id: &str| columns.iter().find(|column| column.id == id).unwrap();
    assert_eq!(
        cell(&records, "row-1", by_id("rel")),
        Cell::Relations(vec![RelationValue { id: "target-1".into(), title: "Gipfelbuch".into() }])
    );
    assert_eq!(cell(&records, "row-1", by_id("formula")), Cell::Text("⚠ Überfällig".into()));
    assert_eq!(cell(&records, "row-1", by_id("rollup")), Cell::Text("3".into()));
    assert_eq!(cell(&records, "row-1", by_id("num_formula")), Cell::Text("42".into()));
    assert_eq!(relation_pages(&records, "row-1", "rel"), vec![("target-1".into(), "Gipfelbuch".into())]);
    assert_eq!(
        person_users(&records, "row-1", "person"),
        vec![("alex".into(), "Alex Morgan".into()), ("sam".into(), "Sam Lee".into())]
    );
    assert_eq!(computed_text(&records, "row-1", "missing"), "");
}
