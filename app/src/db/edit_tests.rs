use super::*;

#[test]
fn parsing_preserves_text_and_encodes_notions_link_annotation() {
    assert_eq!(
        parse_value(ColumnKind::Text, " notes ").unwrap(),
        json!([[" notes "]])
    );
    assert_eq!(
        parse_value(ColumnKind::Url, " https://example.com ").unwrap(),
        json!([["https://example.com", [["a", "https://example.com"]]]])
    );
    assert_eq!(
        parse_value(ColumnKind::Number, "42.5").unwrap(),
        json!([["42.5"]])
    );
    assert_eq!(parse_value(ColumnKind::Number, "").unwrap(), json!([]));
    for invalid in ["abc", "NaN", "inf", "1.2.3"] {
        assert!(parse_value(ColumnKind::Number, invalid).is_err());
    }
}

fn runtime(scene: &str) -> rune::Runtime<AppState> {
    let mut s = AppState::new();
    crate::scene::scenes()
        .iter()
        .find(|(name, _)| *name == scene)
        .unwrap()
        .1(&mut s);
    let mut rt = rune::Runtime::new(
        s,
        crate::shell::root_view,
        (1280.0, 900.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    rt
}

#[test]
fn table_and_page_share_optimistic_values_and_undo() {
    let mut rt = runtime("db");
    let column = super::super::columns(&rt.state.records, "page-db", "view-1")
        .into_iter()
        .find(|c| c.id == "pts")
        .unwrap();
    rt.update(|s, tx| s.open_db_value("row-1", column, "db-cell-row-1-pts".into(), tx));
    rt.frame(0.1);
    rt.key(rune::KeyEvent {
        key: Key::Text("42.5".into()),
        mods: rune::Mods::default(),
    });
    rt.frame(0.1);
    // Replace directly so test does not depend on pre-existing caret position.
    rt.state.db_value_edit.as_mut().unwrap().input = TextEdit::new("42.5");
    rt.update(|s, tx| s.finish_db_value(tx));
    assert_eq!(
        rt.state.records.get("block", "row-1").unwrap().value["properties"]["pts"],
        json!([["42.5"]])
    );
    let properties =
        super::super::properties::page_property_values(&rt.state.records, "row-1").unwrap();
    assert_eq!(
        properties
            .iter()
            .find(|p| p.column.id == "pts")
            .unwrap()
            .value
            .sort_text(),
        "42.5"
    );
    rt.update(|s, tx| {
        let ops = s.db_undo.take().unwrap();
        s.undo_archive(ops, tx);
    });
    assert_ne!(
        rt.state.records.get("block", "row-1").unwrap().value["properties"]["pts"],
        json!([["42.5"]])
    );
}

#[test]
fn invalid_number_stays_open_without_write_and_read_only_fields_do_not_open() {
    let mut rt = runtime("db-props-expanded");
    let props =
        super::super::properties::page_property_values(&rt.state.records, "property-page").unwrap();
    let number = props
        .iter()
        .find(|p| p.column.id == "amount")
        .unwrap()
        .column
        .clone();
    rt.update(|s, tx| {
        s.open_db_value(
            "property-page",
            number,
            "page-property-value-amount".into(),
            tx,
        )
    });
    rt.state.db_value_edit.as_mut().unwrap().input = TextEdit::new("invalid");
    rt.update(|s, tx| s.finish_db_value(tx));
    assert!(rt.state.db_value_edit.as_ref().unwrap().error);
    assert!(
        rt.state
            .records
            .get("block", "property-page")
            .unwrap()
            .value["properties"]["amount"]
            .is_null()
    );
    rt.state.db_value_edit = None;
    let computed = props
        .iter()
        .find(|p| p.column.id == "computed")
        .unwrap()
        .column
        .clone();
    rt.update(|s, tx| s.open_db_value("property-page", computed, "irrelevant".into(), tx));
    assert!(rt.state.db_value_edit.is_none());
}

#[test]
fn options_create_pick_remove_and_keyboard_navigation_are_local_first() {
    let mut rt = runtime("db");
    let column = super::super::columns(&rt.state.records, "page-db", "view-1")
        .into_iter()
        .find(|c| c.id == "St:a")
        .unwrap();
    rt.update(|s, tx| s.open_db_value("row-1", column, "db-cell-row-1-St:a".into(), tx));
    rt.frame(0.1);
    rt.key(rune::KeyEvent {
        key: Key::Down,
        mods: rune::Mods::default(),
    });
    rt.frame(0.1);
    assert_eq!(rt.state.db_value_edit.as_ref().unwrap().selected, 1);
    rt.key(rune::KeyEvent {
        key: Key::Enter,
        mods: rune::Mods::default(),
    });
    rt.frame(0.1);
    assert!(rt.state.db_value_edit.is_none());
    assert_eq!(
        rt.state.records.get("block", "row-1").unwrap().value["properties"]["St:a"],
        json!([["Blocked"]])
    );
    let column = super::super::columns(&rt.state.records, "page-db", "view-1")
        .into_iter()
        .find(|c| c.id == "tgs")
        .unwrap();
    rt.update(|s, tx| s.open_db_value("row-1", column, "db-cell-row-1-tgs".into(), tx));
    rt.update(|s, tx| s.choose_db_option("New tag".into(), "brown".into(), true, tx));
    assert!(
        rt.state.records.get("collection", "col-1").unwrap().value["schema"]["tgs"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["value"] == "New tag")
    );
    let edit = rt.state.db_value_edit.as_ref().unwrap();
    assert!(selections(&rt.state, edit).contains(&"New tag".into()));
    rt.update(|s, tx| s.choose_db_option("New tag".into(), "brown".into(), false, tx));
    assert!(
        !selections(&rt.state, rt.state.db_value_edit.as_ref().unwrap())
            .contains(&"New tag".into())
    );
}

#[test]
fn date_range_time_and_clear_follow_capture_shapes() {
    let mut rt = runtime("db-props");
    let column = super::super::properties::page_property_values(&rt.state.records, "property-page")
        .unwrap()
        .into_iter()
        .find(|p| p.column.id == "when")
        .unwrap()
        .column;
    rt.update(|s, tx| {
        s.open_db_value(
            "property-page",
            column,
            "page-property-value-when".into(),
            tx,
        )
    });
    rt.update(|s, tx| {
        s.set_db_date("2026-12-09".into(), tx);
        s.toggle_db_date(true, tx);
        s.toggle_db_date(false, tx);
    });
    let date = &rt
        .state
        .records
        .get("block", "property-page")
        .unwrap()
        .value["properties"]["when"][0][1][0][1];
    assert_eq!(date["type"], "datetimerange");
    assert_eq!(date["start_date"], "2026-12-09");
    assert_eq!(date["end_date"], "2026-12-09");
    assert_eq!(date["start_time"], "09:00");
    assert_eq!(date["time_zone"], "Europe/Zurich");
    rt.update(|s, tx| {
        s.db_value_edit.as_mut().unwrap().time_input = TextEdit::new("14:30");
        s.db_date_field_changed(1, tx);
    });
    assert_eq!(
        rt.state
            .records
            .get("block", "property-page")
            .unwrap()
            .value["properties"]["when"][0][1][0][1]["start_time"],
        "14:30"
    );
    rt.update(|s, tx| {
        let edit = s.db_value_edit.take().unwrap();
        s.write_db_value(&edit.page, &edit.column.id, "set", json!([]), None, tx);
    });
    assert_eq!(
        rt.state
            .records
            .get("block", "property-page")
            .unwrap()
            .value["properties"]["when"],
        json!([])
    );
}

#[test]
fn dates_and_times_accept_human_and_wire_formats() {
    for value in [
        "Nov 26, 2026",
        "November 26, 2026",
        "Nov 26 2026",
        "2026-11-26",
        "11/26/2026",
        " Nov  26, 2026 ",
    ] {
        assert_eq!(parse_date_input(value).unwrap().to_string(), "2026-11-26");
    }
    assert_eq!(display_date("2026-11-26"), "Nov 26, 2026");
    for value in ["9:30 AM", "9:30am", "09:30"] {
        assert_eq!(
            parse_time_input(value).unwrap().format("%H:%M").to_string(),
            "09:30"
        );
    }
    assert_eq!(display_time("21:30"), "9:30 PM");
    assert!(parse_date_input("Nov 31, 2026").is_none());
    assert!(parse_time_input("25:70").is_none());
}

#[test]
fn calendar_week_preference_only_uses_current_user() {
    let mut rt = runtime("db-props");
    assert!(!monday_first(&rt.state));
    rt.state.records.merge_response(&json!({"user_settings":{
        "other":{"value":{"id":"other","settings":{"start_calendar_week_on_monday":true}}},
        "user-1":{"value":{"id":"user-1","settings":{"start_calendar_week_on_monday":true}}}
    }}));
    assert!(monday_first(&rt.state));
    rt.state
        .records
        .apply_operations(&[notion_model::Operation::new(
            notion_model::Pointer::new("user_settings", "user-1", None),
            &["settings"],
            "set",
            json!({"start_day_of_week":"Monday"}),
        )])
        .unwrap();
    assert!(monday_first(&rt.state));
    rt.state
        .records
        .apply_operations(&[notion_model::Operation::new(
            notion_model::Pointer::new("user_settings", "user-1", None),
            &["settings"],
            "set",
            json!({"start_day_of_week":"Sunday"}),
        )])
        .unwrap();
    assert!(!monday_first(&rt.state));
}

#[test]
fn page_date_editor_prefers_below_and_flips_only_when_needed() {
    for (height, below) in [(1300.0, true), (900.0, false)] {
        let mut s = AppState::new();
        crate::db::properties_scene::install(&mut s);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1280.0, height),
            rune::Env::new(false, 1.0),
        );
        rt.frame(0.0);
        let column =
            super::super::properties::page_property_values(&rt.state.records, "property-page")
                .unwrap()
                .into_iter()
                .find(|p| p.column.id == "when")
                .unwrap()
                .column;
        rt.update(|s, tx| {
            s.open_db_value(
                "property-page",
                column,
                "page-property-value-when".into(),
                tx,
            )
        });
        rt.frame(0.1);
        rt.frame(0.1);
        let (anchor, _) = rt.presented("page-property-value-when").unwrap();
        let (popup, _) = rt.presented("db-value-editor").unwrap();
        assert!((anchor[0] - popup[0]).abs() < 1.0, "{anchor:?} {popup:?}");
        if below {
            assert!(
                popup[1] >= anchor[1] + anchor[3] + 3.0,
                "{anchor:?} {popup:?}"
            );
        } else {
            assert!(
                popup[1] + popup[3] <= anchor[1] - 3.0,
                "{anchor:?} {popup:?}"
            );
        }
        assert_eq!(
            rt.state.db_value_edit.as_ref().unwrap().input.text,
            "Nov 26, 2026"
        );
        rt.update(|s, tx| s.finish_db_value(tx));
        assert!(
            rt.state.db_undo.is_none(),
            "opening/closing a formatted date must not write"
        );
    }
}

#[test]
fn dismissing_date_editor_commits_human_time_and_end_date() {
    let mut rt = runtime("db-props");
    let column = super::super::properties::page_property_values(&rt.state.records, "property-page")
        .unwrap()
        .into_iter()
        .find(|p| p.column.id == "when")
        .unwrap()
        .column;
    rt.update(|s, tx| {
        s.open_db_value(
            "property-page",
            column,
            "page-property-value-when".into(),
            tx,
        );
        s.toggle_db_date(true, tx);
        s.toggle_db_date(false, tx);
        let edit = s.db_value_edit.as_mut().unwrap();
        edit.input = TextEdit::new("2026-11-27");
        edit.end_input = TextEdit::new("Nov 28, 2026");
        edit.time_input = TextEdit::new("9:30 PM");
        s.finish_db_value(tx);
    });
    let date = &rt
        .state
        .records
        .get("block", "property-page")
        .unwrap()
        .value["properties"]["when"][0][1][0][1];
    assert_eq!(date["start_date"], "2026-11-27");
    assert_eq!(date["end_date"], "2026-11-28");
    assert_eq!(date["start_time"], "21:30");
    assert!(rt.state.db_value_edit.is_none());
}
