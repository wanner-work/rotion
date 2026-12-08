//! Shared, local-first editors for existing database property values.
use super::{Column, ColumnKind};
use crate::state::AppState;
use chrono::{Datelike, Duration, NaiveDate, Utc};
use notion_model::actions;
use notion_ui::{Pal, TextStyles as T, widgets};
use rune::{El, Key, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;

#[derive(Clone)]
pub struct ValueEditor {
    pub page: String,
    pub column: Column,
    pub anchor: String,
    pub input: TextEdit,
    pub selected: usize,
    pub month: NaiveDate,
    pub date: Value,
    pub end_input: TextEdit,
    pub time_input: TextEdit,
    pub end_time_input: TextEdit,
    pub error: bool,
    pub monday_first: bool,
}

fn parse_date_input(input: &str) -> Option<NaiveDate> {
    let input = input.split_whitespace().collect::<Vec<_>>().join(" ");
    [
        "%Y-%m-%d",
        "%b %e, %Y",
        "%B %e, %Y",
        "%b %e %Y",
        "%B %e %Y",
        "%m/%d/%Y",
    ]
    .iter()
    .find_map(|format| NaiveDate::parse_from_str(&input, format).ok())
}

fn display_date(input: &str) -> String {
    parse_date_input(input)
        .map(|d| d.format("%b %-d, %Y").to_string())
        .unwrap_or_else(|| input.into())
}

fn parse_time_input(input: &str) -> Option<chrono::NaiveTime> {
    let input = input.trim().to_uppercase();
    ["%I:%M %p", "%I:%M%p", "%I %p", "%I%p", "%H:%M"]
        .iter()
        .find_map(|format| chrono::NaiveTime::parse_from_str(&input, format).ok())
}

fn display_time(input: &str) -> String {
    parse_time_input(input)
        .map(|t| t.format("%-I:%M %p").to_string())
        .unwrap_or_else(|| input.into())
}

fn monday_first(s: &AppState) -> bool {
    let Some(settings) = s
        .user_id()
        .and_then(|id| s.records.get("user_settings", id))
        .map(|r| &r.value["settings"])
    else {
        return false;
    };
    settings["start_calendar_week_on_monday"]
        .as_bool()
        .unwrap_or(false)
        || settings["start_day_of_week"]
            .as_str()
            .is_some_and(|day| day.eq_ignore_ascii_case("monday"))
        || settings["start_day_of_week"].as_u64() == Some(1)
}

pub fn editable(kind: ColumnKind) -> bool {
    matches!(
        kind,
        ColumnKind::Text
            | ColumnKind::Number
            | ColumnKind::Url
            | ColumnKind::Checkbox
            | ColumnKind::Select
            | ColumnKind::MultiSelect
            | ColumnKind::Status
            | ColumnKind::Date
            | ColumnKind::Person
    )
}

/// Validate and encode user input without losing the existing value on errors.
pub fn parse_value(kind: ColumnKind, input: &str) -> Result<Value, &'static str> {
    if input.trim().is_empty() {
        return Ok(json!([]));
    }
    match kind {
        ColumnKind::Number => {
            let value = input.trim().replace(',', "");
            let number = value.parse::<f64>().map_err(|_| "Enter a number")?;
            if !number.is_finite() {
                return Err("Enter a finite number");
            }
            Ok(json!([[number.to_string()]]))
        }
        ColumnKind::Url => {
            let input = input.trim();
            Ok(json!([[input, [["a", input]]]]))
        }
        _ => Ok(json!([[input]])),
    }
}

fn raw<'a>(s: &'a AppState, edit: &ValueEditor) -> &'a Value {
    s.records
        .get("block", &edit.page)
        .map(|r| &r.value["properties"][&edit.column.id])
        .unwrap_or(&Value::Null)
}

