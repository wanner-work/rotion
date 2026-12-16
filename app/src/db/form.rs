//! Form view (form_editor): a read-only preview of the form's questions, one per property.

use super::chrome::{self, ViewCtx};
use super::{Column, ColumnKind};
use crate::state::AppState;
use notion_ui::{TextStyles as T, icons};
use rune::{El, TextStyle, col, row, text, tok::Family};
use serde_json::Value;

/// Notion's form column: one centred stack of question cards.
const COLUMN_W: f32 = 600.0;
/// Vertical gap between question cards.
const CARD_GAP: f32 = 24.0;
/// Inner padding of a question card.
const CARD_PAD: f32 = 16.0;

/// The form title is larger than the page chrome titles, like Notion's form header.
const FORM_TITLE: TextStyle = TextStyle::new(28.0, 700.0)
    .family(Family::Named("Inter"))
    .lh(36.0)
    .tracking(-0.04);
/// A question's property name.
const QUESTION_TITLE: TextStyle = TextStyle::new(14.0, 600.0)
    .family(Family::Named("Inter"))
    .lh(20.0)
    .tracking(-0.04);

/// One question of the form: a property and whether it must be answered.
struct Question {
    column: Column,
    required: bool,
}

/// The form view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let format = ctx.format(s);
    let block = form_block(s, ctx, &format);
    let title = form_title(s, ctx, &format, block);
    let description = form_description(&format, block);
    let questions = questions(s, ctx, &format, block);

    let header = col()
        .w_full()
        .gap(8.0)
        .child(
            row()
                .key(ctx.key("form-note-row"))
                .gap(6.0)
                .center_y()
                .child(icons::ic(&icons::INFO, 13.0, pal.text_faint))
                .child(
                    text("Responses are collected in Notion")
                        .key(ctx.key("form-note"))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted),
                ),
        )
        .child(
            text(title)
                .key(ctx.key("form-title"))
                .font(FORM_TITLE)
                .color(pal.text)
                .wrap(),
        )
        .children(description.map(|description| {
            text(description)
                .key(ctx.key("form-description"))
                .font(T::CHROME)
                .color(pal.text_muted)
                .wrap()
        }));

    let column = col()
        .key(ctx.key("form-column"))
        .w_full()
        .max_w(COLUMN_W)
        .gap(CARD_GAP)
        .child(header)
        .children(questions.iter().map(|question| question_card(ctx, question)));

    let content = col().w_full().items_center().padding(24.0).child(column);

    chrome::body(
        ctx,
        chrome::frame(ctx.key("form-frame"), pal).w_full().child(content),
        false,
    )
}

/// One question in a white card: its property name, optional hint and the type's
/// placeholder control. The preview is read-only; answers are submitted in Notion.
fn question_card(ctx: &ViewCtx, question: &Question) -> El {
    let pal = ctx.pal;
    let column = &question.column;
    let title = row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            text(column.name.clone())
                .key(ctx.key(format!("form-q-title-{}", column.id)))
                .font(QUESTION_TITLE)
                .color(pal.text)
                .truncate(),
        )
        .children(question.required.then(|| {
            text("*")
                .key(ctx.key(format!("form-q-required-{}", column.id)))
                .font(QUESTION_TITLE)
                .color(pal.danger)
        }));

    let hint = (column.kind == ColumnKind::MultiSelect).then(|| {
        text("(Respondents can select as many as they like)")
            .key(ctx.key(format!("form-q-hint-{}", column.id)))
            .font(T::CHROME)
            .color(pal.text_muted)
            .wrap()
    });

    chrome::card(ctx.key(format!("form-q-{}", column.id)), pal)
        .w_full()
        .padding(CARD_PAD)
        .gap(10.0)
        .child(title)
        .children(hint)
        .child(control(ctx, column))
}

/// The placeholder control matching the property's type.
fn control(ctx: &ViewCtx, column: &Column) -> El {
    let pal = ctx.pal;
    match column.kind {
        ColumnKind::Checkbox => row()
            .key(ctx.key(format!("form-q-control-{}", column.id)))
            .w_full()
            .min_h(24.0)
            .gap(8.0)
            .center_y()
            .child(notion_ui::widgets::checkbox(pal, false, 16.0))
            .child(
                text("Checkbox label (optional)")
                    .key(ctx.key(format!("form-q-checkbox-{}", column.id)))
                    .font(T::CHROME)
                    .color(pal.text_faint)
                    .truncate(),
            ),
        ColumnKind::Select | ColumnKind::Status | ColumnKind::Person | ColumnKind::MultiSelect => {
            input_box(ctx, column, "Respondent's answer", Some(icons::ic(&icons::CHEVRONS_UP_DOWN, 14.0, pal.text_faint)))
        }
        ColumnKind::Date | ColumnKind::CreatedTime | ColumnKind::LastEditedTime => {
            input_box(ctx, column, "Pick a date", Some(icons::ic(&icons::CALENDAR, 14.0, pal.text_faint)))
        }
        ColumnKind::Title
        | ColumnKind::Text
        | ColumnKind::Number
        | ColumnKind::Url
        | ColumnKind::Relation
        | ColumnKind::Files
        | ColumnKind::UniqueId
        | ColumnKind::Formula
        | ColumnKind::Other => input_box(ctx, column, "Respondent's answer", None),
    }
}

