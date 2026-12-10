//! Database tables: saved server views with optimistic row edits.

pub mod view;
pub mod edit;
pub mod interactions;
pub mod menu;
pub mod properties;
pub mod properties_scene;
pub mod resize;

use notion_model::RecordMap;

use serde_json::Value;

/// One table column, joined from the view's table_properties and the
/// collection's schema.
#[derive(Clone, Debug)]
pub struct Column {
    pub id: String,
    pub name: String,
    pub kind: ColumnKind,
    pub width: f32,
    /// Select/status options: (id, color, value).
    pub options: Vec<(String, String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Title,
    Text,
    Number,
    Select,
    MultiSelect,
    Status,
    Date,
    CreatedTime,
    LastEditedTime,
    Checkbox,
    Url,
    Person,
    Other,
}

/// A rendered cell value.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    Checkbox(bool),
    /// (label, color-name) pills.
    Pills(Vec<(String, String)>),
    Date(String),
    Url(String),
    Number(String),
}

impl Cell {
    /// The plain text used for sorting and fallback rendering.
    pub fn sort_text(&self) -> String {
        match self {
            Cell::Text(s) | Cell::Number(s) | Cell::Date(s) | Cell::Url(s) => s.clone(),
            Cell::Checkbox(checked) => if *checked { "1".into() } else { "0".into() },
            Cell::Pills(pills) => pills.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>().join(","),
        }
    }
}

/// View state for one collection_view block.
#[derive(Clone, Default)]
pub struct DbState {
    pub view_index: usize,
    pub resize: Option<resize::Resize>,
    /// Row block ids in query order.
    pub rows: Vec<String>,
    /// Only optimistic edits need client ordering; settled queries keep server order.
    pub optimistic: bool,
    pub loading: bool,
    /// The server has more rows than the query returned ("Load more").
    pub has_more: bool,
    /// A "Load more" query is in flight.
    pub loading_more: bool,
    /// Row limit asked for by "Load more"; 0 = the view's own load limit.
    pub limit: u32,
    /// The view's own load limit, the step "Load more" adds (Notion: 50).
    pub page_size: u32,
    /// The server's compiled query for the view (`compiledRequest`): sort,
    /// filter and source, re-sent with a larger limit by "Load more".
    pub compiled: Option<Value>,
}

/// Rows "Load more" adds when the server did not report the view's limit.
pub const DEFAULT_PAGE_SIZE: u32 = 50;

impl DbState {
    /// The limit for the next "Load more": one page beyond what is shown.
    pub fn next_limit(&self) -> u32 {
        let step = if self.page_size == 0 { DEFAULT_PAGE_SIZE } else { self.page_size };
        self.limit.max(step).max(self.rows.len() as u32) + step
    }

    /// Back to the view's first page (another view, or a fresh open).
    pub fn reset_paging(&mut self) {
        self.has_more = false;
        self.loading_more = false;
        self.limit = 0;
        self.compiled = None;
    }
}

/// The collection id a database block points at.
pub fn collection_id(records: &RecordMap, block_id: &str) -> Option<String> {
    let record = records.get("block", block_id)?;
    record.value["collection_id"]
        .as_str()
        .or_else(|| record.value["format"]["collection_pointer"]["id"].as_str())
        .map(str::to_owned)
        // Linked/inline views may keep the collection only on their view records.
        .or_else(|| {
            view_ids(records, block_id).iter().find_map(|view| {
                records.get("collection_view", view).and_then(|v| {
                    v.value["format"]["collection_pointer"]["id"].as_str().map(str::to_owned)
                })
            })
        })
}