fn selections(s: &AppState, edit: &ValueEditor) -> Vec<String> {
    if edit.column.kind == ColumnKind::Person {
        return raw(s, edit)
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|v| v[1].as_array().into_iter().flatten())
            .filter(|a| a[0] == "u")
            .filter_map(|a| a[1].as_str().map(str::to_owned))
            .collect();
    }
    let mut selected: Vec<String> = raw(s, edit)
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v[0].as_str())
        .flat_map(|v| v.split(','))
        .filter(|v| !v.is_empty())
        .map(|v| {
            edit.column
                .options
                .iter()
                .find(|(id, _, _)| id == v)
                .map(|(_, _, label)| label.clone())
                .unwrap_or_else(|| v.to_owned())
        })
        .collect();
    if selected.is_empty() && edit.column.kind == ColumnKind::Status {
        if let Some(default) = s
            .records
            .get("block", &edit.page)
            .and_then(|r| r.value["parent_id"].as_str())
            .and_then(|id| s.records.get("collection", id))
            .and_then(|r| r.value["schema"][&edit.column.id]["defaultOption"].as_str())
            .filter(|v| !v.is_empty())
        {
            selected.push(default.into());
        }
    }
    selected
}

impl AppState {
    pub fn open_db_value(&mut self, page: &str, column: Column, anchor: String, tx: &mut Tx) {
        crate::activity::log(format!("Edit database value {:?} of row {}", column.kind, crate::activity::short(page)));
        if self.read_only() || !editable(column.kind) {
            return;
        }
        self.finish_db_value(tx);
        if self.db_value_edit.is_some() {
            return;
        }
        let value = self
            .records
            .get("block", page)
            .map(|r| r.value["properties"][&column.id].clone())
            .unwrap_or(Value::Null);
        if column.kind == ColumnKind::Url && tx.mods().cmd {
            if let Some(url) = value[0][0].as_str().filter(|v| !v.is_empty()) {
                let _ = tx.open_url(url);
            }
            return;
        }
        if column.kind == ColumnKind::Checkbox {
            self.write_db_value(
                page,
                &column.id,
                "set",
                json!([[if value[0][0] == "Yes" { "No" } else { "Yes" }]]),
                None,
                tx,
            );
            return;
        }
        let date = value
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|v| v[1].as_array().into_iter().flatten())
            .find(|a| a[0] == "d")
            .map(|a| a[1].clone())
            .unwrap_or(json!({}));
        let input = if column.kind == ColumnKind::Date {
            display_date(date["start_date"].as_str().unwrap_or_default())
        } else if matches!(
            column.kind,
            ColumnKind::Text | ColumnKind::Number | ColumnKind::Url
        ) {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v[0].as_str())
                .collect::<String>()
        } else {
            String::new()
        };
        let month = date["start_date"]
            .as_str()
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .unwrap_or_else(|| {
                chrono::DateTime::<Utc>::from_timestamp_millis(crate::state::now_ms() as i64)
                    .unwrap()
                    .date_naive()
            })
            .with_day(1)
            .unwrap();
        let end_input = TextEdit::new(display_date(date["end_date"].as_str().unwrap_or_default()));
        let time_input =
            TextEdit::new(display_time(date["start_time"].as_str().unwrap_or("09:00")));
        let end_time_input =
            TextEdit::new(display_time(date["end_time"].as_str().unwrap_or("09:00")));
        let monday_first = monday_first(self);
        self.db_value_edit = Some(ValueEditor {
            page: page.into(),
            column,
            anchor,
            input: TextEdit::new(input),
            selected: 0,
            month,
            date,
            end_input,
            time_input,
            end_time_input,
            error: false,
            monday_first,
        });
        tx.focus_when_shown("db-value-input", false);
        tx.instant();
    }

    fn write_db_value(
        &mut self,
        page: &str,
        property: &str,
        primitive: &str,
        args: Value,
        option: Option<Value>,
        tx: &mut Tx,
    ) {
        if self.read_only() {
            return;
        }
        let ctx = self.edit_context();
        match actions::edit_database_property(
            &self.records,
            &ctx,
            page,
            property,
            primitive,
            args,
            option,
        ) {
            Ok(action) => match action.apply(&mut self.records) {
                Ok(()) => {
                    let transactions: Vec<_> = action.clone().into_transactions().collect();
                    self.commit_transactions(&transactions, false);
                    self.db_undo = Some(action.inverse);
                }
                Err(e) => self.error("Database", format!("Could not change property: {e}"), tx),
            },
            Err(e) => self.error("Database", format!("Could not change property: {e}"), tx),
        }
        tx.instant();
    }

    pub fn finish_db_value(&mut self, tx: &mut Tx) {
        let Some(edit) = self.db_value_edit.clone() else {
            return;
        };
        if matches!(
            edit.column.kind,
            ColumnKind::Text | ColumnKind::Number | ColumnKind::Url
        ) {
            match parse_value(edit.column.kind, &edit.input.text) {
                Ok(value) => {
                    if raw(self, &edit) != &value
                        && !(raw(self, &edit).is_null() && value == json!([]))
                    {
                        self.write_db_value(&edit.page, &edit.column.id, "set", value, None, tx);
                    }
                }
                Err(_) => {
                    self.db_value_edit.as_mut().unwrap().error = true;
                    tx.instant();
                    return;
                }
            }
        } else if edit.column.kind == ColumnKind::Date && !edit.input.text.trim().is_empty() {
            let Some(day) = parse_date_input(&edit.input.text) else {
                self.db_value_edit.as_mut().unwrap().error = true;
                tx.instant();
                return;
            };
            let iso = day.to_string();
            if edit.date["start_date"].as_str() != Some(&iso) {
                self.set_db_date(iso, tx);
            }
            // Modal dismissal can remove the field before its blur handler runs.
            // Commit every visible secondary field here as well (unchanged values
            // are ignored), so clicking outside never drops a typed time/end date.
            if edit.date["end_date"].is_string() {
                self.db_date_field_changed(0, tx);
            }
            if edit.date["start_time"].is_string() {
                self.db_date_field_changed(1, tx);
                if edit.date["end_date"].is_string() {
                    self.db_date_field_changed(2, tx);
                }
            }
        }
        self.db_value_edit = None;
        tx.instant();
    }

    fn choose_db_option(&mut self, value: String, color: String, create: bool, tx: &mut Tx) {
        let Some(edit) = self.db_value_edit.clone() else {
            return;
        };
        let selected = selections(self, &edit);
        let multiple = edit.column.kind == ColumnKind::MultiSelect;
        let primitive = if edit.column.kind == ColumnKind::Person {
            if selected.contains(&value) {
                "removePerson"
            } else {
                "addPersonAfter"
            }
        } else if selected.contains(&value) {
            "removeSelectOption"
        } else if multiple {
            "addSelectOptionAfter"
        } else {
            "set"
        };
        let args = match primitive {
            "removePerson" | "addPersonAfter" => {
                json!({"pointer":{"table":"notion_user","id":value}})
            }
            "removeSelectOption" | "addSelectOptionAfter" => json!({"option":value}),
            _ => json!([[value]]),
        };
        let option = create
            .then(|| json!({"id":uuid::Uuid::new_v4().to_string(),"value":value,"color":color}));
        self.write_db_value(&edit.page, &edit.column.id, primitive, args, option, tx);
        if multiple || edit.column.kind == ColumnKind::Person || primitive == "removeSelectOption" {
            let current = self.db_value_edit.as_mut().unwrap();
            current.input = TextEdit::new("");
            current.selected = 0;
            if create {
                current.column.options.push((String::new(), color, value));
            }
            tx.focus_when_shown("db-value-input", false);
        } else {
            self.db_value_edit = None;
        }
        tx.instant();
    }

    fn set_db_date(&mut self, day: String, tx: &mut Tx) {
        let Some(edit) = self.db_value_edit.as_mut() else {
            return;
        };
        edit.date["start_date"] = json!(day);
        if edit.date["type"].is_null() {
            edit.date["type"] = json!("date");
        }
        edit.input = TextEdit::new(display_date(&day));
        let (page, property, date) = (edit.page.clone(), edit.column.id.clone(), edit.date.clone());
        self.write_db_value(
            &page,
            &property,
            "set",
            json!([["‣", [["d", date]]]]),
            None,
            tx,
        );
    }

    fn publish_db_date(&mut self, tx: &mut Tx) {
        let Some(edit) = self.db_value_edit.as_ref() else {
            return;
        };
        if edit.date["start_date"].as_str().is_none() {
            return;
        }
        let (page, property, date) = (edit.page.clone(), edit.column.id.clone(), edit.date.clone());
        self.write_db_value(
            &page,
            &property,
            "set",
            json!([["‣", [["d", date]]]]),
            None,
            tx,
        );
    }

    fn toggle_db_date(&mut self, time: bool, tx: &mut Tx) {
        let Some(edit) = self.db_value_edit.as_mut() else {
            return;
        };
        if edit.date["start_date"].is_null() {
            let today =
                chrono::DateTime::<Utc>::from_timestamp_millis(crate::state::now_ms() as i64)
                    .unwrap()
                    .date_naive()
                    .to_string();
            edit.date["start_date"] = json!(today);
            edit.input = TextEdit::new(display_date(&today));
        }
        if time {
            if edit.date["start_time"].is_null() {
                edit.date["start_time"] = json!("09:00");
                edit.date["time_zone"] = json!(
                    super::properties::TIMEZONE
                        .get()
                        .unwrap_or(&chrono_tz::UTC)
                        .name()
                );
                if !edit.date["end_date"].is_null() {
                    edit.date["end_time"] = json!("09:00");
                }
            } else {
                for key in ["start_time", "end_time", "time_zone"] {
                    edit.date.as_object_mut().unwrap().remove(key);
                }
            }
        } else if edit.date["end_date"].is_null() {
            edit.date["end_date"] = edit.date["start_date"].clone();
            edit.end_input = TextEdit::new(edit.input.text.clone());
            if !edit.date["start_time"].is_null() {
                edit.date["end_time"] = edit.date["start_time"].clone();
                edit.end_time_input = edit.time_input.clone();
            }
        } else {
            for key in ["end_date", "end_time"] {
                edit.date.as_object_mut().unwrap().remove(key);
            }
        }
        edit.date["type"] = json!(match (
            !edit.date["start_time"].is_null(),
            !edit.date["end_date"].is_null()
        ) {
            (true, true) => "datetimerange",
            (true, false) => "datetime",
            (false, true) => "daterange",
            _ => "date",
        });
        self.publish_db_date(tx);
    }

    fn db_date_field_changed(&mut self, field: usize, tx: &mut Tx) {
        let Some(edit) = self.db_value_edit.as_mut() else {
            return;
        };
        let (key, input, date) = match field {
            0 => ("end_date", &edit.end_input.text, true),
            1 => ("start_time", &edit.time_input.text, false),
            _ => ("end_time", &edit.end_time_input.text, false),
        };
        let value = if date {
            parse_date_input(input).map(|d| d.to_string())
        } else {
            parse_time_input(input).map(|t| t.format("%H:%M").to_string())
        };
        if let Some(value) = value {
            if edit.date[key].as_str() != Some(&value) {
                edit.date[key] = json!(value);
                self.publish_db_date(tx);
            }
        }
    }
}

