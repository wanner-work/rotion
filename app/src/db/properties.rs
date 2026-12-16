//! Database entry headers. Collection property_visibility is independent of the
//! view's table_properties; values use the same editors as table cells.
use super::{Cell, Column, ColumnKind, chrome};
use crate::state::AppState;
use chrono::{DateTime, NaiveDate, Utc};
use notion_model::RecordMap;
use notion_ui::{Pal, icons, widgets};
use rune::{El, col, row, text};
use serde_json::Value;
use std::sync::OnceLock;

const PROPERTY_TEXT: rune::TextStyle = rune::TextStyle::new(14.0, 400.0)
    .family(rune::tok::Family::Named("System Font"))
    .lh(20.0);

pub(super) static TIMEZONE: OnceLock<chrono_tz::Tz> = OnceLock::new();

/// Resolve the OS timezone off-thread. Rendering uses bundled timezone rules only,
/// including historical daylight-saving offsets, with no filesystem access.
pub fn init_timezone(wake: rune::Waker) {
    let _ = std::thread::Builder::new()
        .name("notion-timezone".into())
        .spawn(move || {
            let zone = iana_time_zone::get_timezone()
                .ok()
                .and_then(|z| z.parse().ok())
                .unwrap_or(chrono_tz::UTC);
            let _ = TIMEZONE.set(zone);
            wake();
        });
}

#[derive(Clone, Debug)]
pub struct PageProperty {
    pub column: Column,
    pub property_type: String,
    pub value: Cell,
    pub hidden: bool,
}

pub fn column_kind(kind: &str) -> ColumnKind {
    match kind {
        "title" => ColumnKind::Title,
        "text" | "email" | "phone_number" => ColumnKind::Text,
        "number" => ColumnKind::Number,
        "select" => ColumnKind::Select,
        "multi_select" => ColumnKind::MultiSelect,
        "status" => ColumnKind::Status,
        "date" => ColumnKind::Date,
        "created_time" => ColumnKind::CreatedTime,
        "last_edited_time" => ColumnKind::LastEditedTime,
        "checkbox" => ColumnKind::Checkbox,
        "url" => ColumnKind::Url,
        "person" => ColumnKind::Person,
        "relation" => ColumnKind::Relation,
        "file" | "files" => ColumnKind::Files,
        "unique_id" => ColumnKind::UniqueId,
        "formula" | "rollup" => ColumnKind::Formula,
        _ => ColumnKind::Other,
    }
}

fn column(id: &str, spec: &Value) -> Column {
    Column {
        id: id.into(),
        name: spec["name"].as_str().unwrap_or_default().into(),
        kind: column_kind(spec["type"].as_str().unwrap_or_default()),
        width: 180.0,
        options: spec["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|option| {
                (
                    option["id"].as_str().unwrap_or_default().into(),
                    option["color"].as_str().unwrap_or("default").into(),
                    option["value"].as_str().unwrap_or_default().into(),
                )
            })
            .collect(),
        number_format: spec["number_format"].as_str().unwrap_or("number").into(),
    }
}

fn empty(value: &Cell) -> bool {
    match value {
        Cell::Checkbox(checked) => !checked,
        Cell::Pills(pills) => pills.is_empty(),
        _ => value.sort_text().trim().is_empty(),
    }
}

