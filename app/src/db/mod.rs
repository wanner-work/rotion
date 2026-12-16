//! Database tables: saved server views with optimistic row edits.

pub mod view;
pub mod edit;
pub mod format;
pub mod interactions;
pub mod menu;
pub mod properties;
pub mod properties_scene;
pub mod resize;
pub mod results;
mod values;
pub mod chrome;
pub mod board;
pub mod gallery;
pub mod list;
pub mod calendar;
pub mod timeline;
pub mod chart;
pub mod feed;
pub mod map;
pub mod form;
pub mod other;
pub mod table_groups;
pub mod tabs;
pub mod views_scene;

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
    /// Notion number format for number properties (e.g. `number_with_commas`, `percent`,
    /// `swiss_franc`); empty for other kinds.
    pub number_format: String,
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
    Relation,
    Files,
    UniqueId,
    Formula,
    Other,
}

impl ColumnKind {
    /// Whether Notion aligns values of this kind to the trailing edge of a table cell.
    pub fn is_number(self) -> bool {
        matches!(self, ColumnKind::Number)
    }
}

/// A target page of a relation property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationValue {
    pub id: String,
    pub title: String,
}

/// A rendered cell value.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    /// Text property segments with Notion marks (bold, italic, links, colours, ...).
    RichText(Vec<notion_model::Segment>),
    Checkbox(bool),
    /// (label, color-name) pills.
    Pills(Vec<(String, String)>),
    Date(String),
    Url(String),
    Number(String),
    Files(Vec<format::FileValue>),
    Persons(Vec<String>),
    Relations(Vec<RelationValue>),
    UniqueId(String),
}