fn candidates(s: &AppState, edit: &ValueEditor) -> Vec<(String, String, String, bool)> {
    let query = edit.input.text.to_lowercase();
    if edit.column.kind == ColumnKind::Person {
        let mut users: Vec<_> = s
            .records
            .table("notion_user")
            .map(|(id, r)| {
                let name = r.value["name"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        format!(
                            "{} {}",
                            r.value["given_name"].as_str().unwrap_or_default(),
                            r.value["family_name"].as_str().unwrap_or_default()
                        )
                        .trim()
                        .to_owned()
                    });
                (
                    id.to_owned(),
                    if name.is_empty() { id.into() } else { name },
                    "default".into(),
                    false,
                )
            })
            .collect();
        if let Some(id) = s.user_id().filter(|id| !users.iter().any(|u| u.0 == *id)) {
            users.push((id.into(), "You".into(), "default".into(), false));
        }
        users.sort_by(|a, b| a.1.cmp(&b.1));
        users.retain(|u| u.1.to_lowercase().contains(&query));
        return users;
    }
    let mut options: Vec<_> = edit
        .column
        .options
        .iter()
        .filter(|(_, _, v)| v.to_lowercase().contains(&query))
        .map(|(_, c, v)| (v.clone(), v.clone(), c.clone(), false))
        .collect();
    if !query.trim().is_empty()
        && matches!(
            edit.column.kind,
            ColumnKind::Select | ColumnKind::MultiSelect
        )
        && !edit
            .column
            .options
            .iter()
            .any(|(_, _, v)| v.eq_ignore_ascii_case(edit.input.text.trim()))
    {
        let colors = [
            "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red", "gray",
        ];
        options.push((
            edit.input.text.trim().into(),
            format!("Create {}", edit.input.text.trim()),
            colors[edit.column.options.len() % colors.len()].into(),
            true,
        ));
    }
    options
}