/// A non-interactive input placeholder: hairline box, faint placeholder text and an
/// optional trailing glyph (select chevrons, date calendar).
fn input_box(ctx: &ViewCtx, column: &Column, placeholder: &str, trailing: Option<El>) -> El {
    let pal = ctx.pal;
    row()
        .key(ctx.key(format!("form-q-control-{}", column.id)))
        .w_full()
        .h(36.0)
        .px(11.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(pal.bg)
        .border(1.0, pal.border_strong)
        .child(
            text(placeholder.to_owned())
                .font(T::CHROME)
                .color(pal.text_faint)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .children(trailing)
}

/// The form block record's value, when its pointer resolves.
fn form_block<'a>(s: &'a AppState, ctx: &ViewCtx, format: &'a Value) -> Option<&'a Value> {
    let id = pointer_id(format, "form_block_pointer")
        .or_else(|| {
            let collection = super::collection_id(&s.records, ctx.block_id)?;
            let collection = s.records.get("collection", &collection)?;
            pointer_id(&collection.value["format"], "form_block_pointer")
        })?;
    s.records.get("block", id).map(|record| &record.value)
}

fn pointer_id<'a>(source: &'a Value, key: &str) -> Option<&'a str> {
    let pointer = &source[key];
    pointer["id"].as_str().or_else(|| pointer.as_str())
}

/// The form's title from the form block or view format, else the database name.
fn form_title(s: &AppState, ctx: &ViewCtx, format: &Value, block: Option<&Value>) -> String {
    let explicit = block
        .and_then(|block| {
            first_text(&block["format"], &["form_title", "title", "form_name"])
                .or_else(|| first_text(&block["properties"], &["title", "form_title"]))
        })
        .or_else(|| first_text(format, &["form_title", "title", "form_name"]));
    if let Some(title) = explicit {
        return title;
    }
    super::collection_id(&s.records, ctx.block_id)
        .and_then(|id| s.records.get("collection", &id))
        .map(|collection| plain_text(&collection.value["name"]))
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| super::view_name(&s.records, ctx.view_id))
}

/// The optional description under the form title.
fn form_description(format: &Value, block: Option<&Value>) -> Option<String> {
    block
        .and_then(|block| {
            first_text(&block["format"], &["form_description", "description"])
                .or_else(|| first_text(&block["properties"], &["description", "form_description"]))
        })
        .or_else(|| first_text(format, &["form_description", "description"]))
}

/// The form's questions in display order: the explicit form block list when the format
/// carries one, else every schema property with the title first.
fn questions(s: &AppState, ctx: &ViewCtx, format: &Value, block: Option<&Value>) -> Vec<Question> {
    let schema = super::schema(&s.records, ctx.block_id);
    let explicit = block
        .and_then(|block| question_list(&block["format"], &schema))
        .or_else(|| question_list(format, &schema));
    let required_ids = required_ids(format, block);

    match explicit {
        Some(list) => list
            .into_iter()
            .filter_map(|(id, required)| {
                let spec = schema.get(&id)?;
                let required = required.unwrap_or(false) || required_ids.iter().any(|r| r == &id);
                Some(Question { column: super::column_of(&id, spec, 0.0), required })
            })
            .collect(),
        None => {
            let mut ordered: Vec<(&String, &Value)> = Vec::with_capacity(schema.len());
            if let Some(title) = schema.iter().find(|(_, spec)| spec["type"].as_str() == Some("title")) {
                ordered.push(title);
            }
            // Values Notion computes itself cannot be asked for in a form.
            const COMPUTED: [&str; 9] = ["title", "created_time", "last_edited_time", "created_by", "last_edited_by", "formula", "rollup", "auto_increment_id", "button"];
            ordered.extend(schema.iter().filter(|(_, spec)| !COMPUTED.contains(&spec["type"].as_str().unwrap_or_default())));
            ordered
                .into_iter()
                .map(|(id, spec)| Question {
                    column: super::column_of(id, spec, 0.0),
                    required: required_ids.iter().any(|r| r == id),
                })
                .collect()
        }
    }
}