impl Cell {
    /// The plain text used for sorting and fallback rendering.
    pub fn sort_text(&self) -> String {
        match self {
            Cell::Text(s) | Cell::Number(s) | Cell::Date(s) | Cell::Url(s) | Cell::UniqueId(s) => s.clone(),
            Cell::RichText(segments) => segments.iter().map(|segment| segment.text.as_str()).collect(),
            Cell::Checkbox(checked) => if *checked { "1".into() } else { "0".into() },
            Cell::Pills(pills) => pills.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>().join(","),
            Cell::Files(files) => files.iter().map(|file| file.name.clone()).collect::<Vec<_>>().join(","),
            Cell::Persons(names) => names.join(", "),
            Cell::Relations(relations) => relations.iter().map(|relation| relation.title.clone()).collect::<Vec<_>>().join(", "),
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
    /// The view's groups when its query answered with a groups reducer (board columns,
    /// grouped tables, charts), in the server's order; empty for plain result lists.
    pub groups: Vec<DbGroup>,
    /// The last answer came from a groups reducer (`groups` is authoritative, even empty).
    pub grouped: bool,
    /// `compiled` was adjusted by the client (another calendar month, timeline range):
    /// refreshes re-send it instead of the view's initial load.
    pub custom_query: bool,
    /// Calendar: the month shown (year, month 1-12); None = the month of today.
    pub month: Option<(i32, u32)>,
    /// Timeline: the first day shown (days since 1970-01-01); None = around today.
    pub anchor_day: Option<i64>,
    /// Timeline: width of the horizontally scrolling axis, measured after layout.
    pub timeline_viewport: f32,
    /// Keys of groups the user collapsed (board columns, table groups).
    pub collapsed: Vec<String>,
    /// The view switcher's "N more…" menu is open.
    pub view_menu: bool,
}

/// One group of a grouped view (a board column, a table group, a chart bar).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DbGroup {
    /// The server's group key, e.g. `status:by_option-Done`, `select:High`, `select:uncategorized`.
    pub key: String,
    /// The group value as the server sent it: `{"type":"select","value":"High"}`.
    pub value: Value,
    pub visible: bool,
    /// Row ids in the group, in server order.
    pub rows: Vec<String>,
    pub has_more: bool,
    /// The group's aggregation (count for boards/charts), when the server sent one.
    pub count: Option<f64>,
    /// Per-property aggregations of the group (`{property: {type, value}}`), grouped tables.
    pub aggregations: Value,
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
        self.custom_query = false;
        self.groups.clear();
        self.grouped = false;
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

/// The columns of one view: the view's table_properties order and visibility, with the
/// title property first only when the stored list does not mention it (older records).
pub fn columns(records: &RecordMap, block_id: &str, view_id: &str) -> Vec<Column> {
    let Some(collection_id) = collection_id(records, block_id) else { return Vec::new() };
    let Some(collection) = records.get("collection", &collection_id) else { return Vec::new() };
    let schema = collection.value["schema"].as_object().cloned().unwrap_or_default();
    let view = records.get("collection_view", view_id);
    let stored = view
        .and_then(|view| view.value["format"]["table_properties"].as_array())
        .cloned();
    let title_id = schema
        .iter()
        .find(|(_, spec)| spec["type"].as_str() == Some("title"))
        .map(|(id, _)| id.clone());
    // A view without a stored column list shows every property, sorted by name like Notion.
    let properties = match stored {
        Some(properties) => properties,
        None => {
            let mut all: Vec<(&String, &Value)> =
                schema.iter().filter(|(_, spec)| spec["type"].as_str() != Some("title")).collect();
            all.sort_by_key(|(_, spec)| spec["name"].as_str().unwrap_or_default().to_lowercase());
            all.into_iter().map(|(id, _)| serde_json::json!({"property": id, "visible": true})).collect()
        }
    };
    let title_listed = title_id.as_ref().is_some_and(|title| {
        properties.iter().any(|property| property["property"].as_str() == Some(title.as_str()))
    });
    let width_of = |property: &Value, spec: &Value| {
        let fallback = if spec["type"].as_str() == Some("title") { 280.0 } else { 180.0 };
        property["width"].as_f64().unwrap_or(fallback).clamp(60.0, 2000.0) as f32
    };
    let mut columns = Vec::new();
    let mut seen = Vec::new();
    // Title columns always exist; only legacy views leave the title out of table_properties.
    if let Some(title) = title_id.as_ref().filter(|_| !title_listed)
        && let Some(spec) = schema.get(title)
    {
        columns.push(Column {
            id: title.clone(),
            name: spec["name"].as_str().unwrap_or("Name").to_owned(),
            kind: ColumnKind::Title,
            width: 280.0,
            options: Vec::new(),
            number_format: String::new(),
        });
        seen.push(title.clone());
    }
    for property in &properties {
        let Some(id) = property["property"].as_str() else { continue };
        let visible = property["visible"].as_bool().unwrap_or(true);
        if !visible || seen.iter().any(|seen| seen == id) {
            continue;
        }
        let Some(spec) = schema.get(id) else { continue };
        columns.push(column_of(id, spec, width_of(property, spec)));
        seen.push(id.to_owned());
    }
    columns
}

/// The database icon of a collection_view / collection_view_page block: the block's own
/// page icon or the collection's icon.
pub fn collection_icon(records: &RecordMap, block_id: &str) -> Option<String> {
    let block = records.get("block", block_id)?;
    let own = block.value["format"]["page_icon"].as_str().filter(|icon| !icon.is_empty());
    own.map(str::to_owned).or_else(|| {
        collection_id(records, block_id)
            .and_then(|id| records.get("collection", &id))
            .and_then(|collection| notion_model::Collection(collection).icon().map(str::to_owned))
    })
}

/// A column for one schema property.
pub fn column_of(id: &str, spec: &Value, width: f32) -> Column {
    let kind = match spec["type"].as_str().unwrap_or_default() {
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
    Column {
        id: id.to_owned(),
        name: spec["name"].as_str().unwrap_or_default().to_owned(),
        kind,
        width,
        options,
        number_format: spec["number_format"].as_str().unwrap_or("number").to_owned(),
    }
}

/// The kind of a database view (`collection_view.type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    Table,
    Board,
    Gallery,
    List,
    Calendar,
    Timeline,
    Chart,
    Feed,
    Map,
    Form,
    Dashboard,
    Other,
}

impl ViewKind {
    pub fn from_type(kind: &str) -> Self {
        match kind {
            "table" => Self::Table,
            "board" => Self::Board,
            "gallery" => Self::Gallery,
            "list" => Self::List,
            "calendar" => Self::Calendar,
            "timeline" => Self::Timeline,
            "chart" => Self::Chart,
            "feed" => Self::Feed,
            "map" => Self::Map,
            "form_editor" | "form" => Self::Form,
            "dashboard" => Self::Dashboard,
            _ => Self::Other,
        }
    }

    /// Notion's default name of an unnamed view of this kind.
    pub fn label(self) -> &'static str {
        match self {
            Self::Table | Self::Other => "Table",
            Self::Board => "Board",
            Self::Gallery => "Gallery",
            Self::List => "List",
            Self::Calendar => "Calendar",
            Self::Timeline => "Timeline",
            Self::Chart => "Chart",
            Self::Feed => "Feed",
            Self::Map => "Map",
            Self::Form => "Form",
            Self::Dashboard => "Dashboard",
        }
    }

    /// The view tab icon.
    pub fn icon(self) -> &'static rune::Icon {
        use notion_ui::icons;
        match self {
            Self::Table | Self::Other => &icons::TABLE,
            Self::Board => &icons::SQUARE_KANBAN,
            Self::Gallery => &icons::LAYOUT_GRID,
            Self::List => &icons::LIST,
            Self::Calendar => &icons::CALENDAR,
            Self::Timeline => &icons::CHART_GANTT,
            Self::Chart => &icons::CHART_COLUMN,
            Self::Feed => &icons::NEWSPAPER,
            Self::Map => &icons::MAP,
            Self::Form => &icons::CLIPBOARD_PEN,
            Self::Dashboard => &icons::LAYOUT_DASHBOARD,
        }
    }
}

