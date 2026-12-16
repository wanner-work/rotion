//! Flatten the visible document and render its mounted rows.
mod blocks;
mod attachment_view;
mod code_view;
mod containers;
pub(crate) mod columns_view;
mod equation;
pub(crate) mod find;
mod gutter_view;
mod icon_view;
pub(crate) mod cover_view;
pub(crate) mod file_view;
mod image_view;
mod mention_view;
mod mermaid;
mod table_view;
mod text_view;
pub(crate) mod toc_float;
pub(crate) mod toc_view;
mod toolbar_view;
use crate::input::Selection;
use crate::{Editor, EditorEffect, EditorEnv, EditorHooks, EditorMut};
use blocks::block_view;
use notion_model::{Block, Mark, RecordMap, Segment};
use notion_ui::{EditorMetrics as M, Pal, TextStyles as T};
use rune::{El, GrowthSpec, ScrollSpec, Span, col, el, rich, row, text};
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;
use text_view::editable_text;
pub(crate) use {gutter_view::{pick_block, select_marquee}, text_view::pick_drag};

#[derive(Clone)]
pub(crate) struct CachedLayout {
    pub key: u64,
    pub layout: rune::text::TextLayout,
    pub scale: f32,
}

fn style_for(kind: &str) -> rune::TextStyle {
    match kind {
        "page_title" => T::TITLE,
        "header" => T::H1,
        "sub_header" => T::H2,
        "sub_sub_header" => T::H3,
        "header_4" => T::H4,
        "code" | "equation" => T::CODE,
        _ => T::BODY,
    }
}
/// The page-level typography chosen in the page menu: default/serif/mono and small text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PageFont {
    #[default]
    Sans,
    Serif,
    Mono,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageTypography {
    pub font: PageFont,
    pub small: bool,
}
impl PageTypography {
    pub(crate) fn from_format(format: &serde_json::Value) -> Self {
        let font = match format["page_font"].as_str() {
            Some("serif") => PageFont::Serif,
            Some("mono") => PageFont::Mono,
            _ => PageFont::Sans,
        };
        Self { font, small: format["page_small_text"].as_bool().unwrap_or(false) }
    }
    /// Applies the page's typeface and small-text scale to an editor text style.
    pub(crate) fn apply(self, mut style: rune::TextStyle) -> rune::TextStyle {
        if self.small {
            let factor = if style.size >= 40.0 { 0.75 } else { 0.875 };
            style.size *= factor;
            style.line_height *= factor;
        }
        match self.font {
            PageFont::Sans => {}
            PageFont::Serif => style.family = rune::Family::Named("Georgia".into()),
            PageFont::Mono => style.family = rune::Family::SystemMono,
        }
        style
    }
    pub(crate) fn style(self, kind: &str) -> rune::TextStyle {
        // Code and equations keep their own monospace / math faces.
        if matches!(kind, "code" | "equation") {
            return style_for(kind);
        }
        self.apply(style_for(kind))
    }
}
fn placeholder_for(kind: &str, focused: bool, editable: bool) -> &'static str {
    if !editable {
        return " ";
    }
    match kind {
        "page_title" => "Untitled",
        "header" => "Heading 1",
        "sub_header" => "Heading 2",
        "sub_sub_header" => "Heading 3",
        "header_4" => "Heading 4",
        "bulleted_list" | "numbered_list" => "List",
        "toggle" => "Toggle",
        "quote" => "Empty quote",
        "equation" => "Add a TeX equation",
        "callout" => "Type something…",
        "text" if focused => "Press / to insert blocks",
        "to_do" if focused => "Type @ to assign or add a due date",
        _ => " ",
    }
}
/// Placeholder for a row: the first line of a v2 callout is a text row, but an empty
/// callout shows Notion's "Type something…" rather than the paragraph hint.
fn placeholder_for_row(row: &Row, focused: bool, editable: bool) -> &'static str {
    if !editable {
        return " ";
    }
    if row.kind == "text" && row.handle_for.is_some() {
        return "Type something…";
    }
    placeholder_for(&row.kind, focused, editable)
}

#[derive(Clone, Debug)]
struct Row {
    id: String,
    kind: String,
    depth: usize,
    number: usize,
    /// Numbered-list style: 0 numbers, 1 letters, 2 roman (`number_label` cycles mod 3).
    /// The list's first item's `format.list_format`, else its numbered-list nesting level.
    number_style: usize,
    /// Bullet style: 0 disc, 1 circle, 2 square, by bulleted-list nesting level.
    bullet_style: usize,
    open: bool,
    /// Toggle heading (`format.toggleable` on H1–H4): chevron + collapsible children.
    toggleable: bool,
    checked: bool,
    icon: Option<String>,
    cover: bool,
    /// Headless scenes: the title header's hover controls stay visible.
    hint_controls: bool,
    segments: Vec<Segment>,
    source_lengths: Vec<usize>,
    url: Option<String>,
    /// A bookmark's description.
    description: Option<String>,
    upload_status: Option<String>,
    has_children: bool,
    table: Option<table_view::Table>,
    block_color: String,
    language: String,
    /// Code blocks wrap long lines only when `format.code_wrap` is set (Notion).
    code_wrap: bool,
    /// Mermaid preview mode from `format.code_preview_format` (default preview).
    code_preview_format: String,
    /// A code block's `properties.caption` rich text, shown beneath the panel.
    caption: String,
    page_target: Option<String>,
    /// A breadcrumb block's page path, ancestors first.
    crumbs: Vec<Crumb>,
    /// Exclusive flattened end for callout-v2 and synced container occurrences.
    container_end: Option<usize>,
    /// Exclusive flattened end of a toggle (or toggle heading) and its visible children:
    /// they render as one growth stack so opening and closing ease instead of jumping.
    toggle_end: Option<usize>,
    /// Exclusive flattened end of a block that draws its children inside itself (a
    /// callout with its own text, a quote): its children share its depth.
    box_end: Option<usize>,
    /// A synced block (original or reference): the original and the page it lives on.
    sync: Option<SyncOrigin>,
    /// Depth of the innermost enclosing callout, quote or synced block: rows indent
    /// by `depth - base` inside it, the box itself carries the outer indent.
    base: usize,
    /// How far the content area of the callout boxes around this row sits right of their
    /// edges: its gutter buttons move out left of the boxes, clear of the callouts' icons.
    callout_inset: f32,
    /// Space lost on both sides, including nested boxes, for fixed-width media and tables.
    callout_width_loss: f32,
    /// Text colour from the nearest coloured callout, independent of the child's own format.
    callout_ink: Option<Rc<str>>,
    /// The callout (v2) whose first line this row is: the row's handle drags and opens the
    /// menu of the whole callout.
    handle_for: Option<String>,
    /// Find-on-page matches in this row's text (or its table's cells).
    find: Vec<find::Mark>,
    /// An image block's source and size (`format.display_source` / `properties.source`).
    image: Option<image_view::ImageBlock>,
    /// A PDF or file block's file (name, kind, size).
    file: Option<file_view::FileBlock>,
    /// A web bookmark's favicon and cover picture URLs (`format.bookmark_icon` / `bookmark_cover`).
    bookmark_icon: Option<String>,
    bookmark_cover: Option<String>,
    /// Enclosing columns from outermost to innermost, for per-row available width.
    columns: Vec<ColumnShare>,
    /// A column block row's own share of its column_list.
    column_ratio: f32,
}
#[derive(Clone, Debug)]
struct Crumb {
    id: String,
    title: String,
    icon: Option<String>,
}
/// One enclosing column layout: the column_list, the column and this column's ratio.
#[derive(Clone, Debug, Default)]
struct ColumnShare {
    // Part of the row's Debug output, so a moved column redraws its rows.
    #[allow(dead_code)]
    list: String,
    #[allow(dead_code)]
    column: String,
    #[allow(dead_code)]
    index: usize,
    count: usize,
    ratio: f32,
}
impl Row {
    /// Whether the row lives inside a column.
    #[cfg(test)]
    pub(crate) fn in_column(&self) -> bool {
        !self.columns.is_empty()
    }
    /// The width available to this row: the page text column, narrowed by enclosing
    /// column layouts (46 pt gaps, each column's ratio) and callout boxes.
    pub(crate) fn available_width(&self, base: f32) -> f32 {
        let mut width = base;
        for share in &self.columns {
            let gaps = share.count.saturating_sub(1) as f32 * columns_view::GAP;
            width = ((width - gaps).max(0.0) * share.ratio).max(0.0);
        }
        (width - self.callout_width_loss).max(0.0)
    }
}
#[derive(Clone, Debug)]
struct SyncOrigin {
    /// The original (`transclusion_container`).
    container: String,
    /// The page the original lives on, when it is loaded.
    page: Option<String>,
    page_title: String,
}
impl SyncOrigin {
    fn of(records: &RecordMap, container: &str) -> Self {
        let mut page = None;
        let mut at = records.block(container).and_then(|b| b.parent_id()).map(str::to_owned);
        for _ in 0..64 {
            let Some(block) = at.as_deref().and_then(|id| records.block(id)) else { break };
            if matches!(block.block_type(), "page" | "collection_view_page") {
                page = Some(block.id.to_owned());
                break;
            }
            at = block.parent_id().filter(|p| *p != block.id).map(str::to_owned);
        }
        let page_title = page.as_deref().map(|id| records.display_title(id)).unwrap_or_default();
        Self { container: container.to_owned(), page, page_title }
    }
}
pub(crate) struct DocumentCache {
    rows: Rc<Vec<Rc<Row>>>,
    indices: rustc_hash::FxHashMap<String, usize>,
    toggles: FxHashSet<String>,
}
fn document(editor: &Editor, records: &RecordMap, toggles: &FxHashSet<String>) -> Rc<Vec<Rc<Row>>> {
    let mut cache = editor.document.borrow_mut();
    let rebuild = (!editor.dirty_rows.borrow().is_empty() && cache.as_ref().is_some_and(|c| c.rows.iter().any(|r| r.container_end.is_some() || r.box_end.is_some())))
        || editor.dirty_structure.replace(false)
        || cache.as_ref().is_none_or(|c| &c.toggles != toggles);
    if rebuild {
        let mut rows = flatten(records, &editor.page_id, toggles);
        for row in &mut rows {
            apply_mention_labels(row, &editor.mention_labels);
        }
        if let Some(page) = rows.first_mut() {
            page.kind = "page_title".into();
            page.hint_controls = editor.header_hint;
        }
        let indices = rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect();
        *cache = Some(DocumentCache {
            rows: Rc::new(rows.into_iter().map(Rc::new).collect()),
            indices,
            toggles: toggles.clone(),
        });
        editor.dirty_rows.borrow_mut().clear();
    } else if let Some(cache) = cache.as_mut() {
        for id in editor.dirty_rows.borrow_mut().drain() {
            if let (Some(&index), Some(block)) = (cache.indices.get(&id), records.block(&id)) {
                let previous = &cache.rows[index];
                let mut row = row_data(
                    block,
                    records,
                    previous.depth,
                    previous.number,
                    previous.open,
                );
                apply_mention_labels(&mut row, &editor.mention_labels);
                row.base = previous.base;
                row.number_style = previous.number_style;
                row.bullet_style = previous.bullet_style;
                row.sync = previous.sync.clone();
                row.columns = previous.columns.clone();
                row.column_ratio = previous.column_ratio;
                if index == 0 {
                    row.kind = "page_title".into();
                }
                Rc::make_mut(&mut cache.rows)[index] = Rc::new(row);
            }
        }
    }
    cache.as_ref().map(|c| c.rows.clone()).unwrap_or_default()
}
fn apply_mention_labels(row: &mut Row, labels: &rustc_hash::FxHashMap<String, String>) {
    for part in &mut row.segments {
        if part.text != "‣" {
            continue;
        }
        let mark = part.marks.iter().find_map(|mark| match mark {
            Mark::Page { id, .. } => Some((id.as_str(), false)),
            Mark::User(id) => Some((id.as_str(), true)),
            _ => None,
        });
        if let Some((id, user)) = mark {
            if let Some(label) = labels.get(id) {
                let text = if user { format!("@{label}") } else { label.clone() };
                part.text = text.replace(' ', "\u{00a0}");
            }
        }
    }
    normalize_mention_spacing(&mut row.segments);
}