pub fn popover(s: &AppState, pal: &'static Pal) -> El {
    let edit = s.db_value_edit.as_ref().unwrap();
    let opts = candidates(s, edit);
    let keyboard_opts = opts.clone();
    let mut popup = widgets::popover(pal)
        .key("db-value-editor")
        .w(300.0)
        .padding(6.0)
        .gap(4.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .on_key(|s: &mut AppState, key, tx| {
            if key.is_command('z') && s.db_undo.is_some() {
                let ops = s.db_undo.take().unwrap();
                s.undo_archive(ops, tx);
                return true;
            }
            false
        });
    let input = rune::text_input(&edit.input, T::CHROME)
        .key("db-value-input")
        .label(edit.column.name.clone())
        .placeholder(
            if edit.column.kind == ColumnKind::Person {
                "Search for people or groups…"
            } else if matches!(
                edit.column.kind,
                ColumnKind::Select | ColumnKind::MultiSelect | ColumnKind::Status
            ) {
                "Search for an option..."
            } else if edit.column.kind == ColumnKind::Date {
                "Nov 26, 2026"
            } else {
                "Empty"
            },
            pal.text_faint,
        )
        .single_line()
        .align_y(rune::Align::Center)
        .w_full()
        .h(30.0)
        .px(8.0)
        .py(4.0)
        .radius(4.0)
        .border(1.0, if edit.error { pal.danger } else { pal.border })
        .color(pal.text)
        .caret(pal.caret, pal.text_selection)
        .on_edit(|s: &mut AppState| &mut s.db_value_edit.as_mut().unwrap().input)
        .on_input_change(|s: &mut AppState, tx| {
            let e = s.db_value_edit.as_mut().unwrap();
            e.selected = 0;
            e.error = false;
            tx.instant();
        })
        .on_input_key(move |s: &mut AppState, key, tx| {
            let Some(edit) = s.db_value_edit.clone() else {
                return false;
            };
            match key.key {
                Key::Escape => {
                    s.finish_db_value(tx);
                    true
                }
                Key::Enter => {
                    if let Some((value, _, color, create)) = keyboard_opts.get(edit.selected) {
                        s.choose_db_option(value.clone(), color.clone(), *create, tx);
                    } else {
                        s.finish_db_value(tx);
                    }
                    true
                }
                Key::Down | Key::Up if !keyboard_opts.is_empty() => {
                    let n = keyboard_opts.len();
                    s.db_value_edit.as_mut().unwrap().selected = if key.key == Key::Down {
                        (edit.selected + 1) % n
                    } else {
                        (edit.selected + n - 1) % n
                    };
                    tx.instant();
                    true
                }
                Key::Backspace
                    if edit.input.text.is_empty()
                        && matches!(
                            edit.column.kind,
                            ColumnKind::MultiSelect | ColumnKind::Person
                        ) =>
                {
                    if let Some(last) = selections(s, &edit).last() {
                        s.choose_db_option(last.clone(), "default".into(), false, tx);
                    }
                    true
                }
                _ => false,
            }
        });
    popup = popup.child(input);
    if edit.error {
        popup = popup.child(
            text("Enter a valid value")
                .font(T::CHROME_SMALL)
                .color(pal.danger),
        );
    }
    if edit.column.kind == ColumnKind::Date {
        return popup.child(calendar(edit, pal));
    }
    if matches!(
        edit.column.kind,
        ColumnKind::Select | ColumnKind::MultiSelect | ColumnKind::Status | ColumnKind::Person
    ) {
        let selected = selections(s, edit);
        if !selected.is_empty() {
            popup = popup.child(
                row()
                    .w_full()
                    .gap(4.0)
                    .children(selected.iter().map(|value| {
                        let label = opts
                            .iter()
                            .find(|o| &o.0 == value)
                            .map(|o| o.1.clone())
                            .unwrap_or(value.clone());
                        let value = value.clone();
                        let color = edit
                            .column
                            .options
                            .iter()
                            .find(|(_, _, v)| v == &value)
                            .map(|(_, c, _)| c.as_str())
                            .unwrap_or("default");
                        row()
                            .px(6.0)
                            .h(25.0)
                            .center_y()
                            .radius(4.0)
                            .fill(pal.hover)
                            .cursor(rune::Cursor::Pointer)
                            .on_press_tx(move |s: &mut AppState, tx| {
                                s.choose_db_option(value.clone(), "default".into(), false, tx)
                            })
                            .child(widgets::pill(pal, &format!("{label} ×"), color))
                    })),
            );
        }
        let mut list = col().w_full().max_h(260.0).scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
        for (index, (value, label, color, create)) in opts.into_iter().enumerate() {
            let pill = if edit.column.kind == ColumnKind::Person || create {
                text(label).font(T::CHROME).color(pal.text)
            } else {
                widgets::pill(pal, &label, &color)
            };
            list = list.child(
                row()
                    .key(format!("db-value-option-{index}"))
                    .w_full()
                    .h(30.0)
                    .px(6.0)
                    .gap(6.0)
                    .center_y()
                    .radius(4.0)
                    .fill(if index == edit.selected {
                        pal.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(pal.hover)
                    .cursor(rune::Cursor::Pointer)
                    .on_press_tx(move |s: &mut AppState, tx| {
                        s.choose_db_option(value.clone(), color.clone(), create, tx)
                    })
                    .child(pill),
            );
        }
        popup = popup.child(list);
    }
    popup
}

fn calendar(edit: &ValueEditor, pal: &'static Pal) -> El {
    let mut calendar = col().w_full().gap(4.0);
    if !edit.date["start_time"].is_null() {
        calendar = calendar.child(date_field(edit, 1, pal));
    }
    if !edit.date["end_date"].is_null() {
        calendar = calendar.child(date_field(edit, 0, pal));
        if !edit.date["start_time"].is_null() {
            calendar = calendar.child(date_field(edit, 2, pal));
        }
    }
    let mut heading = row().w_full().center_y();
    for (label, delta) in [("‹", -1), ("", 0), ("›", 1)] {
        if delta == 0 {
            heading = heading.child(
                text(edit.month.format("%b %Y").to_string())
                    .grow(1.0)
                    .font(T::CHROME_MEDIUM)
                    .color(pal.text),
            );
        } else {
            heading = heading.child(
                row()
                    .w(28.0)
                    .h(28.0)
                    .center()
                    .radius(4.0)
                    .hover_fill(pal.hover)
                    .cursor(rune::Cursor::Pointer)
                    .on_press_tx(move |s: &mut AppState, tx| {
                        let edit = s.db_value_edit.as_mut().unwrap();
                        edit.month = if delta < 0 {
                            (edit.month - Duration::days(1)).with_day(1).unwrap()
                        } else {
                            (edit.month + Duration::days(32)).with_day(1).unwrap()
                        };
                        tx.instant();
                    })
                    .child(text(label).font(T::CHROME_LARGE).color(pal.text_muted)),
            );
        }
    }
    calendar = calendar.child(heading).child(
        row().w_full().children(
            (if edit.monday_first {
                ["M", "T", "W", "T", "F", "S", "S"]
            } else {
                ["S", "M", "T", "W", "T", "F", "S"]
            })
            .iter()
            .map(|day| {
                row()
                    .w(40.0)
                    .h(24.0)
                    .center()
                    .child(text(*day).font(T::CHROME_SMALL).color(pal.text_faint))
            }),
        ),
    );
    let offset = if edit.monday_first {
        edit.month.weekday().num_days_from_monday()
    } else {
        edit.month.weekday().num_days_from_sunday()
    };
    let start = edit.month - Duration::days(offset as i64);
    for week in 0..6 {
        let mut days = row().w_full();
        for day in 0..7 {
            let date = start + Duration::days(week * 7 + day);
            let iso = date.format("%Y-%m-%d").to_string();
            let selected = edit.date["start_date"] == iso;
            days = days.child(
                row()
                    .key(format!("db-date-{iso}"))
                    .w(40.0)
                    .h(30.0)
                    .center()
                    .radius(4.0)
                    .fill(if selected {
                        pal.accent
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(pal.hover)
                    .cursor(rune::Cursor::Pointer)
                    .on_press_tx(move |s: &mut AppState, tx| {
                        let edit = s.db_value_edit.as_mut().unwrap();
                        if !edit.date["end_date"].is_null() {
                            let start = edit.date["start_date"].as_str().unwrap_or_default();
                            if iso.as_str() < start {
                                edit.date["end_date"] = edit.date["start_date"].clone();
                                edit.date["start_date"] = json!(iso);
                                edit.input = TextEdit::new(display_date(&iso));
                            } else {
                                edit.date["end_date"] = json!(iso);
                            }
                            edit.end_input = TextEdit::new(display_date(
                                edit.date["end_date"].as_str().unwrap_or_default(),
                            ));
                            s.publish_db_date(tx);
                        } else {
                            s.set_db_date(iso.clone(), tx);
                        }
                    })
                    .child(
                        text(date.day().to_string())
                            .font(T::CHROME)
                            .color(if selected {
                                rune::Color::WHITE
                            } else if date.month() == edit.month.month() {
                                pal.text
                            } else {
                                pal.text_faint
                            }),
                    ),
            );
        }
        calendar = calendar.child(days);
    }
    for (label, time, on) in [
        ("End date", false, !edit.date["end_date"].is_null()),
        ("Include time", true, !edit.date["start_time"].is_null()),
    ] {
        calendar = calendar.child(
            row()
                .key(if time { "db-date-time" } else { "db-date-end" })
                .w_full()
                .h(30.0)
                .px(6.0)
                .center_y()
                .radius(4.0)
                .hover_fill(pal.hover)
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| s.toggle_db_date(time, tx))
                .child(text(label).grow(1.0).font(T::CHROME).color(pal.text))
                .child(
                    row()
                        .w(26.0)
                        .h(16.0)
                        .px(2.0)
                        .radius(8.0)
                        .center_y()
                        .fill(if on { pal.accent } else { pal.border })
                        .children(on.then(|| row().grow(1.0)))
                        .child(row().w(12.0).h(12.0).radius(6.0).fill(rune::Color::WHITE))
                        .children((!on).then(|| row().grow(1.0))),
                ),
        );
    }
    calendar.child(
        row()
            .key("db-date-clear")
            .w_full()
            .h(30.0)
            .px(6.0)
            .center_y()
            .radius(4.0)
            .hover_fill(pal.hover)
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(|s: &mut AppState, tx| {
                if let Some(edit) = s.db_value_edit.take() {
                    s.write_db_value(&edit.page, &edit.column.id, "set", json!([]), None, tx);
                }
            })
            .child(text("Clear").font(T::CHROME).color(pal.text_muted)),
    )
}

fn date_field(edit: &ValueEditor, field: usize, pal: &'static Pal) -> El {
    let (input, label) = match field {
        0 => (&edit.end_input, "End date"),
        1 => (&edit.time_input, "Start time"),
        _ => (&edit.end_time_input, "End time"),
    };
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(label)
                .w(80.0)
                .font(T::CHROME_SMALL)
                .color(pal.text_muted),
        )
        .child(
            rune::text_input(input, T::CHROME)
                .key(format!("db-date-field-{field}"))
                .label(label)
                .single_line()
                .align_y(rune::Align::Center)
                .grow(1.0)
                .h(28.0)
                .px(8.0)
                .py(4.0)
                .radius(4.0)
                .border(1.0, pal.border)
                .color(pal.text)
                .caret(pal.caret, pal.text_selection)
                .on_edit(move |s: &mut AppState| {
                    let e = s.db_value_edit.as_mut().unwrap();
                    match field {
                        0 => &mut e.end_input,
                        1 => &mut e.time_input,
                        _ => &mut e.end_time_input,
                    }
                })
                .on_input_change(|_: &mut AppState, tx| tx.instant())
                .on_focus_change(move |s: &mut AppState, focused, tx| {
                    if !focused {
                        s.db_date_field_changed(field, tx);
                        if let Some(edit) = s.db_value_edit.as_mut() {
                            let input = match field {
                                0 => &mut edit.end_input,
                                1 => &mut edit.time_input,
                                _ => &mut edit.end_time_input,
                            };
                            let value = if field == 0 {
                                display_date(&input.text)
                            } else {
                                display_time(&input.text)
                            };
                            *input = TextEdit::new(value);
                            tx.instant();
                        }
                    }
                })
                .on_input_key(move |s: &mut AppState, key, tx| {
                    if matches!(key.key, Key::Enter | Key::Escape) {
                        s.db_date_field_changed(field, tx);
                        s.finish_db_value(tx);
                        true
                    } else {
                        false
                    }
                }),
        )
}