/// The kind of a view record (Table when it is not loaded).
pub fn view_kind(records: &RecordMap, view_id: &str) -> ViewKind {
    records
        .get("collection_view", view_id)
        .and_then(|view| view.value["type"].as_str().map(ViewKind::from_type))
        .unwrap_or(ViewKind::Table)
}

/// The view's name; unnamed views show their kind like in Notion ("Chart", "Feed").
pub fn view_name(records: &RecordMap, view_id: &str) -> String {
    let Some(record) = records.get("collection_view", view_id) else { return "Table".to_owned() };
    // View names are plain strings (older records: rich-text arrays).
    let name = &record.value["name"];
    let name = name.as_str().map(str::to_owned).unwrap_or_else(|| {
        name.as_array()
            .map(|segments| segments.iter().filter_map(|segment| segment[0].as_str()).collect::<String>())
            .unwrap_or_default()
    });
    if name.is_empty() { view_kind(records, view_id).label().to_owned() } else { name }
}

/// The view's format object (`collection_view.format`).
pub fn view_format(records: &RecordMap, view_id: &str) -> Value {
    records.get("collection_view", view_id).map(|view| view.value["format"].clone()).unwrap_or(Value::Null)
}

/// The collection schema of a database block.
pub fn schema(records: &RecordMap, block_id: &str) -> serde_json::Map<String, Value> {
    collection_id(records, block_id)
        .and_then(|id| records.get("collection", &id))
        .and_then(|collection| collection.value["schema"].as_object().cloned())
        .unwrap_or_default()
}

/// The visible properties a non-table view shows on its cards/rows, in the view's order:
/// `format[key]` (`board_properties`, `gallery_properties`, `list_properties`,
/// `calendar_properties`, `timeline_properties`, `feed_properties`). The title is left out
/// (every view draws it itself); properties missing from the list stay hidden like in Notion.
pub fn view_properties(records: &RecordMap, block_id: &str, view_id: &str, key: &str) -> Vec<Column> {
    let schema = schema(records, block_id);
    let format = view_format(records, view_id);
    format[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|property| property["visible"].as_bool().unwrap_or(false))
        .filter_map(|property| {
            let id = property["property"].as_str()?;
            let spec = schema.get(id)?;
            (spec["type"].as_str() != Some("title")).then(|| column_of(id, spec, 0.0))
        })
        .collect()
}

/// The column of one schema property (by id), e.g. a board's group-by property.
pub fn property_column(records: &RecordMap, block_id: &str, property: &str) -> Option<Column> {
    let schema = schema(records, block_id);
    schema.get(property).map(|spec| column_of(property, spec, 0.0))
}

