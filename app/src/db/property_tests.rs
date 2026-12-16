use super::*;
use serde_json::json;

fn fixture() -> Value {
    super::super::properties_scene::fixture()
}
fn properties(value: Value) -> Vec<PageProperty> {
    page_property_values(&RecordMap::from_response(value), "property-page").unwrap()
}

#[test]
fn all_eleven_non_title_fields_are_returned_in_page_order() {
    let properties = properties(fixture());
    assert_eq!(properties.len(), 11);
    assert_eq!(
        properties
            .iter()
            .map(|p| p.column.name.as_str())
            .collect::<Vec<_>>(),
        [
            "Amount", "Assignee", "Choice", "Computed", "Created", "Done", "Notes", "Progress",
            "Tags", "Website", "When"
        ]
    );
    assert_eq!(properties.iter().filter(|p| p.hidden).count(), 2);
}

#[test]
fn no_visibility_configuration_shows_every_field_alphabetically() {
    let mut value = fixture();
    value["recordMap"]["collection"]["property-lab"]["value"]["format"] = json!({});
    let properties = properties(value);
    assert_eq!(properties.len(), 11);
    assert!(properties.iter().all(|p| !p.hidden));
    assert_eq!(properties.first().unwrap().column.name, "Amount");
    assert_eq!(properties.last().unwrap().column.name, "When");
}

#[test]
fn explicit_order_precedes_unlisted_alphabetical_properties_not_table_columns() {
    let mut value = fixture();
    value["recordMap"]["collection"]["property-lab"]["value"]["format"] = json!({
        "property_visibility":[{"property":"when","visibility":"show"},{"property":"notes","visibility":"hide"}],
        "table_properties":[{"property":"website","visible":true}]
    });
    let properties = properties(value);
    assert_eq!(
        &properties
            .iter()
            .take(4)
            .map(|p| p.column.name.as_str())
            .collect::<Vec<_>>(),
        &["When", "Notes", "Amount", "Assignee"]
    );
    assert!(properties[1].hidden);
    assert_eq!(properties.len(), 11);
}

#[test]
fn empty_hidden_properties_are_counted_and_filled_hide_if_empty_stays_visible() {
    let mut value = fixture();
    let filled = properties(value.clone());
    assert!(
        !filled
            .iter()
            .find(|p| p.column.id == "notes")
            .unwrap()
            .hidden
    );
    value["recordMap"]["block"]["property-page"]["value"]["properties"]["notes"] = json!([]);
    let properties = properties(value);
    assert_eq!(properties.iter().filter(|p| p.hidden).count(), 3);
}

#[test]
fn schema_default_status_and_unchecked_checkbox_are_real_values() {
    let properties = properties(fixture());
    assert_eq!(
        properties
            .iter()
            .find(|p| p.column.id == "progress")
            .unwrap()
            .value,
        Cell::Pills(vec![("Not started".into(), "default".into())])
    );
    assert_eq!(
        properties
            .iter()
            .find(|p| p.column.id == "done")
            .unwrap()
            .value,
        Cell::Checkbox(false)
    );
    assert!(empty(&Cell::Checkbox(false)));
}

#[test]
fn date_annotations_have_notion_month_names_and_optional_time_ranges() {
    assert_eq!(
        format_date(&json!({"start_date":"2026-11-26"})),
        "November 26, 2026"
    );
    assert_eq!(
        format_date(
            &json!({"start_date":"2026-11-26", "start_time":"09:30", "end_date":"2026-11-27", "end_time":"14:00"})
        ),
        "November 26, 2026 9:30 AM → November 27, 2026 2:00 PM"
    );
    let properties = properties(fixture());
    assert_eq!(
        properties
            .iter()
            .find(|p| p.column.id == "when")
            .unwrap()
            .value,
        Cell::Date("November 26, 2026".into())
    );
}

#[test]
fn system_dates_use_local_zone_and_historical_daylight_saving() {
    assert_eq!(
        timestamp_in(&json!(1796194620000i64), chrono_tz::Europe::Zurich),
        "December 2, 2026 7:57 AM"
    );
    let summer = DateTime::parse_from_rfc3339("2026-07-02T06:57:00Z")
        .unwrap()
        .timestamp_millis();
    assert_eq!(
        timestamp_in(&json!(summer), chrono_tz::Europe::Zurich),
        "July 2, 2026 8:57 AM"
    );
}