/// Notion-style display of a mention: page icon + title, `@Name` for people and
/// `@December 18, 2026` for dates.
pub(super) fn mention_text(records: &RecordMap, mark: &Mark) -> Option<String> {
    match mark {
        Mark::Page { id, .. } => {
            let page = records.block(id)?;
            let title = page
                .crdt()
                .map(|t| t.visible_text())
                .unwrap_or_else(|_| page.title());
            let title = if title.is_empty() { records.display_title(id) } else { title };
            let title = if title.is_empty() { "Untitled".to_owned() } else { title };
            let icon = page
                .icon()
                .filter(|icon| !icon.is_empty())
                .filter(|icon| crate::icon::is_emoji(icon))
                .unwrap_or("📄");
            Some(format!("{icon} {title}"))
        }
        Mark::User(id) => user_display_name(records, id).map(|name| format!("@{name}")),
        Mark::Date(value) => {
            let date = notion_model::format_date_mention(value);
            (!date.is_empty()).then(|| format!("@{date}"))
        }
        _ => None,
    }
}

pub(super) fn user_display_name(records: &RecordMap, id: &str) -> Option<String> {
    let user = &records.get("notion_user", id)?.value;
    if let Some(name) = user["name"].as_str().filter(|name| !name.is_empty()) {
        return Some(name.to_owned());
    }
    let name = [
        user["given_name"].as_str().unwrap_or_default(),
        user["family_name"].as_str().unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    (!name.is_empty()).then_some(name)
}

/// Mention tokens are atomic in Notion and keep a visible gap around punctuation and
/// neighbouring mentions; comma-separated mentions must not run into each other.
pub(super) fn normalize_mention_spacing(parts: &mut [Segment]) {
    let mut previous: Option<(bool, char)> = None;
    for part in parts.iter_mut() {
        let is_mention = part.marks.iter().any(Mark::is_mention);
        if is_mention
            && !part.text.is_empty()
            && !part.text.chars().next().is_some_and(char::is_whitespace)
            && let Some((previous_mention, last)) = previous
            && (previous_mention
                || matches!(last, ',' | ';' | ':' | '.' | '!' | '?' | ')' | ']' | '}'))
        {
            part.text.insert(0, '\u{00a0}');
        }
        if let Some(last) = part.text.chars().last() {
            previous = Some((is_mention, last));
        }
    }
}

fn segments(block: Block<'_>, records: &RecordMap) -> (Vec<Segment>, Vec<usize>) {
    let mut parts = block
        .crdt()
        .map(|c| c.segments())
        .unwrap_or_else(|_| block.title_segments());
    let source_lengths = parts.iter().map(|part| part.text.len()).collect();
    for part in &mut parts {
        if let Some(mark) = part.marks.iter().find(|mark| mark.is_mention())
            && let Some(label) = mention_text(records, mark)
        {
            part.text = label;
        }
        let equation = part.marks.iter().find_map(|mark| match mark {
            Mark::Equation(latex) => Some(latex.clone()),
            _ => None,
        });
        if let Some(latex) = equation {
            part.text = equation::pretty(&latex);
        }
        if part.marks.iter().any(Mark::is_mention) {
            part.text = part.text.replace(' ', "\u{00a0}");
        }
    }
    normalize_mention_spacing(&mut parts);
    (parts, source_lengths)
}

fn page_title(records: &RecordMap, id: &str) -> String {
    let Some(block) = records.block(id) else { return String::new() };
    let own = block
        .crdt()
        .map(|text| text.visible_text())
        .unwrap_or_else(|_| block.title());
    let title = if own.is_empty() { records.display_title(id) } else { own };
    if title.is_empty() { "Untitled".into() } else { title }
}

fn page_like(kind: &str) -> bool {
    matches!(kind, "page" | "collection_view_page" | "collection_view")
}

/// The current page and its ancestors, top-down, for a breadcrumb block.
fn breadcrumb_crumbs(records: &RecordMap, block: Block<'_>) -> Vec<Crumb> {
    let mut current = block.parent_id().map(str::to_owned);
    let mut chain = Vec::new();
    for _ in 0..64 {
        let Some(id) = current else { break };
        let Some(ancestor) = records.block(&id) else { break };
        if page_like(ancestor.block_type()) {
            chain = page_chain(records, ancestor.id);
            break;
        }
        current = ancestor.parent_id().filter(|parent| *parent != ancestor.id).map(str::to_owned);
    }
    chain
}

fn page_chain(records: &RecordMap, start: &str) -> Vec<Crumb> {
    let mut chain = Vec::new();
    let mut current = Some(start.to_owned());
    let mut visited = FxHashSet::default();
    while let Some(id) = current {
        if !visited.insert(id.clone()) || chain.len() >= 32 {
            break;
        }
        let Some(block) = records.block(&id) else { break };
        let title = page_title(records, &id);
        let icon = block.icon().filter(|icon| !icon.is_empty()).map(str::to_owned);
        chain.push(Crumb { id: id.clone(), title, icon });
        let parent_id = block.parent_id();
        current = match (block.parent_table(), parent_id) {
            (Some("block"), Some(parent)) => {
                let mut at = Some(parent.to_owned());
                let mut found = None;
                for _ in 0..64 {
                    let Some(pid) = at.take() else { break };
                    let Some(record) = records.block(&pid) else { break };
                    if page_like(record.block_type()) {
                        found = Some(pid);
                        break;
                    }
                    at = record.parent_id().filter(|grand| *grand != record.id).map(str::to_owned);
                }
                found
            }
            (Some("collection"), Some(collection)) => records
                .get("collection", &collection)
                .and_then(|record| record.value["parent_id"].as_str())
                .and_then(|parent| records.block(parent))
                .filter(|record| page_like(record.block_type()))
                .map(|record| record.id.to_owned()),
            _ => None,
        };
    }
    chain.reverse();
    chain
}
fn row_data(block: Block<'_>, records: &RecordMap, depth: usize, number: usize, open: bool) -> Row {
    let target = block.linked_page_id().map(|id| {
        if records.block(id).is_some() {
            id.to_owned()
        } else if let Some(parent) = records
            .get("collection", id)
            .and_then(|collection| collection.value["parent_id"].as_str())
            .filter(|parent| records.block(parent).is_some())
        {
            parent.to_owned()
        } else {
            id.to_owned()
        }
    });
    let display = target.as_deref().and_then(|id| records.block(id)).unwrap_or(block);
    let (mut segments, mut source_lengths) = segments(display, records);
    if segments.is_empty() && matches!(display.block_type(), "collection_view_page" | "collection_view") {
        let name = records.display_title(display.id);
        if !name.is_empty() {
            source_lengths = vec![name.len()];
            segments = vec![notion_model::Segment { text: name, marks: Vec::new() }];
        }
    }
    let url = ["source", "link", "url"]
        .iter()
        .find_map(|name| block.properties()[name][0][0].as_str())
        .or_else(|| {
            (block.block_type() == "embed")
                .then(|| block.format()["display_source"].as_str())
                .flatten()
        })
        .map(str::to_owned);
    if segments.is_empty() && block.block_type() == "bookmark" {
        if let Some(title) = block.properties()["title"][0][0].as_str().filter(|t| !t.is_empty()) {
            source_lengths = vec![title.len()];
            segments = vec![notion_model::Segment { text: title.to_owned(), marks: Vec::new() }];
        }
    }
    let table = table_view::data(block, records);
    let language = block.properties()["language"][0][0].as_str().unwrap_or("Plain text").to_owned();
    let code_wrap = block.format()["code_wrap"].as_bool() == Some(true);
    let code_preview_format = block.format()["code_preview_format"]
        .as_str()
        .or_else(|| block.format()["code_preview_format"]["value"].as_str())
        .unwrap_or("preview")
        .to_owned();
    let caption = if block.block_type() == "code" {
        notion_model::parse_segments(&block.properties()["caption"])
            .into_iter()
            .map(|part| part.text)
            .collect()
    } else {
        String::new()
    };
    match block.block_type() {
        "code" => code_view::highlight(&mut segments, &mut source_lengths, &language),
        // A done to-do is struck through, like Notion.
        "to_do" if block.checked() => {
            for segment in &mut segments {
                if !segment.marks.contains(&Mark::Strikethrough) {
                    segment.marks.push(Mark::Strikethrough);
                }
            }
        }
        _ => {}
    }
    Row {
        id: block.id.to_owned(),
        kind: block.block_type().to_owned(),
        depth,
        number,
        number_style: 0,
        bullet_style: 0,
        open,
        toggleable: block.format()["toggleable"].as_bool() == Some(true),
        checked: block.checked(),
        icon: display.icon().filter(|i| block.block_type() != "callout" || !i.trim().is_empty()).map(str::to_owned),
        cover: block.cover().is_some(),
        hint_controls: false,
        segments,
        source_lengths,
        url,
        description: block.properties()["description"][0][0].as_str().map(str::to_owned),
        upload_status: block.format()["rotion_upload_status"].as_str().map(str::to_owned),
        has_children: block.content_ids().next().is_some(),
        table,
        block_color: block.format()["block_color"]
            .as_str()
            .unwrap_or("default")
            .to_owned(),
        language,
        code_wrap,
        code_preview_format,
        caption,
        page_target: target,
        crumbs: if block.block_type() == "breadcrumb" {
            breadcrumb_crumbs(records, block)
        } else {
            Vec::new()
        },
        container_end: None,
        toggle_end: None,
        box_end: None,
        sync: None,
        base: 0,
        callout_inset: 0.0,
        callout_width_loss: 0.0,
        callout_ink: None,
        handle_for: None,
        find: Vec::new(),
        image: image_view::ImageBlock::of(block),
        file: file_view::FileBlock::of(block),
        bookmark_icon: (block.block_type() == "bookmark")
            .then(|| block.format()["bookmark_icon"].as_str())
            .flatten()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        bookmark_cover: (block.block_type() == "bookmark")
            .then(|| block.format()["bookmark_cover"].as_str())
            .flatten()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        columns: Vec::new(),
        column_ratio: 0.0,
    }
}
fn flatten(records: &RecordMap, page_id: &str, toggles: &FxHashSet<String>) -> Vec<Row> {
    flatten_with(records, page_id, toggles, false)
}
/// Column ratios of a column_list's columns: stored `format.column_ratio`, with
/// missing ones sharing what is left; normalised to sum to one.
fn column_ratios(records: &RecordMap, ids: &[String]) -> Vec<f32> {
    let mut values: Vec<Option<f32>> = ids
        .iter()
        .map(|id| {
            records
                .block(id)
                .and_then(|b| b.format()["column_ratio"].as_f64())
                .map(|r| r as f32)
                .filter(|r| r.is_finite() && *r > 0.0)
        })
        .collect();
    let present: f32 = values.iter().flatten().sum();
    let missing = values.iter().filter(|v| v.is_none()).count();
    if missing > 0 {
        let each = ((1.0 - present).max(0.0)) / missing as f32;
        let each = if each > 0.0 { each } else { 1.0 / ids.len().max(1) as f32 };
        for value in &mut values {
            if value.is_none() {
                *value = Some(each);
            }
        }
    }
    let mut ratios: Vec<f32> = values.into_iter().map(|v| v.unwrap_or(0.0)).collect();
    let total: f32 = ratios.iter().sum();
    if total > 0.0 {
        for ratio in &mut ratios {
            *ratio /= total;
        }
    } else if !ratios.is_empty() {
        let each = 1.0 / ratios.len() as f32;
        ratios.fill(each);
    }
    ratios
}
/// [`flatten`], with every toggle open when `all_open` (find on page searches them too).
fn flatten_with(records: &RecordMap, page_id: &str, toggles: &FxHashSet<String>, all_open: bool) -> Vec<Row> {
    let Some(page) = records.block(page_id) else {
        return Vec::new();
    };
    let mut rows = vec![row_data(page, records, 0, 0, true)];
    let mut visited = FxHashSet::default();
    visited.insert(page_id.to_owned());
    fn children(
        records: &RecordMap,
        parent: Block<'_>,
        depth: usize,
        base: usize,
        // Enclosing (numbered, bulleted) list levels.
        level: [usize; 2],
        toggles: &FxHashSet<String>,
        all_open: bool,
        visited: &mut FxHashSet<String>,
        columns: &[ColumnShare],
        out: &mut Vec<Row>,
    ) {
        let mut number = 0;
        let mut style = level[0] % 3;
        for id in parent.content_ids() {
            if !visited.insert(id.to_owned()) {
                continue;
            }
            let Some(block) = records.block(id) else {
                continue;
            };
            if !block.alive() {
                continue;
            }
            let kind = block.block_type();
            number = if kind == "numbered_list" {
                number + 1
            } else {
                0
            };
            if let Some(explicit) = list_style(block) {
                style = explicit;
            } else if number == 1 {
                style = level[0] % 3;
            }
            let open = all_open || toggles.contains(id);
            let start = out.len();
            out.push(row_data(block, records, depth, number, open));
            out[start].base = base;
            out[start].number_style = style;
            out[start].bullet_style = level[1] % 3;
            out[start].columns = columns.to_vec();
            // Only lists nested in lists of the same kind change their markers (letters,
            // circles, ...); a list inside a toggle or heading is a top-level list.
            let inner = [
                level[0] + usize::from(kind == "numbered_list"),
                level[1] + usize::from(kind == "bulleted_list"),
            ];
            if kind == "column_list" {
                let mut column_ids: Vec<String> = Vec::new();
                for column_id in block.content_ids() {
                    let Some(column) = records.block(column_id) else { continue };
                    if !column.alive() || column.block_type() != "column" {
                        continue;
                    }
                    if visited.insert(column_id.to_owned()) {
                        column_ids.push(column_id.to_owned());
                    }
                }
                let ratios = column_ratios(records, &column_ids);
                let count = column_ids.len();
                for (index, column_id) in column_ids.iter().enumerate() {
                    let Some(column) = records.block(column_id) else { continue };
                    let column_start = out.len();
                    out.push(row_data(column, records, depth, 0, true));
                    out[column_start].base = base;
                    out[column_start].columns = columns.to_vec();
                    let ratio = ratios.get(index).copied().unwrap_or(0.0);
                    out[column_start].column_ratio = ratio;
                    let mut chain = columns.to_vec();
                    chain.push(ColumnShare {
                        list: id.to_owned(),
                        column: column_id.to_owned(),
                        index,
                        count,
                        ratio,
                    });
                    children(records, column, depth, base, [0, 0], toggles, all_open, visited, &chain, out);
                    out[column_start].container_end = Some(out.len());
                    visited.remove(column_id);
                }
                out[start].container_end = Some(out.len());
                visited.remove(id);
                continue;
            }
            if kind == "callout" {
                children(records, block, depth, depth, inner, toggles, all_open, visited, columns, out);
                // Even a childless legacy or empty v2 callout uses the same box. Only a
                // populated v2 omits its own text row and lends its handle to the first line.
                let v2 = block.format()["callout_version"] == 2 && out.len() > start + 1;
                if v2 {
                    out[start].container_end = Some(out.len());
                    let first = &mut out[start + 1];
                    if first.handle_for.is_none() {
                        first.handle_for = Some(id.to_owned());
                    }
                } else {
                    out[start].box_end = Some(out.len());
                }
                let left = containers::inset(out[start].icon.is_some());
                let color = out[start].block_color.as_str();
                let ink = (color != "default" && !color.ends_with("_background")).then(|| Rc::<str>::from(color));
                for row in &mut out[start + usize::from(v2)..] {
                    row.callout_inset += left;
                    row.callout_width_loss += left + containers::inset(false);
                    if row.callout_ink.is_none() {
                        row.callout_ink = ink.clone();
                    }
                }
                visited.remove(id);
                continue;
            }
            if matches!(kind, "transclusion_container" | "transclusion_reference") {
                let source = if kind == "transclusion_reference" {
                    block.format()["transclusion_reference_pointer"]["id"].as_str().and_then(|id| records.block(id))
                } else { Some(block) };
                if let Some(source) = source {
                    out[start].sync = Some(SyncOrigin::of(records, source.id));
                }
                if let Some(source) = source.filter(|b| b.id == id || !visited.contains(b.id)) {
                    let added = visited.insert(source.id.to_owned());
                    children(records, source, depth, depth, inner, toggles, all_open, visited, columns, out);
                    if added { visited.remove(source.id); }
                }
                out[start].container_end = Some(out.len());
                visited.remove(id);
                continue;
            }
            if kind == "quote" && block.content_ids().next().is_some() {
                children(records, block, depth, depth, inner, toggles, all_open, visited, columns, out);
                if out.len() > start + 1 {
                    out[start].box_end = Some(out.len());
                }
                visited.remove(id);
                continue;
            }
            // Nested pages and special container blocks are not part of this page's visible text.
            if kind != "page" && kind != "link_to_page" && kind != "alias"
                && kind != "table"
                && ((kind != "toggle" && block.format()["toggleable"].as_bool() != Some(true)) || open)
            {
                children(
                    records,
                    block,
                    depth.saturating_add(1),
                    base,
                    inner,
                    toggles,
                    all_open,
                    visited,
                    columns,
                    out,
                );
            }
            if kind == "toggle" || block.format()["toggleable"].as_bool() == Some(true) {
                out[start].toggle_end = Some(out.len());
            }
            visited.remove(id);
        }
    }
    children(records, page, 0, 0, [0, 0], toggles, all_open, &mut visited, &[], &mut rows);
    rows
}
pub(crate) fn visible_ids(
    records: &RecordMap,
    page_id: &str,
    toggles: &FxHashSet<String>,
) -> Vec<String> {
    flatten(records, page_id, toggles)
        .into_iter()
        .filter(|r| r.container_end.is_none())
        .map(|r| r.id)
        .collect()
}
/// Structural selection also addresses the callout box, which has no text row in v2.
pub(crate) fn block_ids(records: &RecordMap, page: &str, toggles: &FxHashSet<String>) -> Vec<String> {
    flatten(records, page, toggles).into_iter()
        .filter(|r| r.id != page && (r.container_end.is_none() || r.kind == "callout"))
        .map(|r| r.id).collect()
}
/// `ids` plus the rows nested under them (deeper rows, and the content of
/// callout/synced containers, which keeps its container's depth).
fn with_descendants(rows: &[Rc<Row>], ids: Vec<String>) -> Vec<String> {
    let ids: FxHashSet<_> = ids.into_iter().collect();
    let mut out = Vec::new();
    let mut covered = 0;
    for (i, r) in rows.iter().enumerate() {
        if i < covered || !ids.contains(&r.id) {
            continue;
        }
        let mut end = i + 1;
        while end < rows.len() && (rows[end].depth > r.depth || r.container_end.or(r.box_end).is_some_and(|e| end < e)) {
            end += 1;
        }
        covered = end;
        let mut j = i;
        while j < end {
            out.push(rows[j].id.clone());
            // One highlight across the whole box, including padding and icon.
            j = if rows[j].kind == "callout" {
                containers::group_end(&rows[j]).unwrap_or(j + 1)
            } else { j + 1 };
        }
    }
    out
}
fn selection_for_row(sel: &Option<Selection>, rows: &[Rc<Row>], index: usize) -> Option<Selection> {
    if let Some(Selection::Blocks(ids)) = sel {
        let id = &rows[index].id;
        return ids.contains(id).then(|| Selection::Blocks(vec![id.clone()]));
    }
    let Some(Selection::Cross {
        anchor_block,
        anchor,
        focus_block,
        focus,
    }) = sel
    else {
        return sel.clone();
    };
    let a = rows.iter().position(|r| &r.id == anchor_block)?;
    let f = rows.iter().position(|r| &r.id == focus_block)?;
    if index < a.min(f) || index > a.max(f) {
        return None;
    }
    let len: usize = rows[index].source_lengths.iter().sum();
    let (start, end) = if a < f {
        (
            if index == a { *anchor } else { 0 },
            if index == f { *focus } else { len },
        )
    } else {
        (
            if index == f { *focus } else { 0 },
            if index == a { *anchor } else { len },
        )
    };
    let (anchor, focus) = if index == f && f < a {
        (end, start)
    } else {
        (start, end)
    };
    Some(Selection::Text {
        block: rows[index].id.clone(),
        anchor,
        focus,
    })
}
fn atomic_part(part: &Segment) -> bool {
    part.marks.iter().any(|mark| mark.is_mention() || matches!(mark, Mark::Equation(_)))
}
fn model_to_display(row: &Row, index: usize) -> usize {
    let (mut source, mut display) = (0, 0);
    for (part, len) in row.segments.iter().zip(&row.source_lengths) {
        if index <= source + len {
            if atomic_part(part) {
                return display
                    + if index.saturating_sub(source) * 2 >= *len {
                        part.text.len()
                    } else {
                        0
                    };
            }
            return display + index.saturating_sub(source).min(part.text.len());
        }
        source += len;
        display += part.text.len();
    }
    display
}
fn display_to_model(row: &Row, index: usize) -> usize {
    let (mut source, mut display) = (0, 0);
    for (part, len) in row.segments.iter().zip(&row.source_lengths) {
        if index <= display + part.text.len() {
            if atomic_part(part) {
                return source
                    + if index.saturating_sub(display) * 2 >= part.text.len() {
                        *len
                    } else {
                        0
                    };
            }
            return source + index.saturating_sub(display).min(*len);
        }
        source += len;
        display += part.text.len();
    }
    source
}
pub(crate) fn model_offset(
    editor: &Editor,
    records: &RecordMap,
    id: &str,
    display: usize,
) -> usize {
    records
        .block(id)
        .map(|b| {
            let mut row = row_data(b, records, 0, 0, false);
            apply_mention_labels(&mut row, &editor.mention_labels);
            display_to_model(&row, display)
        })
        .unwrap_or(0)
}
pub(crate) fn display_offset(
    editor: &Editor,
    records: &RecordMap,
    id: &str,
    model: usize,
) -> usize {
    records
        .block(id)
        .map(|b| {
            let mut row = row_data(b, records, 0, 0, false);
            apply_mention_labels(&mut row, &editor.mention_labels);
            model_to_display(&row, model)
        })
        .unwrap_or(0)
}
/// A numbered list's explicit format (`format.list_format`, set on its first item).
fn list_style(block: Block<'_>) -> Option<usize> {
    match block.format()["list_format"].as_str()? {
        "numbers" => Some(0),
        "letters" => Some(1),
        "roman" => Some(2),
        _ => None,
    }
}
fn number_label(n: usize, style: usize) -> String {
    match style % 3 {
        1 => {
            let mut n = n.max(1);
            let mut s = String::new();
            while n > 0 {
                n -= 1;
                s.insert(0, (b'a' + (n % 26) as u8) as char);
                n /= 26;
            }
            format!("{s}.")
        }
        2 => {
            let mut n = n.max(1);
            let mut s = String::new();
            for (v, t) in [
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ] {
                while n >= v {
                    s.push_str(t);
                    n -= v;
                }
            }
            format!("{s}.")
        }
        _ => format!("{n}."),
    }
}
fn text_data(parts: &[Segment], placeholder: &str, p: &Pal) -> (String, Vec<Span>, bool) {
    let mut content = String::new();
    let mut spans = Vec::new();
    for part in parts {
        let start = content.len();
        content.push_str(&part.text);
        let end = content.len();
        // Resolve marks independently of their wire order: Notion stores foreground
        // and background colours as separate marks, and code combines with either.
        let mut code = false;
        let mut page_mention = false;
        let mut muted_mention = false;
        let mut foreground = None;
        let mut background = None;
        for mark in &part.marks {
            match mark {
                Mark::Code => code = true,
                Mark::Color(name) if name.ends_with("_background") => {
                    background = Some((p.notion_color(name), 0.0));
                }
                Mark::Color(name) => foreground = Some(p.notion_color(name)),
                Mark::Page { .. } => page_mention = true,
                Mark::User(_) | Mark::Date(_) => muted_mention = true,
                _ => {}
            }
        }
        let mut span = Span::new(start, end);
        for mark in &part.marks {
            span = match mark {
                Mark::Bold => span.bold(),
                Mark::Italic => span.italic(),
                Mark::Underline | Mark::Link(_) => span.underline(p.text_muted),
                _ => span,
            };
        }
        if page_mention {
            span = span.underline(p.text_muted);
        }
        if code {
            span = span.mono();
        }
        if background.is_none() && code {
            background = Some((p.inline_code_bg, 2.0));
        }
        if let Some((color, pad)) = background {
            span = span.bg(color, pad);
        }
        // Leave plain text uncoloured so the block/table colour around it applies;
        // inline code defaults to Notion's red unless a text colour overrides it.
        if let Some(color) = foreground {
            span = span.color(color);
        } else if muted_mention {
            span = span.color(p.text_muted);
        } else if code {
            span = span.color(p.inline_code_text);
        }
        spans.push(span);
    }
    let empty = content.is_empty();
    if empty {
        content.push_str(placeholder);
    }
    (content, spans, empty)
}
fn display_preedit(parts: &[Segment], start: usize, end: usize, preedit: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut inserted = false;
    for segment in parts {
        let next = pos + segment.text.len();
        if pos < start {
            let count = start.min(next) - pos;
            if let Some(before) = segment.text.get(..count) {
                if !before.is_empty() {
                    out.push(Segment {
                        text: before.to_owned(),
                        marks: segment.marks.clone(),
                    });
                }
            }
        }
        if !inserted && start <= next {
            out.push(Segment {
                text: preedit.to_owned(),
                marks: vec![Mark::Underline],
            });
            inserted = true;
        }
        if next > end {
            let skip = end.saturating_sub(pos);
            if let Some(after) = segment.text.get(skip..) {
                if !after.is_empty() {
                    out.push(Segment {
                        text: after.to_owned(),
                        marks: segment.marks.clone(),
                    });
                }
            }
        }
        pos = next;
    }
    if !inserted {
        out.push(Segment {
            text: preedit.to_owned(),
            marks: vec![Mark::Underline],
        });
    }
    out
}
fn rich_text(parts: &[Segment], placeholder: &str, style: rune::TextStyle, p: &Pal) -> El {
    rich_text_with(parts, placeholder, style, p, Wrapping::Anywhere)
}
/// Rich text that wraps only at word boundaries, letting an overlong word overflow
/// instead of breaking inside it (simple table cells keep header words on one line).
fn rich_text_word(parts: &[Segment], placeholder: &str, style: rune::TextStyle, p: &Pal) -> El {
    rich_text_with(parts, placeholder, style, p, Wrapping::Word)
}
fn rich_text_wrapped(
    parts: &[Segment],
    placeholder: &str,
    style: rune::TextStyle,
    p: &Pal,
    wrap: bool,
) -> El {
    rich_text_with(parts, placeholder, style, p, if wrap { Wrapping::Anywhere } else { Wrapping::None })
}
enum Wrapping {
    None,
    Word,
    Anywhere,
}
fn rich_text_with(
    parts: &[Segment],
    placeholder: &str,
    style: rune::TextStyle,
    p: &Pal,
    wrapping: Wrapping,
) -> El {
    let (content, spans, empty) = text_data(parts, placeholder, p);
    let mut at = 0;
    let mut strikes = Vec::new();
    for part in parts {
        let end = at + part.text.len();
        if part.marks.iter().any(|m| matches!(m, Mark::Strikethrough)) {
            strikes.push((at, end, None));
        }
        at = end;
    }
    let text = rich(content, spans)
        .strikes(strikes)
        .font(style)
        .color(if empty { p.text_faint } else { p.text });
    match wrapping {
        Wrapping::Anywhere => text.wrap_anywhere().grow(1.0).shrink(),
        Wrapping::Word => text.wrap().grow(1.0).shrink(),
        Wrapping::None => text.nowrap(),
    }
}
pub(crate) fn block_menu_overlay<S: 'static>(
    editor: &Editor,
    records: &RecordMap,
    pal: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> Option<El> {
    let menu = editor.block_menu.as_ref().filter(|m| !m.from_toolbar)?;
    let block = gutter_view::MenuBlock::from_record(&records.block(&menu.id)?);
    let root = format!("editor-scroll-{}", editor.page_id);
    Some(gutter_view::block_menu(&Pal::new(pal.dark), lens, menu, &root, &block))
}

pub(crate) fn view<S: 'static>(
    editor: &Editor,
    records: &RecordMap,
    env: &EditorEnv<'_>,
    pal: &Pal,
    cx: &mut rune::Cx<S>,
    lens: fn(&mut S) -> EditorMut<'_>,
    hooks: EditorHooks<S>,
) -> El {
    let EditorHooks { embed, properties, icon: icon_hook, image: image_hook, file: file_hook, cover: cover_hook, menus_at_root, .. } = hooks;
    let mut data = document(editor, records, env.toggles_open);
    if let Some(found) = editor.find.borrow_mut().as_mut() {
        found.refresh(editor, records);
        find::apply(&mut data, found);
    }
    let mut painted_selection = editor.selection.clone();
    if !editor.preedit.is_empty() {
        if let Some(Selection::Text {
            block,
            anchor,
            focus,
        }) = &editor.selection
        {
            if let Some(row) = Rc::make_mut(&mut data).iter_mut().find(|r| &r.id == block) {
                let row = Rc::make_mut(row);
                let start = model_to_display(row, (*anchor).min(*focus));
                let end = model_to_display(row, (*anchor).max(*focus));
                row.segments = display_preedit(&row.segments, start, end, &editor.preedit);
                row.source_lengths = row.segments.iter().map(|s| s.text.len()).collect();
                painted_selection = Some(Selection::caret(
                    block.clone(),
                    start + editor.preedit_cursor,
                ));
            }
        }
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    editor.document_revision.get().hash(&mut hash);
    for id in env.toggles_open {
        id.hash(&mut hash);
    }
    format!("{:?}", editor.selection).hash(&mut hash);
    format!("{:?}{:?}", editor.slash, editor.code_menu).hash(&mut hash);
    format!("{:?}{:?}", editor.block_menu, editor.block_drag).hash(&mut hash);
    format!("{:?}{}", editor.link_prompt, editor.toolbar_color).hash(&mut hash);
    format!("{:?}", editor.mention).hash(&mut hash);
    format!("{:?}", editor.icon_picker).hash(&mut hash);
    format!("{:?}{:?}{}{}", editor.cover_picker, editor.cover_reposition, editor.cover_hint, editor.header_hint).hash(&mut hash);
    format!("{:?}{:?}{:?}{:?}{:?}", editor.table_cell, editor.table_menu, editor.table_range, editor.table_resize, editor.table_move).hash(&mut hash);
    format!("{:?}", editor.image_resize).hash(&mut hash);
    format!("{:?}", editor.column_resize).hash(&mut hash);
    editor.image_caption.as_ref().map(|(id, edit)| (id, &edit.text, edit.anchor, edit.focus, edit.focused)).hash(&mut hash);
    editor.preedit.hash(&mut hash);
    if let Some(found) = editor.find.borrow().as_ref() {
        (&found.query, found.case_sensitive, found.current, found.matches.len()).hash(&mut hash);
    }
    editor.focused.hash(&mut hash);
    editor.viewport[3].to_bits().hash(&mut hash);
    editor.viewport[2].to_bits().hash(&mut hash);
    let version = hash.finish();
    let scale = cx.env().scale;
    let page_typography = records
        .block(editor.page_id())
        .map(|b| PageTypography::from_format(b.format()))
        .unwrap_or_default();
    let active_id = match &editor.selection {
        Some(Selection::Text { block, .. }) => Some(block.clone()),
        Some(Selection::Cross { focus_block, .. }) => Some(focus_block.clone()),
        _ => None,
    };
    // The scroll view's width is known from the previous layout pass; reading it makes Rune
    // settle the view on the first layout, so a full-width page is drawn at its real width
    // on the first frame instead of briefly showing the 708 pt column.
    let measured_width = cx
        .layout_size(&format!("editor-scroll-{}", editor.page_id()))
        .map_or(0.0, |size| size[0]);
    let viewport_width = if editor.viewport[2] > 0.0 { editor.viewport[2] } else { measured_width };
    let content_width = crate::page_content_width(records, editor.page_id(), viewport_width);
    editor.content_width.set(content_width);
    let full_width = crate::page_is_full_width(records, editor.page_id());
    let active_layout = if let Some(block) = &active_id {
        if let Some(index) = data.iter().position(|r| &r.id == block) {
            let epoch = rune::text::measure::with_text_system(|ts| ts.layout_epoch());
            let mut cache = editor.layouts.borrow_mut();
            for r in &data[index.saturating_sub(1)..(index + 2).min(data.len())] {
                let style = page_typography.style(&r.kind);
                let (content, spans, _) = text_data(
                    &r.segments,
                    placeholder_for_row(r, editor.focused && &r.id == block, !env.read_only),
                    pal,
                );
                let width = cx
                    .layout_size(&format!("text-{}", r.id))
                    .map(|s| s[0])
                    .unwrap_or(content_width - r.depth as f32 * M::LIST_INDENT)
                    .max(1.0);
                let wrap_width = (r.kind != "code" || r.code_wrap)
                    .then(|| rune::text::measure::wrap_width_px(width, scale));
                let mut h = std::collections::hash_map::DefaultHasher::new();
                content.hash(&mut h);
                format!("{:?}{:?}", spans, style).hash(&mut h);
                width.to_bits().hash(&mut h);
                wrap_width.map(f32::to_bits).hash(&mut h);
                scale.to_bits().hash(&mut h);
                epoch.hash(&mut h);
                rune::text::font_epoch().hash(&mut h);
                let key = h.finish();
                if !cache.get(&r.id).is_some_and(|entry| entry.key == key) {
                    let layout = rune::text::TextLayout::Single(
                        rune::text::measure::with_text_system(|ts| {
                            ts.layout_rich_with(
                                &content,
                                &spans,
                                style,
                                scale,
                                wrap_width,
                                rune::text::RichLayoutOptions::new().wrap_anywhere(),
                            )
                        }),
                    );
                    cache.insert(r.id.clone(), CachedLayout { key, layout, scale });
                }
            }
            cache.get(block).map(|e| e.layout.clone())
        } else {
            None
        }
    } else {
        None
    };
    // The block type menu opened from the selection toolbar takes the focus; the selection
    // and its toolbar stay up underneath it.
    let toolbar_menu = editor.block_menu.as_ref().is_some_and(|m| m.from_toolbar);
    let selection = if editor.focused || editor.link_prompt.is_some() || toolbar_menu {
        painted_selection
    } else {
        match painted_selection {
            Some(Selection::Blocks(_)) => painted_selection,
            _ => None,
        }
    };
    // A selected block is highlighted together with its visible children (Notion).
    let selection = match selection {
        Some(Selection::Blocks(ids)) => Some(Selection::Blocks(with_descendants(&data, ids))),
        other => other,
    };
    let slash = editor.slash.clone();
    let block_menu = editor.block_menu.clone();
    let block_drag = editor.block_drag.clone();
    let column_resize = editor.column_resize.clone();
    let link_prompt = editor.link_prompt.clone();
    let toolbar_color = editor.toolbar_color;
    let mention = editor.mention.clone();
    let table_cell = editor.table_cell.clone();
    let table_ui = crate::table::Ui {
        cell: editor.table_cell.clone(),
        menu: editor.table_menu.clone(),
        range: editor.table_range.clone(),
        resize: editor.table_resize.clone(),
        moving: editor.table_move.clone(),
    };
    let code_menu = editor.code_menu.clone();
    let image_resize = editor.image_resize.clone();
    let image_caption = editor.image_caption.clone();
    let icon_picker = editor.icon_picker.clone();
    let document_key = format!("editor-scroll-{}", editor.page_id);
    let root_key = document_key.clone();
    let layout_key = document_key.clone();
    let marquee_root = document_key.clone();
    // Content coordinates to the viewport's, cut to the visible part of the page.
    let marquee = editor.marquee.map(|(a, b)| {
        let scroll = editor.scroll_y.get();
        let [.., width, height] = editor.viewport;
        let (x0, x1) = (a[0].min(b[0]).max(0.0), a[0].max(b[0]).min(width));
        let (y0, y1) = ((a[1].min(b[1]) - scroll).max(0.0), (a[1].max(b[1]) - scroll).min(height));
        el().key("editor-marquee")
            .absolute(x0, y0)
            .size((x1 - x0).max(0.0), (y1 - y0).max(0.0))
            .fill(Pal::new(pal.dark).accent.alpha(0.14))
    });
    let scroll_value = editor.scroll_y.clone();
    let pending_scroll = editor.pending_scroll.clone();
    let pending_for_watch = pending_scroll.clone();
    let pending_focus = editor.pending_focus.clone();
    let rows = data;
    // An image block's space: the viewport width it may span (full bleed) and whether it is
    // a top-level page block that may overflow the text column into the margins.
    let image_spaces: Rc<Vec<Option<image_view::Space>>> = Rc::new(
        rows.iter()
            .map(|r| {
                r.image.as_ref().map(|_| {
                    image_view::Space::of(r, records, editor.page_id(), r.available_width(content_width), viewport_width)
                })
            })
            .collect(),
    );
    let headings = Rc::new(toc_view::headings(records, editor.page_id()));
    let row_headings = headings.clone();
    let groups = containers::groups(&rows);
    // Stable per-row memo keys: the block id, plus its occurrence when a synced
    // original shows up twice on one page. Row indexes would change on every insert
    // and remount (cross-fade) every row below it.
    let occurrence: Vec<usize> = {
        let mut seen: FxHashMap<&str, usize> = FxHashMap::default();
        rows.iter().map(|r| { let n = seen.entry(r.id.as_str()).or_insert(0); *n += 1; *n - 1 }).collect()
    };
    let key_groups = groups.clone();
    let keys = rows.clone();
    let build = rows.clone();
    let p = Pal::new(pal.dark);
    let read_only = env.read_only;
    let bottom_height = (editor.viewport[3] * 0.3).max(120.0);
    // The cover is built inside a one-row growth stack so its host picture can be read with
    // the app state, like the rows below it; it sits outside the padded block column.
    // Before the editor's own layout callback has run (a freshly opened tab), the scroller's
    // previous layout size stands in, so the cover doesn't start 120 pt tall and then jump.
    let measured = cx.layout_size(&format!("editor-scroll-{}", editor.page_id()));
    // Notion's cover is 30% of the window, not just of the page panel below the titlebar
    // and breadcrumb header. The host's root element spans the whole window.
    let window_height = cx
        .layout_size("root")
        .map(|size| size[1])
        .filter(|h| h.is_finite() && *h > 1.0)
        .unwrap_or_else(|| measured.map_or(editor.viewport[3], |size| size[1]));
    let cover_model = cover_view::CoverModel::of(editor, records).map(|mut model| {
        model.window_height = window_height;
        if let Some([w, h]) = measured.filter(|_| model.viewport[3] <= 1.0) {
            model.viewport[2] = w;
            model.viewport[3] = h;
        }
        model
    });
    let cover_height = cover_view::cover_height(window_height);
    let cover_row = cover_model.map(|model| {
        let root = root_key.clone();
        col()
            .key("page-cover-row")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                1,
                cover_height,
                |_: &S, _| "page-cover-slot".into(),
                move |state: &S, _| {
                    cover_view::page_cover(&model, state, &p, lens, read_only, cover_hook, &root)
                },
            )
    });
    let document = col()
        .key(document_key)
        .focusable(true)
        // The caret shows where the focus is; the default keyboard focus ring would draw
        // a blue line along the top of the page panel after arrow keys.
        .no_focus_ring()
        .on_layout_tx(move |s: &mut S, rect, tx| {
            let editor = lens(s).editor;
            let height_changed = (editor.viewport[3] - rect[3]).abs() > 0.5 || (editor.viewport[2] - rect[2]).abs() > 0.5;
            editor.viewport = rect;
            if let Some(y) = pending_scroll.take() {
                tx.scroll_to_y(layout_key.clone(), y);
            }
            if pending_focus.take() {
                tx.focus(layout_key.clone(), false);
            }
            if height_changed { tx.instant(); } else { tx.live_only(); }
        })
        .on_scroll_offset(move |pos| {
            if pending_for_watch.get().is_none() {
                scroll_value.set(pos.offset[1].max(0.0));
            }
        })
        .on_focus_change(move |s: &mut S, focused, tx| {
            let state = lens(s);
            state.editor.focused = focused;
            if !focused {
                state.editor.preedit.clear();
                state.editor.slash = None;
            }
            tx.instant();
        })
        .cursor(rune::Cursor::Text)
        .on_key(move |s: &mut S, event, tx| {
            if event.is_command('c') || event.is_command('x') {
                return crate::input::copy_selection(lens(s), tx, event.is_command('x'));
            }
            // ⌘⌃L: copy the link to the selected block, as the block menu's "Copy link to block".
            if event.mods.cmd && event.mods.ctrl && matches!(event.key, rune::Key::Command('l' | 'L')) {
                let state = lens(s);
                if let Some(Selection::Blocks(ids)) = state.editor.selection.clone() {
                    if let Some(id) = ids.first() {
                        if let Some(link) = crate::gutter::perform(state, id, &crate::gutter::MenuAct::CopyLink, tx.clock()) {
                            tx.copy(link);
                        }
                        tx.instant();
                        return true;
                    }
                }
            }
            if event.is_command('v') {
                lens(s).editor.paste_plain = event.mods.shift;
                tx.read_clipboard(move |s: &mut S, content, tx| {
                    lens(s).on_paste(content, tx);
                });
                return true;
            }
            if event.key == rune::Key::Escape {
                let state = lens(s);
                if state.editor.cover_reposition.take().is_some() {
                    tx.instant();
                    return true;
                }
            }
            let handled = crate::input::key(lens(s), event, tx.clock());
            if let Some(cell) = &lens(s).editor.table_cell { tx.focus(format!("table-input-{}-{}",cell.row,cell.col), false); }
            if lens(s).editor.link_prompt.is_some() {
                tx.focus("editor-link-input", false);
            }
            if handled {
                if let Some(menu) = &lens(s).editor.slash {
                    if let Some(command) = crate::menus::matches(&menu.query).get(menu.selected) {
                        tx.scroll_into_view_in(format!("slash-list-{}", menu.block), format!("slash-item-{}", command.kind));
                    }
                }
                tx.instant();
            }
            handled
        })
        .on_drop_files(move |s: &mut S, files, tx| {
            lens(s).on_drop_files(files, None, tx);
        })
        // Dragging from beside the blocks (the page's margins, below the last block) draws
        // Notion's selection rectangle; every block it touches gets selected.
        .drag_threshold(3.0)
        .on_drag(gutter_view::marquee_drag(marquee_root, lens))
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        // Fade the top/bottom edge only while content is hidden behind it.
        .scroll_edge_fade(24.0)
        .items_center()
        .child(
            col()
                .w_full()
                .items_center()
                .children(cover_row)
                .child(
            (if full_width {
                col().w_full()
            } else {
                col().w_full().max_w(M::CONTENT_MAX_WIDTH + M::SIDE_PADDING * 2.0)
            })
                .px(M::SIDE_PADDING)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    groups.len() + 1,
                    30.0,
                    move |_: &S, i| key_groups.get(i).and_then(|&j| keys.get(j)).map(|r| r.id.clone()).unwrap_or_else(|| "editor-bottom-space".into()).into(),
                    move |state: &S, group| {
                        let i = groups.get(group).copied().unwrap_or(build.len());
                        let render_one = |i: usize| {
                        if i < build.len() && build[i].kind == "collection_view" {
                            if let Some(embedded) = embed.and_then(|f| f(state, &build[i].id)) {
                                return rune::el()
                                    .key(format!("{root_key}:embed:{}", build[i].id))
                                    .w_full()
                                    .py(8.0)
                                    .child(embedded);
                            }
                        }
                        if i == build.len() {
                            let root = root_key.clone();
                            let mut bottom = rune::el().key("editor-bottom-space").w_full().h(bottom_height).on_background_press_tx(move |s: &mut S, tx| {
                                crate::input::click_below(lens(s), tx.clock());
                                tx.focus(root.clone(), false);
                                tx.instant();
                            });
                            if build.len() == 1 && !read_only {
                                bottom = bottom.child(
                                    row().key("empty-page-placeholder").w_full().inert().child(
                                        text("Press Enter to continue…")
                                            .font(page_typography.style("text"))
                                            .color(p.text_faint),
                                    ),
                                );
                            }
                            return bottom;
                        }
                        let row_selection = selection_for_row(&selection, &build, i);
                        let layout = if active_id.as_ref() == Some(&build[i].id) {
                            active_layout.as_ref()
                        } else {
                            None
                        };
                        let geometry = layout
                            .and_then(|l| l.single())
                            .map_or(0, |layout| Rc::as_ptr(layout) as usize);
                        let row_menu = slash.as_ref().filter(|m| m.block == build[i].id);
                        let gutter_menu = block_menu.as_ref().filter(|m| m.id == build[i].id || build[i].handle_for.as_ref() == Some(&m.id));
                        let row_drag = block_drag
                            .as_ref()
                            .filter(|d| d.target == build[i].id || d.source == build[i].id);
                        let row_link = link_prompt
                            .as_ref()
                            .filter(|prompt| prompt.block == build[i].id);
                        let row_mention = mention.as_ref().filter(|menu| menu.block == build[i].id);
                        let row_picker = icon_picker.as_ref().filter(|picker| picker.block == build[i].id);
                        // Image icons come from the host; whether one has loaded is part of the
                        // row's version so it redraws when the picture arrives.
                        let image = |icon: &str, owner: &str, size: f32| {
                            icon_hook.and_then(|f| f(state, icon, owner, size, p.dark))
                        };
                        let row_icon_owner = build[i].page_target.as_deref().unwrap_or(&build[i].id);
                        let image_ready = icon_view::image_size(&build[i])
                            .map(|(icon, size)| image(icon, row_icon_owner, size).is_some());
                        let crumb_icons = Rc::new(
                            build[i]
                                .crumbs
                                .iter()
                                .filter_map(|crumb| {
                                    let icon = crumb.icon.as_deref().filter(|icon| crate::icon::is_image(icon))?;
                                    Some(image(icon, &crumb.id, 16.0).is_some())
                                })
                                .collect::<Vec<_>>(),
                        );
                        let content_width = build[i].available_width(content_width);
                        let image_space = image_spaces.get(i).copied().flatten();
                        // An image block's picture: decode for the width it draws at (wide and
                        // full-width images need pixels beyond the text column), and load state
                        // is part of the row's version.
                        let picture_width = build[i].image.as_ref().map_or(content_width, |block| {
                            image_space.map_or(content_width, |space| space.decode_width(block))
                        });
                        let picture = build[i].image.as_ref().and_then(|block| {
                            image_hook.map(|f| f(state, &build[i].id, &block.source, picture_width))
                        });
                        // A resize in progress draws the dragged width.
                        let resizing = image_resize.as_ref().filter(|(id, _, _)| *id == build[i].id).map(|(_, _, w)| *w);
                        let captioning = image_caption.as_ref().filter(|(id, _)| *id == build[i].id).map(|(_, edit)| edit);
                        let picture_state = picture.as_ref().map(|picture| {
                            (image_view::state_key(picture), resizing.map(f32::to_bits), captioning.map(|edit| (edit.text.clone(), edit.anchor, edit.focus, edit.focused)))
                        });
                        // A file block's download state: part of the row's version too.
                        let file_state = build[i].file.as_ref().map(|_| {
                            file_hook.map_or(crate::HostFile::Idle, |f| f(state, &build[i].id))
                        });
                        // A file/PDF page, a file's Quick Look preview or a video's thumbnail
                        // from the host's picture hook, drawn above the line.
                        let first_page = build[i].file.as_ref().and_then(|file| {
                            let source = file.preview_source()?;
                            image_hook.map(|f| f(state, &build[i].id, source, content_width))
                        });
                        // A web bookmark's favicon and cover picture, and a generic embed's
                        // site favicon, through the same host image loader as pictures.
                        let bookmark_icon = build[i].bookmark_icon.as_deref().and_then(|source| {
                            let owner = format!("{}:bookmark-icon", build[i].id);
                            image_hook.map(|f| f(state, &owner, source, 20.0))
                        });
                        let bookmark_cover = build[i].bookmark_cover.as_deref().and_then(|source| {
                            let owner = format!("{}:bookmark-cover", build[i].id);
                            image_hook.map(|f| f(state, &owner, source, 200.0))
                        });
                        let embed_icon = (build[i].kind == "embed")
                            .then(|| build[i].url.as_deref().and_then(blocks::favicon_url))
                            .flatten()
                            .and_then(|source| {
                                let owner = format!("{}:embed-icon", build[i].id);
                                image_hook.map(|f| f(state, &owner, &source, 20.0))
                            });
                        let link_state = (
                            bookmark_icon.as_ref().map(image_view::state_key),
                            bookmark_cover.as_ref().map(image_view::state_key),
                            embed_icon.as_ref().map(image_view::state_key),
                        );
                        let space = blocks::spacing(
                            i.checked_sub(1).map(|j| build[j].kind.as_str()),
                            &build[i].kind,
                            build.get(i + 1).map(|r| r.kind.as_str()),
                        );
                        let row_version = (
                            format!("{:?}{:?}{:?}", build[i], space, page_typography),
                            format!("{:?}", row_selection),
                            format!("{:?}{}", row_menu, code_menu.as_deref() == Some(build[i].id.as_str())),
                            format!("{:?}{:?}", gutter_menu, row_drag),
                            format!("{:?}{}", row_link, toolbar_color && layout.is_some()),
                            format!("{:?}{:?}{:?}{:?}{:?}{:?}{:?}", row_mention, image_ready, crumb_icons, picture_state, file_state.as_ref().map(file_view::state_key), first_page.as_ref().map(image_view::state_key), link_state),
                            format!("{:?}", table_cell.as_ref().filter(|c| c.table == build[i].id)),
                            table_ui.version(&build[i].id),
                            read_only,
                            p.dark,
                            format!("{geometry}-{:?}-{:?}-{}", scale.to_bits(), content_width.to_bits(), viewport_width.to_bits()),
                        );
                        let rendered = rune::memo(
                            format!("{root_key}:row:{}:{}", build[i].id, occurrence.get(i).copied().unwrap_or(0)),
                            row_version,
                            || {
                                let content = block_view(
                                    &build[i],
                                    space,
                                    p,
                                    page_typography,
                                    lens,
                                    read_only,
                                    &row_selection,
                                    layout,
                                    scale,
                                    &root_key,
                                    &slash,
                                    &table_ui,
                                    content_width,
                                    image_space,
                                    &code_menu,
                                    &image,
                                    picture.as_ref().map(|picture| (picture, resizing, captioning)),
                                    file_state.as_ref().map(|state| (state, first_page.as_ref())),
                                    bookmark_icon.as_ref(),
                                    bookmark_cover.as_ref(),
                                    embed_icon.as_ref(),
                                    row_headings.as_slice(),
                                );
                                let content = toolbar_view::wrap(
                                    content,
                                    &build[i],
                                    p,
                                    lens,
                                    &row_selection,
                                    layout,
                                    scale,
                                    &root_key,
                                    &link_prompt,
                                    toolbar_color,
                                );
                                let content =
                                    mention_view::wrap(content, &build[i], p, lens, &mention);
                                gutter_view::wrap(
                                    content,
                                    &build[i],
                                    space,
                                    p,
                                    lens,
                                    read_only,
                                    &root_key,
                                    &block_menu,
                                    &block_drag,
                                    matches!(&row_selection, Some(Selection::Blocks(ids)) if ids.contains(&build[i].id)),
                                    menus_at_root,
                                )
                            },
                        );
                        if i == 0 {
                            let properties = properties.and_then(|f| f(state, &build[i].id));
                            let picker = row_picker
                                .filter(|_| !read_only)
                                .map(|picker| icon_view::picker_overlay(&build[i], picker, p, lens, icon_hook, &root_key));
                            if properties.is_some() || picker.is_some() {
                                return col().w_full().child(rendered).children(properties).children(picker);
                            }
                        }
                        rendered
                        };
                        if i < build.len() && containers::group_end(&build[i]).is_some() {
                            let callout_icon = |r: &Row| {
                                let image = |icon: &str, owner: &str, size: f32| icon_hook.and_then(|f| f(state, icon, owner, size, p.dark));
                                let picker = icon_picker.as_ref().filter(|picker| picker.block == r.id).map(|picker| (picker, icon_hook));
                                icon_view::callout_icon(r, p, lens, read_only, &image, &root_key, picker)
                            };
                            containers::render(&build, i, &render_one, p, lens, &selection, &callout_icon, &block_drag, content_width, &column_resize, read_only)
                        } else { render_one(i) }
                    },
                )
                .virtual_rows_version(version),
                ),
        );
    let toc = toc_float::overlay(editor, records, headings.as_slice(), p, cx, lens);
    // The rectangle sits over the scroller, not inside it: the block column is a growth
    // stack, which must be the scroller's only child, or the page jumps while dragging.
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        // Rune hands pastes to the root's handler; this column is the root when the editor is.
        .on_paste_content(move |s: &mut S, content, tx| {
            lens(s).on_paste(content, tx);
        })
        .child(document)
        .children(marquee.map(El::raise))
        .children(toc)
}

#[cfg(test)]
mod tests;