/// The server's key for a group value (see `results::parse`): `status:by_option-Done`,
/// `select:High`, `select:uncategorized`, `checkbox:true`.
pub fn group_key(value: &Value) -> String {
    let kind = value["type"].as_str().unwrap_or_default();
    match &value["value"] {
        Value::Null => format!("{kind}:uncategorized"),
        Value::String(text) => format!("{kind}:{text}"),
        Value::Bool(flag) => format!("{kind}:{flag}"),
        Value::Number(number) => format!("{kind}:{number}"),
        Value::Object(inner) => {
            let inner_kind = inner.get("type").and_then(Value::as_str).unwrap_or_default();
            let detail = inner
                .get("option")
                .or_else(|| inner.get("value"))
                .map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()))
                .unwrap_or_default();
            if detail.is_empty() { format!("{kind}:{inner_kind}") } else { format!("{kind}:{inner_kind}-{detail}") }
        }
        other => format!("{kind}:{other}"),
    }
}

/// A group's label and Notion colour name for its header pill: the option's name and
/// colour for select/status, "Checked"/"Unchecked", a person's name, "No <property>" for
/// the empty group.
pub fn group_label(records: &RecordMap, block_id: &str, property: &str, value: &Value) -> (String, String) {
    let column = property_column(records, block_id, property);
    let name = column.as_ref().map(|c| c.name.clone()).unwrap_or_default();
    let raw = match &value["value"] {
        Value::Null => return (format!("No {name}"), "default".to_owned()),
        Value::Object(inner) => inner
            .get("option")
            .or_else(|| inner.get("value"))
            .cloned()
            .unwrap_or(Value::Null),
        other => other.clone(),
    };
    let kind = value["type"].as_str().unwrap_or_default();
    match (kind, &raw) {
        ("checkbox", Value::Bool(true)) => ("Checked".to_owned(), "default".to_owned()),
        ("checkbox", Value::Bool(false)) => ("Unchecked".to_owned(), "default".to_owned()),
        ("checkbox", Value::String(s)) => (if s == "true" || s == "Yes" { "Checked" } else { "Unchecked" }.to_owned(), "default".to_owned()),
        ("person" | "created_by" | "last_edited_by", Value::String(user)) => (
            records.get("notion_user", user).and_then(|u| u.value["name"].as_str().map(str::to_owned)).unwrap_or_else(|| "Unknown".to_owned()),
            "default".to_owned(),
        ),
        (_, Value::String(text)) => match column {
            Some(column) => option_label(text, &column),
            None => (text.clone(), "default".to_owned()),
        },
        (_, Value::Null) => (format!("No {name}"), "default".to_owned()),
        (_, other) => (other.to_string(), "default".to_owned()),
    }
}

static TODAY_OVERRIDE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// Today in the user's timezone (scenes pin it with `set_today` for stable snapshots).
pub fn today() -> chrono::NaiveDate {
    let pinned = TODAY_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
    if pinned != i64::MIN {
        return day_date(pinned);
    }
    let zone = properties::TIMEZONE.get().copied().unwrap_or(chrono_tz::UTC);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&zone).date_naive()
}

/// Pin `today()` (headless scenes and tests).
pub fn set_today(date: chrono::NaiveDate) {
    TODAY_OVERRIDE.store(date_day(date), std::sync::atomic::Ordering::Relaxed);
}

/// Whether scenes or tests pinned today's date.
pub(super) fn is_today_pinned() -> bool {
    TODAY_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) != i64::MIN
}

/// Days since 1970-01-01.
pub fn date_day(date: chrono::NaiveDate) -> i64 {
    date.signed_duration_since(chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()).num_days()
}

/// The date `days` after 1970-01-01.
pub fn day_date(days: i64) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap() + chrono::Duration::days(days)
}

/// A row's date property as (start, end) dates; end is None for single days.
pub fn row_dates(records: &RecordMap, row_id: &str, property: &str) -> Option<(chrono::NaiveDate, Option<chrono::NaiveDate>)> {
    let row = records.get("block", row_id)?;
    let kind = schema_type(records, row, property);
    if matches!(kind.as_deref(), Some("created_time" | "last_edited_time")) {
        let ms = row.value[kind.as_deref().unwrap()].as_i64()?;
        let zone = properties::TIMEZONE.get().copied().unwrap_or(chrono_tz::UTC);
        let date = chrono::DateTime::from_timestamp_millis(ms)?.with_timezone(&zone).date_naive();
        return Some((date, None));
    }
    let annotation = row.value["properties"][property]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|segment| segment[1].as_array().cloned().unwrap_or_default())
        .find(|annotation| annotation[0] == "d")?;
    let parse = |key: &str| annotation[1][key].as_str().and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let start = parse("start_date")?;
    let end = parse("end_date").filter(|end| *end > start);
    Some((start, end))
}