#[test]
fn users_relations_multiselect_and_system_authors_resolve_without_invented_names() {
    let mut value = fixture();
    let schema = &mut value["recordMap"]["collection"]["property-lab"]["value"]["schema"];
    schema["author"] = json!({"name":"Author","type":"created_by"});
    schema["related"] = json!({"name":"Related","type":"relation"});
    let raw = &mut value["recordMap"]["block"]["property-page"]["value"]["properties"];
    raw["assignee"] = json!([
        ["‣", [["u", "property-user"]]],
        ["‣", [["u", "missing-user"]]]
    ]);
    raw["related"] = json!([
        ["‣", [["p", "property-page"]]],
        ["‣", [["p", "missing-page"]]]
    ]);
    raw["tags"] = json!([["Work,Home"]]);
    let properties = properties(value);
    let get = |id: &str| &properties.iter().find(|p| p.column.id == id).unwrap().value;
    assert_eq!(get("assignee"), &Cell::Persons(vec!["Alex Example".into()]));
    assert_eq!(get("author"), &Cell::Text("Alex Example".into()));
    assert_eq!(
        get("related"),
        &Cell::Relations(vec![super::super::RelationValue {
            id: "property-page".into(),
            title: "L6 All Properties".into()
        }])
    );
    assert_eq!(
        get("tags"),
        &Cell::Pills(vec![
            ("Work".into(), "blue".into()),
            ("Home".into(), "purple".into())
        ])
    );
}

#[test]
fn formulas_rollups_and_relations_resolve_in_page_properties() {
    let mut value = fixture();
    let schema = &mut value["recordMap"]["collection"]["property-lab"]["value"]["schema"];
    schema["amount"] = json!({"name":"Amount","type":"number"});
    schema["related"] = json!({"name":"Related","type":"relation","collection_id":"tasks"});
    schema["doubled"] = json!({"name":"Doubled","type":"formula","formula2":{"code":[
        ["‣", [["fpp", {"collection":{"id":"property-lab"},"property":"amount"}]]],
        [" * 2"]
    ],"result_type":{"type":"number"}}});
    schema["points"] = json!({"name":"Points","type":"rollup","aggregation":"sum","relation_property":"related","target_property":"est","target_property_type":"number"});
    let visibility = &mut value["recordMap"]["collection"]["property-lab"]["value"]["format"]["property_visibility"];
    visibility.as_array_mut().unwrap().push(json!({"property":"doubled","visibility":"show"}));
    visibility.as_array_mut().unwrap().push(json!({"property":"points","visibility":"show"}));
    value["recordMap"]["collection"]["tasks"] = json!({"value":{"id":"tasks","version":1,"schema":{
        "title":{"name":"Name","type":"title"},
        "est":{"name":"Estimate","type":"number"}
    }}});
    let raw = &mut value["recordMap"]["block"]["property-page"]["value"]["properties"];
    raw["amount"] = json!([["10"]]);
    raw["related"] = json!([["‣", [["p", "task-a"]]]]);
    value["recordMap"]["block"]["task-a"] = json!({"value":{
        "id":"task-a","type":"page","version":1,"parent_id":"tasks","parent_table":"collection",
        "properties":{"title":[["Erste Aufgabe"]],"est":[["7"]]}
    }});
    let properties = properties(value);
    let get = |id: &str| &properties.iter().find(|p| p.column.id == id).unwrap().value;
    assert_eq!(get("doubled"), &Cell::Number("20".into()));
    assert_eq!(get("points"), &Cell::Number("7".into()));
    assert_eq!(
        get("related"),
        &Cell::Relations(vec![super::super::RelationValue {
            id: "task-a".into(),
            title: "Erste Aufgabe".into()
        }])
    );
}