/// Properties named by a form format's question list. Entries are property ids or
/// config objects (`{"property": "title", "required": true}`); a map keyed by property
/// id works too. Hidden entries are dropped.
fn question_list(source: &Value, schema: &serde_json::Map<String, Value>) -> Option<Vec<(String, Option<bool>)>> {
    const KEYS: &[&str] = &[
        "form_properties",
        "form_questions",
        "questions",
        "fields",
        "form_fields",
        "form_blocks",
        "properties",
    ];
    for key in KEYS {
        let entries = match &source[*key] {
            Value::Array(items) => parse_question_items(items, schema),
            Value::Object(map) => parse_question_map(map, schema),
            _ => Vec::new(),
        };
        if !entries.is_empty() {
            return Some(entries);
        }
    }
    None
}

fn parse_question_items(items: &[Value], schema: &serde_json::Map<String, Value>) -> Vec<(String, Option<bool>)> {
    items
        .iter()
        .filter_map(|item| match item {
            Value::String(id) => schema.contains_key(id).then(|| (id.clone(), None)),
            Value::Object(object) => {
                let id = ["property", "property_id", "propertyId", "id"]
                    .iter()
                    .find_map(|key| object.get(*key).and_then(id_text))
                    .filter(|id| schema.contains_key(*id))?;
                if object.get("visible").and_then(Value::as_bool) == Some(false)
                    || object.get("hidden").and_then(Value::as_bool) == Some(true)
                {
                    return None;
                }
                Some((id.to_owned(), required_of(object)))
            }
            _ => None,
        })
        .collect()
}

fn parse_question_map(map: &serde_json::Map<String, Value>, schema: &serde_json::Map<String, Value>) -> Vec<(String, Option<bool>)> {
    map.iter()
        .filter_map(|(id, value)| {
            if !schema.contains_key(id) {
                return None;
            }
            match value {
                Value::Bool(required) => Some((id.clone(), Some(*required))),
                Value::Object(object) => {
                    if object.get("visible").and_then(Value::as_bool) == Some(false)
                        || object.get("hidden").and_then(Value::as_bool) == Some(true)
                    {
                        return None;
                    }
                    let config = object.is_empty()
                        || ["required", "is_required", "isRequired", "visible", "hidden"]
                            .iter()
                            .any(|key| object.contains_key(*key));
                    config.then(|| (id.clone(), required_of(object)))
                }
                _ => None,
            }
        })
        .collect()
}

