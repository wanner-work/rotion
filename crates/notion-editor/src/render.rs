//! Flatten the visible document and render its mounted rows.
mod blocks;
mod text_view;
use crate::input::Selection;
use crate::{Editor, EditorEffect, EditorEnv, EditorMut};
use blocks::block_view;
use notion_model::{Block, Mark, RecordMap, Segment};
use notion_ui::{EditorMetrics as M, Pal, TextStyles as T};
use rune::{El, GrowthSpec, ScrollSpec, Span, col, el, rich, row, text};
use rustc_hash::FxHashSet;
use std::rc::Rc;
use text_view::editable_text;
pub(crate) use text_view::pick_drag;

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
        "code" => T::CODE,
        _ => T::BODY,
    }
}
fn placeholder_for(kind: &str, focused: bool) -> &'static str {
    match kind {
        "page_title" => "New page",
        "header" => "Heading 1",
        "sub_header" => "Heading 2",
        "sub_sub_header" => "Heading 3",
        "bulleted_list" | "numbered_list" => "List",
        "toggle" => "Toggle",
        "quote" => "Empty quote",
        "text" if focused => "Press / to insert blocks",
        "to_do" if focused => "Type @ to assign or add a due date",
        _ => " ",
    }
}

#[derive(Clone, Debug)]
struct Row {
    id: String,
    kind: String,
    depth: usize,
    number: usize,
    open: bool,
    checked: bool,
    icon: Option<String>,
    cover: bool,
    segments: Vec<Segment>,
    url: Option<String>,
    cells: Vec<Vec<String>>,
    block_color: String,
    language: String,
}