fn schema_type(records: &RecordMap, row: &notion_model::Record, property: &str) -> Option<String> {
    let collection = row.value["parent_id"].as_str()?;
    records.get("collection", collection)?.value["schema"][property]["type"].as_str().map(str::to_owned)
}

/// A row page's cover (`format.page_cover`): an absolute URL or a Notion path like
/// `/images/page-cover/gradients_2.png`.
pub fn row_cover(records: &RecordMap, row_id: &str) -> Option<String> {
    records
        .get("block", row_id)
        .and_then(|row| row.value["format"]["page_cover"].as_str())
        .filter(|cover| !cover.is_empty())
        .map(str::to_owned)
}

/// A row's title (plain text).
pub fn row_title(records: &RecordMap, row_id: &str) -> String {
    records.get("block", row_id).map(|row| {
        row.value["properties"]["title"].as_array().map(|segments| plain_text(segments)).unwrap_or_default()
    }).unwrap_or_default()
}

/// One row's cell for a column.
pub fn cell(records: &RecordMap, row_id: &str, column: &Column) -> Cell {
    let Some(row) = records.get("block", row_id) else { return Cell::Text(String::new()) };
    let raw_value = &row.value["properties"][&column.id];
    if let Some(spec) = row_property_spec(records, row, &column.id) {
        match spec["type"].as_str() {
            Some("relation" | "formula" | "rollup") => return values::computed_cell(records, row_id, &column.id, spec),
            _ => {}
        }
    }
    let segments = raw_value.as_array().cloned().unwrap_or_default();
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
                // Notion stores several options as one comma-separated value ("Bug,Backend").
                .flat_map(|raw| raw.split(','))
                .map(|raw| option_label(raw.trim(), column))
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
        ColumnKind::Number => Cell::Number(format::format_number(&plain_text(&segments), &column.number_format)),
        ColumnKind::Person => Cell::Persons(person_names(records, &segments)),
        ColumnKind::Relation => Cell::Relations(relation_values(records, &segments)),
        ColumnKind::Files => Cell::Files(format::parse_files(raw_value)),
        ColumnKind::UniqueId => Cell::UniqueId(plain_text(&segments)),
        ColumnKind::Text => text_cell(&segments),
        ColumnKind::Formula => Cell::Text(computed_text(records, row_id, &column.id)),
        _ => Cell::Text(plain_text(&segments)),
    }
}

fn row_property_spec<'a>(records: &'a RecordMap, row: &notion_model::Record, property: &str) -> Option<&'a Value> {
    let collection = row.value["parent_id"].as_str()?;
    records.get("collection", collection)?.value["schema"].get(property)
}


/// Rich text when the Notion segments carry formatting, plain text otherwise.
fn text_cell(segments: &[Value]) -> Cell {
    let parsed = notion_model::parse_segments(&Value::Array(segments.to_vec()));
    let formatted = parsed.iter().any(|segment| {
        segment.marks.iter().any(|mark| {
            use notion_model::Mark;
            match mark {
                Mark::Bold | Mark::Italic | Mark::Underline | Mark::Strikethrough | Mark::Code | Mark::Link(_) => true,
                Mark::Color(color) => color != "default",
                _ => false,
            }
        })
    });
    if formatted {
        Cell::RichText(parsed)
    } else {
        Cell::Text(plain_text(segments))
    }
}

/// Resolve the users mentioned in a person property value.
pub(super) fn person_names(records: &RecordMap, segments: &[Value]) -> Vec<String> {
    let mut names = Vec::new();
    for segment in segments {
        for annotation in segment[1].as_array().into_iter().flatten() {
            if annotation[0].as_str() == Some("u")
                && let Some(user_id) = annotation[1].as_str()
            {
                names.push(
                    properties::user_name(records, user_id).unwrap_or_else(|| "@member".to_owned()),
                );
            }
        }
    }
    names
}