/// All non-title schema fields in collection page-layout order. Explicit entries
/// come first; unlisted schema fields are appended alphabetically (stable id ties).
/// Hidden fields remain in the result at their original positions for expansion.
pub fn page_property_values(records: &RecordMap, page_id: &str) -> Option<Vec<PageProperty>> {
    let page = records.get("block", page_id)?;
    if page.value["parent_table"].as_str()? != "collection" {
        return None;
    }
    let collection = records.get("collection", page.value["parent_id"].as_str()?)?;
    let schema = collection.value["schema"].as_object()?;
    let visibility = collection.value["format"]["property_visibility"].as_array();
    let mut ids: Vec<String> = visibility
        .into_iter()
        .flatten()
        .filter_map(|v| v["property"].as_str())
        .filter(|id| schema.contains_key(*id))
        .map(str::to_owned)
        .collect();
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let mut rest: Vec<_> = schema
        .keys()
        .filter(|id| !ids.contains(id))
        .cloned()
        .collect();
    rest.sort_by(|a, b| {
        schema[a]["name"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase()
            .cmp(
                &schema[b]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_lowercase(),
            )
            .then(a.cmp(b))
    });
    ids.extend(rest);
    Some(
        ids.into_iter()
            .filter_map(|id| {
                let spec = &schema[&id];
                let property_type = spec["type"].as_str().unwrap_or_default();
                if property_type == "title" {
                    return None;
                }
                let column = column(&id, spec);
                let value = property_cell(records, page_id, &column, spec);
                let mode = visibility
                    .into_iter()
                    .flatten()
                    .find(|v| v["property"].as_str() == Some(&id))
                    .and_then(|v| v["visibility"].as_str())
                    .unwrap_or("show");
                let hidden = mode == "hide" || (mode == "hide_if_empty" && empty(&value));
                Some(PageProperty {
                    column,
                    property_type: property_type.into(),
                    value,
                    hidden,
                })
            })
            .collect(),
    )
}

pub(super) fn user_name(records: &RecordMap, id: &str) -> Option<String> {
    let user = &records.get("notion_user", id)?.value;
    if let Some(name) = user["name"].as_str().filter(|n| !n.is_empty()) {
        return Some(name.into());
    }
    let name = [
        user["given_name"].as_str().unwrap_or_default(),
        user["family_name"].as_str().unwrap_or_default(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    (!name.is_empty()).then_some(name)
}

pub(super) fn timestamp(value: &Value) -> String {
    timestamp_in(value, *TIMEZONE.get().unwrap_or(&chrono_tz::UTC))
}

fn timestamp_in(value: &Value, zone: chrono_tz::Tz) -> String {
    let Some(time) = value
        .as_i64()
        .and_then(DateTime::<Utc>::from_timestamp_millis)
    else {
        return String::new();
    };
    time.with_timezone(&zone)
        .format("%B %-d, %Y %-I:%M %p")
        .to_string()
}

fn date_part(date: &str) -> String {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.format("%B %-d, %Y").to_string())
        .unwrap_or_else(|_| date.to_owned())
}

/// Notion date annotation, including optional range and times. Pure formatting;
/// missing/uncomputed values stay empty rather than inventing a formula result.
pub fn format_date(value: &Value) -> String {
    let Some(start) = value["start_date"].as_str().filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let mut result = date_part(start);
    let time = |raw: &str| {
        chrono::NaiveTime::parse_from_str(raw, "%H:%M")
            .map(|t| t.format("%-I:%M %p").to_string())
            .unwrap_or_else(|_| raw.into())
    };
    if let Some(t) = value["start_time"].as_str() {
        result.push_str(&format!(" {}", time(t)));
    }
    if let Some(end) = value["end_date"].as_str().filter(|s| !s.is_empty()) {
        result.push_str(&format!(" → {}", date_part(end)));
        if let Some(t) = value["end_time"].as_str() {
            result.push_str(&format!(" {}", time(t)));
        }
    }
    result
}

/// Shared cell parsing extended with schema defaults, system fields and dates.
/// Callers needing a date-sort key should retain the raw annotation, not sort the
/// human-readable month name returned here.
pub fn property_cell(records: &RecordMap, page_id: &str, column: &Column, spec: &Value) -> Cell {
    let Some(page) = records.get("block", page_id) else {
        return Cell::Text(String::new());
    };
    let kind = spec["type"].as_str().unwrap_or_default();
    let raw = &page.value["properties"][&column.id];
    let annotations = || {
        raw.as_array()
            .into_iter()
            .flatten()
            .flat_map(|segment| segment[1].as_array().into_iter().flatten())
    };
    match kind {
        "created_time" | "last_edited_time" => Cell::Date(timestamp(&page.value[kind])),
        "created_by" | "last_edited_by" => {
            let name = page.value[format!("{kind}_id")]
                .as_str()
                .and_then(|id| user_name(records, id))
                .unwrap_or_default();
            Cell::Text(name)
        }
        "status" => {
            let parsed = super::cell(records, page_id, column);
            if empty(&parsed) {
                let default = spec["defaultOption"].as_str().unwrap_or_default();
                let (label, color) = super::option_label(default, column);
                if label.is_empty() {
                    parsed
                } else {
                    Cell::Pills(vec![(label, color)])
                }
            } else {
                parsed
            }
        }
        "date" => Cell::Date(
            annotations()
                .find(|a| a[0] == "d")
                .map(|a| format_date(&a[1]))
                .unwrap_or_default(),
        ),
        "person" => Cell::Persons(
            annotations()
                .filter(|a| a[0] == "u")
                .filter_map(|a| a[1].as_str().and_then(|id| user_name(records, id)))
                .collect::<Vec<_>>(),
        ),
        "relation" => super::values::relation_cell(records, page_id, &column.id),
        "multi_select" => Cell::Pills(
            raw.as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s[0].as_str())
                .flat_map(|s| s.split(','))
                .map(|s| super::option_label(s.trim(), column))
                .filter(|(label, _)| !label.is_empty())
                .collect(),
        ),
        "url" => Cell::Url(super::cell(records, page_id, column).sort_text()),
        "formula" | "rollup" => super::values::computed_cell(records, page_id, &column.id, spec),
        _ => super::cell(records, page_id, column),
    }
}

/// The property-type glyph Notion shows beside a property name. `kind` is the schema type
/// string (`text`, `email`, `rollup`, ...).
pub fn property_icon(kind: &str, pal: &Pal) -> El {
    use notion_ui::property_icons as p;
    if kind == "unique_id" {
        return text("№")
            .font(rune::TextStyle::new(14.0, 500.0).lh(16.0))
            .color(pal.text_muted);
    }
    let icon = match kind {
        "number" => &p::HASH,
        "formula" => &p::SIGMA,
        "rollup" => &p::ROLLUP,
        "created_time" | "last_edited_time" => &p::CLOCK,
        "person" | "created_by" | "last_edited_by" => &icons::USERS,
        "select" => &p::CIRCLE_DOWN,
        "status" => &p::BURST,
        "multi_select" => &p::MULTI_SELECT,
        "date" => &icons::CALENDAR,
        "checkbox" => &icons::SQUARE_CHECK,
        "url" => &icons::LINK,
        "relation" => &p::RELATION,
        "file" | "files" => &icons::FILE,
        "email" => &icons::AT_SIGN,
        "phone_number" | "phone" => &p::PHONE,
        "title" => &icons::TYPE,
        "text" => &p::TEXT_LINES,
        _ => &p::TEXT_LINES,
    };
    icons::ic(icon, 16.0, pal.text_muted)
}

/// Reusable database-page header, rendered BETWEEN the title and body in full
/// page tabs. Expansion is local; editable values mount the shared value editor.
pub fn page_properties(s: &AppState, page_id: &str, pal: &'static Pal) -> Option<El> {
    let properties = page_property_values(&s.records, page_id)?;
    let expanded = s.expanded_page_properties.contains(page_id);
    let hidden = properties.iter().filter(|p| p.hidden).count();
    let mut list = col()
        .key(format!("page-properties-{page_id}"))
        .w_full()
        .pt(8.0)
        .pb(18.0);
    for property in properties.iter().filter(|p| expanded || !p.hidden) {
        let value = match &property.value {
            Cell::Checkbox(checked) => widgets::checkbox(pal, *checked, 16.0),
            Cell::Pills(pills) if !pills.is_empty() => {
                row().gap(5.0).flex_wrap().children(pills.iter().map(|(label, color)| {
                    let label = if property.property_type == "status" {
                        format!("● {label}")
                    } else {
                        label.clone()
                    };
                    widgets::pill(pal, &label, color)
                }))
            }
            Cell::Files(files) if !files.is_empty() => chrome::files_el(s, page_id, files, pal, true),
            Cell::Persons(names) if !names.is_empty() => {
                chrome::persons_el(names, PROPERTY_TEXT, pal, pal.text, 20.0)
            }
            Cell::Relations(relations) if !relations.is_empty() => {
                chrome::relations_el(s, relations, PROPERTY_TEXT, pal, pal.text, true)
            }
            Cell::Url(url) if !url.is_empty() => {
                chrome::url_el(url, PROPERTY_TEXT, pal.text, pal.text_muted)
            }
            Cell::RichText(segments) => {
                chrome::rich_text_el(segments, PROPERTY_TEXT, pal, pal.text, true)
            }
            Cell::UniqueId(id) if !id.is_empty() => text(id.clone())
                .font(PROPERTY_TEXT)
                .color(pal.text_muted)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
            value => {
                let value = value.sort_text();
                let color = if value.is_empty() {
                    pal.text_faint
                } else if property.property_type == "url" {
                    pal.accent
                } else {
                    pal.text
                };
                text(if value.is_empty() {
                    "Empty".into()
                } else {
                    value
                })
                .font(PROPERTY_TEXT)
                .color(color)
                .wrap_anywhere()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
            }
        };
        let page = page_id.to_owned();
        let column = property.column.clone();
        let anchor = format!("page-property-value-{}", property.column.id);
        let editable = super::edit::editable(column.kind) && !s.read_only();
        let value_row = row().key(anchor.clone()).grow(1.0).min_w(0.0).min_h(34.0).py(7.0).items_start().radius(4.0)
            .child(value);
        let value_row = if editable {
            value_row.hover_fill(pal.hover).cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| s.open_db_value(&page, column.clone(), anchor.clone(), tx))
        } else { value_row };
        list = list.child(
            row()
                .key(format!("page-property-{}", property.column.id))
                .w_full()
                .min_h(34.0)
                .items_start()
                .gap(12.0)
                .child(
                    row()
                        .w(160.0)
                        .min_w(160.0)
                        .h(34.0)
                        .gap(9.0)
                        .center_y()
                        .child(property_icon(&property.property_type, pal))
                        .child(
                            text(property.column.name.clone())
                                .font(PROPERTY_TEXT)
                                .color(pal.text_muted)
                                .truncate(),
                        ),
                )
                .child(value_row),
        );
    }
    if hidden > 0 {
        let id = page_id.to_owned();
        let noun = if hidden == 1 {
            "property"
        } else {
            "properties"
        };
        let label = if expanded {
            format!("Hide {hidden} {noun}")
        } else {
            format!("{hidden} more {noun}")
        };
        list = list.child(
            row()
                .key(format!("page-properties-toggle-{page_id}"))
                .w_full()
                .h(29.0)
                .gap(9.0)
                .center_y()
                .radius(4.0)
                .hover_fill(pal.hover)
                .role("button")
                .label(label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| {
                    if !s.expanded_page_properties.remove(&id) {
                        s.expanded_page_properties.insert(id.clone());
                    }
                    tx.instant();
                })
                .child(icons::ic(
                    if expanded {
                        &icons::CHEVRON_UP
                    } else {
                        &icons::CHEVRON_DOWN
                    },
                    16.0,
                    pal.text_muted,
                ))
                .child(text(label).font(PROPERTY_TEXT).color(pal.text_muted)),
        );
    }
    Some(list.border_sides([0.0, 0.0, 1.0, 0.0], pal.border))
}