fn segments(block: Block<'_>, records: &RecordMap) -> Vec<Segment> {
    let mut parts = block
        .crdt()
        .map(|c| c.segments())
        .unwrap_or_else(|_| block.title_segments());
    for part in &mut parts {
        for mark in &part.marks {
            match mark {
                Mark::Page { id, .. } => {
                    if let Some(page) = records.block(id) {
                        let title = page.title();
                        if !title.is_empty() {
                            part.text = title;
                        }
                    }
                }
                Mark::User(id) => {
                    if let Some(user) = records.get("notion_user", id) {
                        if let Some(name) = user.value["name"].as_str() {
                            part.text = name.to_owned();
                        }
                    }
                }
                Mark::Date(value) => {
                    if let Some(date) = value["start_date"].as_str() {
                        part.text = date.to_owned();
                    }
                }
                _ => {}
            }
        }
    }
    parts
}
fn row_data(block: Block<'_>, records: &RecordMap, depth: usize, number: usize, open: bool) -> Row {
    let url = ["source", "link", "url"]
        .iter()
        .find_map(|name| block.properties()[name][0][0].as_str())
        .map(str::to_owned);
    let cells = if block.block_type() == "table" {
        block
            .content_ids()
            .filter_map(|id| records.block(id))
            .filter(|row| row.alive())
            .map(|row| {
                row.properties()["cells"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|cell| {
                        notion_model::parse_segments(cell)
                            .iter()
                            .map(|s| s.text.as_str())
                            .collect()
                    })
                    .collect()
            })
            .collect()
    } else {
        Vec::new()
    };
    Row {
        id: block.id.to_owned(),
        kind: block.block_type().to_owned(),
        depth,
        number,
        open,
        checked: block.checked(),
        icon: block.icon().map(str::to_owned),
        cover: block.cover().is_some(),
        segments: segments(block, records),
        url,
        cells,
        block_color: block.format()["block_color"]
            .as_str()
            .unwrap_or("default")
            .to_owned(),
        language: block.properties()["language"][0][0]
            .as_str()
            .unwrap_or("Plain text")
            .to_owned(),
    }
}
fn flatten(records: &RecordMap, page_id: &str, toggles: &FxHashSet<String>) -> Vec<Row> {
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
        toggles: &FxHashSet<String>,
        visited: &mut FxHashSet<String>,
        out: &mut Vec<Row>,
    ) {
        let mut number = 0;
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
            let open = toggles.contains(id);
            out.push(row_data(block, records, depth, number, open));
            // Nested pages and special container blocks are not part of this page's visible text.
            if kind != "page"
                && kind != "table"
                && kind != "column_list"
                && kind != "transclusion_container"
                && (kind != "toggle" || open)
            {
                children(
                    records,
                    block,
                    depth.saturating_add(1),
                    toggles,
                    visited,
                    out,
                );
            }
        }
    }
    children(records, page, 0, toggles, &mut visited, &mut rows);
    rows
}
pub(crate) fn visible_ids(
    records: &RecordMap,
    page_id: &str,
    toggles: &FxHashSet<String>,
) -> Vec<String> {
    flatten(records, page_id, toggles)
        .into_iter()
        .map(|r| r.id)
        .collect()
}
fn selection_for_row(sel: &Option<Selection>, rows: &[Row], index: usize) -> Option<Selection> {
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
    let len: usize = rows[index].segments.iter().map(|s| s.text.len()).sum();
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
fn number_label(n: usize, depth: usize) -> String {
    match depth % 3 {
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
        let mut span = Span::new(start, end);
        for mark in &part.marks {
            span = match mark {
                Mark::Bold => span.bold(),
                Mark::Italic => span.italic(),
                Mark::Underline | Mark::Link(_) => span.underline(p.text_muted),
                Mark::Code => span.mono().bg(p.hover, 2.0),
                Mark::Color(name) if name.ends_with("_background") => {
                    span.bg(p.notion_color(name), 0.0)
                }
                Mark::Color(name) => span.color(p.notion_color(name)),
                Mark::Page { .. } | Mark::User(_) | Mark::Date(_) => span.bg(p.hover, 2.0),
                _ => span,
            };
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
    rich(content, spans)
        .strikes(strikes)
        .font(style)
        .color(if empty { p.text_faint } else { p.text })
        .wrap()
        .grow(1.0)
        .shrink()
}
pub(crate) fn view<S: 'static>(
    editor: &Editor,
    records: &RecordMap,
    env: &EditorEnv<'_>,
    pal: &Pal,
    cx: &mut rune::Cx<S>,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let mut data = flatten(records, &editor.page_id, env.toggles_open);
    if let Some(page) = data.first_mut() {
        page.kind = "page_title".into();
    }
    let mut painted_selection = editor.selection.clone();
    if !editor.preedit.is_empty() {
        if let Some(Selection::Text {
            block,
            anchor,
            focus,
        }) = &editor.selection
        {
            if let Some(row) = data.iter_mut().find(|r| &r.id == block) {
                let start = (*anchor).min(*focus);
                let end = (*anchor).max(*focus);
                row.segments = display_preedit(&row.segments, start, end, &editor.preedit);
                painted_selection = Some(Selection::caret(
                    block.clone(),
                    start + editor.preedit_cursor,
                ));
            }
        }
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    for r in &data {
        r.id.hash(&mut hash);
        r.open.hash(&mut hash);
        r.checked.hash(&mut hash);
        if let Some(b) = records.block(&r.id) {
            format!("{:?}", b.value()).hash(&mut hash);
        }
    }
    format!("{:?}", editor.selection).hash(&mut hash);
    format!("{:?}", editor.slash).hash(&mut hash);
    editor.preedit.hash(&mut hash);
    editor.focused.hash(&mut hash);
    let version = hash.finish();
    let scale = cx.env().scale;
    let active_id = match &editor.selection {
        Some(Selection::Text { block, .. }) => Some(block.clone()),
        Some(Selection::Cross { focus_block, .. }) => Some(focus_block.clone()),
        _ => None,
    };
    let active_layout = if let Some(block) = &active_id {
        if let Some(index) = data.iter().position(|r| &r.id == block) {
            let epoch = rune::text::measure::with_text_system(|ts| ts.layout_epoch());
            let mut cache = editor.layouts.borrow_mut();
            for r in &data[index.saturating_sub(1)..(index + 2).min(data.len())] {
                let style = style_for(&r.kind);
                let (content, spans, _) = text_data(
                    &r.segments,
                    placeholder_for(&r.kind, editor.focused && &r.id == block),
                    pal,
                );
                let width = cx
                    .layout_size(&format!("text-{}", r.id))
                    .map(|s| s[0])
                    .unwrap_or(M::CONTENT_MAX_WIDTH - r.depth as f32 * M::LIST_INDENT)
                    .max(1.0);
                let mut h = std::collections::hash_map::DefaultHasher::new();
                content.hash(&mut h);
                format!("{:?}{:?}", spans, style).hash(&mut h);
                width.to_bits().hash(&mut h);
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
                                Some(rune::text::measure::wrap_width_px(width, scale)),
                                rune::text::RichLayoutOptions::new(),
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
    let selection = if editor.focused {
        painted_selection
    } else {
        match painted_selection {
            Some(Selection::Blocks(_)) => painted_selection,
            _ => None,
        }
    };
    let slash = editor.slash.clone();
    let document_key = format!("editor-scroll-{}", editor.page_id);
    let root_key = document_key.clone();
    let layout_key = document_key.clone();
    let scroll_value = editor.scroll_y.clone();
    let pending_scroll = editor.pending_scroll.clone();
    let pending_for_watch = pending_scroll.clone();
    let pending_focus = editor.pending_focus.clone();
    let rows = Rc::new(data);
    let keys = rows.clone();
    let build = rows.clone();
    let p = Pal::new(pal.dark);
    let read_only = env.read_only;
    col()
        .key(document_key)
        .focusable(true)
        .on_layout_tx(move |s: &mut S, rect, tx| {
            lens(s).editor.viewport = rect;
            if let Some(y) = pending_scroll.take() {
                tx.scroll_to_y(layout_key.clone(), y);
            }
            if pending_focus.take() {
                tx.focus(layout_key.clone(), false);
            }
            tx.live_only();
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
            let handled = crate::input::key(lens(s), event, tx.clock());
            if handled {
                tx.instant();
            }
            handled
        })
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .items_center()
        .child(
            col()
                .w_full()
                .max_w(M::CONTENT_MAX_WIDTH + M::SIDE_PADDING * 2.0)
                .px(M::SIDE_PADDING)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    rows.len(),
                    30.0,
                    move |_: &S, i| keys[i].id.clone().into(),
                    move |_: &S, i| {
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
                        let row_version = (
                            format!("{:?}", build[i]),
                            format!("{:?}", row_selection),
                            format!("{:?}", row_menu),
                            read_only,
                            p.dark,
                            geometry,
                            scale.to_bits(),
                        );
                        rune::memo(
                            format!("{root_key}:row:{}", build[i].id),
                            row_version,
                            || {
                                block_view(
                                    &build[i],
                                    p,
                                    lens,
                                    read_only,
                                    &row_selection,
                                    layout,
                                    scale,
                                    &root_key,
                                    &slash,
                                )
                            },
                        )
                    },
                )
                .virtual_rows_version(version),
        )
}

#[cfg(test)]
mod tests;