/// Resolve the target pages mentioned in a relation property value.
pub(super) fn relation_values(records: &RecordMap, segments: &[Value]) -> Vec<RelationValue> {
    let mut relations = Vec::new();
    for segment in segments {
        for annotation in segment[1].as_array().into_iter().flatten() {
            if annotation[0].as_str() == Some("p")
                && let Some(id) = annotation[1].as_str()
                && records.get("block", id).is_some()
            {
                relations.push(RelationValue { id: id.to_owned(), title: records.display_title(id) });
            }
        }
    }
    relations
}


/// The pages linked by a relation property: (page id, title), skipping missing records.
pub(crate) fn relation_pages(records: &RecordMap, row_id: &str, property: &str) -> Vec<(String, String)> {
    let Some(row) = records.get("block", row_id) else { return Vec::new() };
    let Some(segments) = row.value["properties"][property].as_array() else { return Vec::new() };
    let mut pages: Vec<(String, String)> = Vec::new();
    for segment in segments {
        for annotation in segment[1].as_array().into_iter().flatten() {
            if annotation[0].as_str() != Some("p") {
                continue;
            }
            let Some(id) = annotation[1].as_str() else { continue };
            if records.get("block", id).is_none() || pages.iter().any(|(seen, _)| seen == id) {
                continue;
            }
            pages.push((id.to_owned(), records.display_title(id)));
        }
    }
    pages
}

/// The people of a person property: (user id, name), keeping user ids for avatars.
pub(crate) fn person_users(records: &RecordMap, row_id: &str, property: &str) -> Vec<(String, String)> {
    let Some(row) = records.get("block", row_id) else { return Vec::new() };
    let Some(segments) = row.value["properties"][property].as_array() else { return Vec::new() };
    let mut users: Vec<(String, String)> = Vec::new();
    for segment in segments {
        for annotation in segment[1].as_array().into_iter().flatten() {
            if annotation[0].as_str() != Some("u") {
                continue;
            }
            let Some(id) = annotation[1].as_str() else { continue };
            if users.iter().any(|(seen, _)| seen == id) {
                continue;
            }
            let name = records
                .get("notion_user", id)
                .and_then(|user| {
                    user.value["name"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .or_else(|| {
                            let full = [
                                user.value["given_name"].as_str().unwrap_or_default(),
                                user.value["family_name"].as_str().unwrap_or_default(),
                            ]
                            .into_iter()
                            .filter(|part| !part.is_empty())
                            .collect::<Vec<_>>()
                            .join(" ");
                            (!full.is_empty()).then_some(full)
                        })
                })
                .unwrap_or_else(|| "@member".to_owned());
            users.push((id.to_owned(), name));
        }
    }
    users
}

fn computed_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(if *flag { "Yes".into() } else { "No".into() }),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(computed_value).filter(|text| !text.is_empty()).collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        Value::Object(map) => {
            if let Some(value) = map.get("value").and_then(computed_value) {
                return Some(value);
            }
            if let Some(name) = map.get("name").and_then(computed_value) {
                return Some(name);
            }
            let text = properties::format_date(value);
            (!text.is_empty()).then_some(text)
        }
        Value::Null => None,
    }
}

/// Notion's stored result of a formula/rollup property: plain text or the
/// computed annotation (formula "f", rollup "r").
pub(crate) fn computed_text(records: &RecordMap, row_id: &str, property: &str) -> String {
    let Some(row) = records.get("block", row_id) else { return String::new() };
    let Some(segments) = row.value["properties"][property].as_array() else { return String::new() };
    let mut out = String::new();
    for segment in segments {
        let text = segment[0].as_str().unwrap_or_default();
        let placeholder = text.is_empty() || text == "‣";
        if !placeholder {
            out.push_str(text);
            continue;
        }
        for annotation in segment[1].as_array().into_iter().flatten() {
            match annotation[0].as_str() {
                Some("f" | "r") => {
                    if let Some(value) = computed_value(&annotation[1]) {
                        out.push_str(&value);
                    }
                }
                Some("d") => out.push_str(&properties::format_date(&annotation[1])),
                Some("p") => {
                    if let Some(id) = annotation[1].as_str() {
                        out.push_str(&records.display_title(id));
                    }
                }
                Some("u") => {
                    if let Some(id) = annotation[1].as_str() {
                        out.push_str(
                            &person_users(records, row_id, property)
                                .into_iter()
                                .find(|(user, _)| user == id)
                                .map(|(_, name)| name)
                                .unwrap_or_default(),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    out.trim().to_owned()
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