impl AppState {
    /// Request missing schema/user dependencies on the existing sync worker pool.
    /// Safe to call after a chunk/record merge and when opening a cached row page.
    pub fn ensure_page_property_records(&mut self, page_id: &str) {
        let Some(page) = self.records.get("block", page_id) else {
            return;
        };
        if page.value["parent_table"].as_str() != Some("collection") {
            return;
        }
        let Some(collection_id) = page.value["parent_id"].as_str() else {
            return;
        };
        let Some(space_id) = page
            .space_id()
            .map(str::to_owned)
            .or_else(|| self.active_space.clone())
        else {
            return;
        };
        let mut missing = Vec::new();
        if self
            .records
            .get("collection", collection_id)
            .is_none_or(|record| !record.value["schema"].is_object() || !record.value["parent_id"].is_string())
        {
            missing.push(("collection", collection_id.to_owned()));
        }
        // Breadcrumb dependencies use the same background worker and deduplication as schema.
        let mut ancestor = self.records.get("collection", collection_id)
            .and_then(|c| c.value["parent_id"].as_str().map(str::to_owned));
        let mut visited = std::collections::HashSet::new();
        while let Some(id) = ancestor {
            if !visited.insert(id.clone()) || visited.len() > 20 { break; }
            let Some(block) = self.records.get("block", &id) else {
                missing.push(("block", id));
                break;
            };
            ancestor = if block.value["parent_table"].as_str().is_none_or(|t| t == "block") {
                block.value["parent_id"].as_str().map(str::to_owned)
            } else { None };
        }
        let mut users: Vec<_> = ["created_by_id", "last_edited_by_id"]
            .iter()
            .filter_map(|key| page.value[*key].as_str())
            .map(str::to_owned)
            .collect();
        if let Some(properties) = page.value["properties"].as_object() {
            for segments in properties.values() {
                for segment in segments.as_array().into_iter().flatten() {
                    for annotation in segment[1].as_array().into_iter().flatten() {
                        if annotation[0] == "u" {
                            if let Some(id) = annotation[1].as_str() {
                                users.push(id.into());
                            }
                        }
                    }
                }
            }
        }
        users.sort();
        users.dedup();
        missing.extend(
            users
                .into_iter()
                .filter(|id| self.records.get("notion_user", id).is_none())
                .map(|id| ("notion_user", id)),
        );
        missing.extend(super::values::missing_value_records(
            &self.records,
            &[page_id.to_owned()],
        ));
        let requests: Vec<_> = missing
            .into_iter()
            .filter(|(table, id)| {
                self.sidebar_requested
                    .insert(format!("{space_id}:{table}:{id}"))
            })
            .map(|(table, id)| {
                notion_api::bodies::SyncRecordRequest::new(table, id, Some(space_id.clone()), -1)
            })
            .collect();
        if !requests.is_empty() {
            self.sync.submit_property_records(space_id, requests);
        }
    }
}

#[cfg(test)]
#[path = "property_tests.rs"]
mod tests;