/// Property ids the format marks as required, either as a list or a property map.
fn required_ids(format: &Value, block: Option<&Value>) -> Vec<String> {
    let mut sources: Vec<&Value> = vec![format];
    if let Some(block) = block {
        sources.push(&block["format"]);
        sources.push(block);
    }
    const KEYS: &[&str] = &[
        "required_properties",
        "required_fields",
        "form_required",
        "required_property_ids",
        "required",
    ];
    let mut ids = Vec::new();
    for source in sources {
        for key in KEYS {
            match &source[*key] {
                Value::Array(items) => {
                    for item in items {
                        if let Some(id) = id_text(item)
                            .or_else(|| item["property"].as_str())
                            .or_else(|| item["property_id"].as_str())
                        {
                            ids.push(id.to_owned());
                        }
                    }
                }
                Value::Object(map) => {
                    for (id, value) in map {
                        let required = value.as_bool().unwrap_or(false)
                            || value["required"].as_bool().unwrap_or(false);
                        if required {
                            ids.push(id.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    ids
}

fn required_of(object: &serde_json::Map<String, Value>) -> Option<bool> {
    for key in ["required", "is_required", "isRequired"] {
        match object.get(key) {
            Some(Value::Bool(value)) => return Some(*value),
            Some(Value::String(value)) => return Some(matches!(value.as_str(), "true" | "yes" | "required")),
            Some(Value::Object(inner)) => {
                if let Some(value) = inner.get("value").and_then(Value::as_bool) {
                    return Some(value);
                }
            }
            _ => {}
        }
    }
    object.get("config").and_then(Value::as_object).and_then(required_of)
}

/// A property id that may be a plain string or a pointer object.
fn id_text(value: &Value) -> Option<&str> {
    value.as_str().or_else(|| value["id"].as_str())
}

fn first_text(source: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        let text = plain_text(&source[*key]);
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    })
}

/// Plain text of a string, Notion rich-text array or text object.
fn plain_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(segments) => segments.iter().map(segment_text).collect(),
        Value::Object(map) => map
            .get("content")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| map.get("text").map(plain_text))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn segment_text(segment: &Value) -> String {
    match segment {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.first().map(plain_text).unwrap_or_default(),
        Value::Object(map) => map
            .get("text")
            .map(plain_text)
            .or_else(|| map.get("content").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::state::AppState;
    use serde_json::json;

    fn runtime(inline: bool) -> rune::Runtime<AppState> {
        let mut state = AppState::default();
        crate::db::views_scene::install(&mut state, "form", inline);
        let mut rt = rune::Runtime::new(state, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn text_of(rt: &rune::Runtime<AppState>, key: &str) -> String {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .and_then(|element| element.text)
            .unwrap_or_default()
    }

    #[test]
    fn renders_the_database_as_form_with_schema_questions() {
        let rt = runtime(false);
        assert_eq!(text_of(&rt, "form-title"), "Project Tracker");
        assert_eq!(text_of(&rt, "form-note"), "Responses are collected in Notion");
        assert!(rt.find("form-frame").is_some());
        assert!(rt.find("form-description").is_none());

        // Fallback order: title first, then the schema's properties.
        let expected = ["title", "[u}q", "chk~", "due~", "est~", "fByS", "f[]]", "fil~", "tags", "txt~", "url~", "v@LW"];
        let mut last_y = f32::MIN;
        for id in expected {
            let card = rt.find(&format!("form-q-{id}")).unwrap_or_else(|| panic!("missing card {id}"));
            assert!(card.1 > last_y, "cards stack in question order ({id})");
            last_y = card.1;
            assert!(rt.find(&format!("form-q-title-{id}")).is_some(), "question title {id}");
            assert!(rt.find(&format!("form-q-control-{id}")).is_some(), "control {id}");
        }
        assert_eq!(text_of(&rt, "form-q-title-title"), "Name");
        assert!(rt.find("form-q-required-title").is_none());

        // The column is a centred 600 pt stack inside the frame.
        let column = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("form-column")).unwrap().rect;
        assert!((column[2] - 600.0).abs() < 1.0, "column width {}", column[2]);
        let frame = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("form-frame")).unwrap().rect;
        let left = column[0] - frame[0];
        let right = (frame[0] + frame[2]) - (column[0] + column[2]);
        assert!((left - right).abs() < 1.0, "column centred inside the frame ({left} vs {right})");
    }

    #[test]
    fn controls_show_type_specific_placeholders() {
        let rt = runtime(false);
        let elements = rt.elements();
        let has_text = |needle: &str| elements.iter().any(|element| element.text.as_deref() == Some(needle));
        assert!(has_text("Respondent's answer"));
        assert!(has_text("Pick a date"));
        assert!(has_text("Checkbox label (optional)"));
        assert_eq!(
            text_of(&rt, "form-q-hint-tags"),
            "(Respondents can select as many as they like)"
        );
        assert!(rt.find("form-q-hint-title").is_none());
        // Checklist properties render a checkbox, dates a date box.
        assert!(rt.find("form-q-checkbox-chk~").is_some());
    }

    #[test]
    fn explicit_form_block_controls_questions_title_description_and_required() {
        let mut state = AppState::default();
        crate::db::views_scene::install(&mut state, "form", false);
        let form_id = "437bcd69-1b7f-805e-a4b3-c47ae14c0723";
        state.merge_records(&json!({
            "recordMap": {"block": {form_id: {"value": {"value": {
                "id": form_id, "type": "form", "version": 1, "alive": true,
                "format": {
                    "form_title": "Project intake",
                    "form_description": "Tell us what you are working on.",
                    "form_properties": [
                        {"property": "f[]]", "required": true},
                        {"property": "title"},
                        {"property": "chk~", "required": true}
                    ]
                }
            }}}}}
        }));
        let mut rt = rune::Runtime::new(state, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(text_of(&rt, "form-title"), "Project intake");
        assert_eq!(text_of(&rt, "form-description"), "Tell us what you are working on.");
        assert!(rt.find("form-q-f[]]").is_some());
        assert!(rt.find("form-q-title").is_some());
        assert!(rt.find("form-q-chk~").is_some());
        assert!(rt.find("form-q-due~").is_none(), "unlisted properties stay off the form");
        assert!(rt.find("form-q-required-f[]]").is_some());
        assert!(rt.find("form-q-required-title").is_none());
        assert!(rt.find("form-q-required-chk~").is_some());
    }

    #[test]
    fn inline_form_is_centred_and_uses_the_block_key_prefix() {
        let rt = runtime(true);
        assert!(rt.find("db-pt:form-frame").is_some());
        assert!(rt.find("db-pt:form-title").is_some());
        assert!(rt.find("db-pt:form-q-title").is_some());
        let column = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("db-pt:form-column"))
            .unwrap()
            .rect;
        assert!((column[2] - 600.0).abs() < 1.0, "inline column width {}", column[2]);
    }
}