/// The view ids of a database block.
pub fn view_ids(records: &RecordMap, block_id: &str) -> Vec<String> {
    records
        .get("block", block_id)
        .map(|record| {
            record.value["view_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|view| view.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The columns of one view: schema order filtered by the view's visible
/// table_properties, title first.
pub fn columns(records: &RecordMap, block_id: &str, view_id: &str) -> Vec<Column> {
    let Some(collection_id) = collection_id(records, block_id) else { return Vec::new() };
    let Some(collection) = records.get("collection", &collection_id) else { return Vec::new() };
    let schema = collection.value["schema"].as_object().cloned().unwrap_or_default();
    let view = records.get("collection_view", view_id);
    let properties = view
        .and_then(|view| view.value["format"]["table_properties"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut columns: Vec<Column> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    // The title property comes from the schema type, not table_properties.
    for (id, spec) in &schema {
        if spec["type"].as_str() == Some("title") {
            columns.push(Column {
                id: id.clone(),
                name: spec["name"].as_str().unwrap_or("Name").to_owned(),
                kind: ColumnKind::Title,
                width: properties.iter().find(|p| p["property"] == id.as_str())
                    .and_then(|p| p["width"].as_f64()).unwrap_or(280.0).clamp(60.0, 2000.0) as f32,
                options: Vec::new(),
            });
            seen.push(id.clone());
            break;
        }
    }
    for property in &properties {
        let Some(id) = property["property"].as_str() else { continue };
        let visible = property["visible"].as_bool().unwrap_or(true);
        if !visible || seen.iter().any(|seen| seen == id) {
            continue;
        }
        let Some(spec) = schema.get(id) else { continue };
        let kind = match spec["type"].as_str().unwrap_or_default() {
            "text" => ColumnKind::Text,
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
            "title" => ColumnKind::Title,
            _ => ColumnKind::Other,
        };
        let options: Vec<(String, String, String)> = spec["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                Some((
                    option["id"].as_str()?.to_owned(),
                    option["color"].as_str().unwrap_or("default").to_owned(),
                    option["value"].as_str().unwrap_or_default().to_owned(),
                ))
            })
            .collect();
        columns.push(Column {
            id: id.to_owned(),
            name: spec["name"].as_str().unwrap_or_default().to_owned(),
            kind,
            width: property["width"].as_f64().unwrap_or(180.0).clamp(60.0, 2000.0) as f32,
            options,
        });
        seen.push(id.to_owned());
    }
    columns
}

/// One row's cell for a column.
pub fn cell(records: &RecordMap, row_id: &str, column: &Column) -> Cell {
    let Some(row) = records.get("block", row_id) else { return Cell::Text(String::new()) };
    let segments = row.value["properties"][&column.id].as_array().cloned().unwrap_or_default();
    match column.kind {
        ColumnKind::Checkbox => Cell::Checkbox(segments.iter().any(|s| s[0].as_str() == Some("Yes"))),
        ColumnKind::Select | ColumnKind::Status => {
            let raw = segments.iter().filter_map(|s| s[0].as_str()).next().unwrap_or_default().to_owned();
            let (label, color) = option_label(&raw, column);
            if label.is_empty() { Cell::Text(String::new()) } else { Cell::Pills(vec![(label, color)]) }
        }
        ColumnKind::MultiSelect => {
            let pills = segments
                .iter()
                .filter_map(|s| s[0].as_str())
                .map(|raw| option_label(raw, column))
                .filter(|(label, _)| !label.is_empty())
                .collect::<Vec<_>>();
            Cell::Pills(pills)
        }
        ColumnKind::Date => {
            let mut date = String::new();
            for segment in &segments {
                for annotation in segment[1].as_array().into_iter().flatten() {
                    if annotation[0].as_str() == Some("d") {
                        date = properties::format_date(&annotation[1]);
                    }
                }
            }
            Cell::Date(date)
        }
        ColumnKind::CreatedTime => Cell::Date(properties::timestamp(&row.value["created_time"])),
        ColumnKind::LastEditedTime => Cell::Date(properties::timestamp(&row.value["last_edited_time"])),
        ColumnKind::Url => {
            let mut url = String::new();
            for segment in &segments {
                for annotation in segment[1].as_array().into_iter().flatten() {
                    if annotation[0].as_str() == Some("a") {
                        url = annotation[1].as_str().unwrap_or_default().to_owned();
                    }
                }
            }
            if url.is_empty() {
                Cell::Text(plain_text(&segments))
            } else {
                Cell::Url(url)
            }
        }
        ColumnKind::Number => Cell::Number(plain_text(&segments)),
        ColumnKind::Person => {
            let mut names = Vec::new();
            for segment in &segments {
                for annotation in segment[1].as_array().into_iter().flatten() {
                    if annotation[0].as_str() == Some("u")
                        && let Some(user_id) = annotation[1].as_str()
                    {
                        let name = records
                            .get("notion_user", user_id)
                            .and_then(|user| {
                                user.value["name"].as_str().map(str::to_owned)
                            })
                            .unwrap_or_else(|| "@member".to_owned());
                        names.push((name, "default".to_owned()));
                    }
                }
            }
            Cell::Pills(names)
        }
        _ => Cell::Text(plain_text(&segments)),
    }
}

fn option_label(raw: &str, column: &Column) -> (String, String) {
    for (id, color, value) in &column.options {
        if id == raw || value == raw {
            return (value.clone(), color.clone());
        }
    }
    (raw.to_owned(), "default".to_owned())
}

fn plain_text(segments: &[Value]) -> String {
    segments
        .iter()
        .filter_map(|segment| segment[0].as_str())
        .collect::<String>()
}

/// Preserve server query order unless local edits need optimistic placement.
pub fn sorted_rows(records: &RecordMap, state: &DbState, block_id: &str, view_id: &str) -> Vec<String> {
    let mut rows: Vec<_> = state.rows.iter().filter(|id| records.get("block", id).is_none_or(|r| r.value["alive"].as_bool() != Some(false))).cloned().collect();
    if !state.optimistic { return rows; }
    let Some(view) = records.get("collection_view", view_id) else { return rows };
    let Some(collection) = collection_id(records, block_id).and_then(|id| records.get("collection", &id)) else { return rows };
    let sorts = view.value["query2"]["sort"].as_array().cloned().unwrap_or_default();
    let base = view.value["page_sort"].as_array().cloned().unwrap_or_default();
    rows.sort_by(|a,b| {
        for sort in &sorts {
            let property = sort["property"].as_str().unwrap_or("title");
            let schema = &collection.value["schema"][property];
            let kind = schema["type"].as_str().unwrap_or("text");
            let key = |id: &str| -> String {
                let Some(r) = records.get("block", id) else { return String::new() };
                match kind {
                    "created_time" | "last_edited_time" => r.value[kind].as_u64().map(|n| format!("{n:020}")).unwrap_or_default(),
                    "date" => r.value["properties"][property].as_array().into_iter().flatten().flat_map(|segment| segment[1].as_array().into_iter().flatten()).find(|a| a[0] == "d").and_then(|a| a[1]["start_date"].as_str()).unwrap_or_default().to_owned(),
                    "checkbox" => if r.value["properties"][property][0][0] == "Yes" { "1".into() } else { "0".into() },
                    "status" if r.value["properties"][property].is_null() => schema["defaultOption"].as_str().unwrap_or_default().to_lowercase(),
                    _ => r.value["properties"][property].as_array().map(|v| plain_text(v)).unwrap_or_default().to_lowercase(),
                }
            };
            let ka = key(a); let kb = key(b);
            // Empty values always follow filled values, including descending views.
            let empty = ka.is_empty().cmp(&kb.is_empty());
            if !empty.is_eq() { return empty; }
            let mut order = if kind == "number" { ka.parse::<f64>().unwrap_or(0.0).total_cmp(&kb.parse::<f64>().unwrap_or(0.0)) }
                else if matches!(kind, "select" | "status") {
                    let rank = |k: &str| schema["options"].as_array().and_then(|opts| opts.iter().position(|o| o["value"].as_str().is_some_and(|v| v.to_lowercase() == k) || o["id"].as_str() == Some(k))).unwrap_or(usize::MAX);
                    rank(&ka).cmp(&rank(&kb))
                } else { ka.cmp(&kb) };
            if sort["direction"] == "descending" { order = order.reverse(); }
            if !order.is_eq() { return order; }
        }
        let rank = |id: &str| base.iter().position(|v| v.as_str() == Some(id)).unwrap_or(usize::MAX);
        rank(a).cmp(&rank(b))
    });
    rows
}

#[cfg(test)]
#[path = "db_tests.rs"]
mod tests;