#[test]
fn number_formats_parse_files_rich_text_and_unique_ids() {
    let mut value = fixture();
    let schema = &mut value["recordMap"]["collection"]["property-lab"]["value"]["schema"];
    schema["amount"]["number_format"] = json!("swiss_franc");
    schema["unique"] = json!({"name":"ID","type":"unique_id"});
    schema["files"] = json!({"name":"Files","type":"file"});
    let raw = &mut value["recordMap"]["block"]["property-page"]["value"]["properties"];
    raw["amount"] = json!([["1000000"]]);
    raw["notes"] = json!([["Formatierung", [["b"]]], [" normal"]]);
    raw["files"] = json!([
        ["notion-cover.jpg", [["a", "https://files.example/notion-cover.jpg"]]],
        [","],
        ["handbuch.pdf", [["a", "attachment:file-1:handbuch.pdf"]]]
    ]);
    raw["unique"] = json!([["PRJ-7"]]);
    let props = properties(value);
    let get = |id: &str| &props.iter().find(|p| p.column.id == id).unwrap().value;
    assert_eq!(get("amount"), &Cell::Number("CHF 1,000,000.00".into()));
    assert_eq!(
        get("files"),
        &Cell::Files(vec![
            super::super::format::FileValue {
                name: "notion-cover.jpg".into(),
                source: "https://files.example/notion-cover.jpg".into()
            },
            super::super::format::FileValue {
                name: "handbuch.pdf".into(),
                source: "attachment:file-1:handbuch.pdf".into()
            }
        ])
    );
    assert_eq!(get("unique"), &Cell::UniqueId("PRJ-7".into()));
    match get("notes") {
        Cell::RichText(segments) => {
            assert_eq!(segments.iter().map(|s| s.text.as_str()).collect::<String>(), "Formatierung normal");
            assert!(segments[0].marks.contains(&notion_model::Mark::Bold));
        }
        other => panic!("expected rich text, got {other:?}"),
    }
}

#[test]
fn long_row_page_property_text_wraps_within_the_page_width() {
    let mut state = AppState::new();
    super::super::properties_scene::expanded(&mut state);
    let long = "A long property value that keeps going and going so that it has to wrap onto several lines instead of running out of the window to the right. ".repeat(3);
    state
        .records
        .apply_operations(&[notion_model::Operation::update(
            notion_model::Pointer::new("block", "property-page", None),
            json!({"properties": {"notes": [[long]]}}),
        )])
        .unwrap();
    let mut rt = rune::Runtime::new(
        state,
        crate::shell::root_view,
        (1280.0, 900.0),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    let list = rt.presented("page-properties-property-page").expect("property list").0;
    let row = rt.presented("page-property-notes").expect("notes row").0;
    assert!(row[3] > 34.5, "wrapped text grows the row: {row:?}");
    assert!(row[0] + row[2] <= list[0] + list[2] + 0.5, "row stays inside the list: {row:?} {list:?}");
}

#[test]
fn empty_row_titles_stay_empty_like_notion() {
    let mut state = AppState::default();
    super::super::properties_scene::install(&mut state);
    state
        .records
        .apply_operations(&[notion_model::Operation::update(
            notion_model::Pointer::new("block", "property-page", None),
            json!({"properties": {"title": [], "notes": [["value"]]}}),
        )])
        .unwrap();
    assert_eq!(chrome::row_title(&state, "property-page"), "");
}

#[test]
fn ordinary_pages_do_not_get_properties() {
    assert!(page_property_values(&RecordMap::from_response(fixture()), "property-body").is_none());
}

#[test]
fn expansion_is_local_and_restores_hidden_fields_in_place() {
    let mut state = AppState::new();
    super::super::properties_scene::install(&mut state);
    let page = state
        .records
        .get("block", "property-page")
        .unwrap()
        .value
        .clone();
    let collection = state
        .records
        .get("collection", "property-lab")
        .unwrap()
        .value
        .clone();
    let mut rt = rune::Runtime::new(
        state,
        crate::shell::root_view,
        (1280.0, 800.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("page-property-amount").is_none());
    let (x, y) = rt
        .find("page-properties-toggle-property-page")
        .expect("more properties toggle");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.1);
    assert!(rt.state.expanded_page_properties.contains("property-page"));
    assert!(rt.find("page-property-amount").is_some());
    assert!(rt.find("page-property-website").is_some());
    let (x, y) = rt
        .find("page-properties-toggle-property-page")
        .expect("hide properties toggle");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.2);
    assert!(!rt.state.expanded_page_properties.contains("property-page"));
    assert!(rt.find("page-property-amount").is_none());
    assert_eq!(
        rt.state
            .records
            .get("block", "property-page")
            .unwrap()
            .value,
        page
    );
    assert_eq!(
        rt.state
            .records
            .get("collection", "property-lab")
            .unwrap()
            .value,
        collection
    );
}
