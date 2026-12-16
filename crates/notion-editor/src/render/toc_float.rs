//! Floating table of contents: a minimal stack of dashes at the right edge of the
//! page (`page.format.page_floating_table_of_contents`), one per heading with the
//! current section dark; hovering opens a card listing the headings.
use super::*;
use crate::render::toc_view::{self, Entry};
use notion_ui::style::HOVER_FADE;
use rune::{Color, Shadow};

/// The floating table of contents' hover card and the cached heading positions.
#[derive(Default)]
pub(crate) struct State {
    pub page: String,
    pub hover: bool,
    /// Content-space y of each heading's text, kept while rows unmount.
    pub offsets: FxHashMap<String, f32>,
}

const RIGHT: f32 = 23.0;
const TOP: f32 = 130.0;
const DASH_H: f32 = 2.0;
const PITCH: f32 = 14.0;
const STACK_W: f32 = 28.0;
const CARD_W: f32 = 232.0;
const CARD_GAP: f32 = 10.0;
const CARD_PAD: f32 = 12.0;
const CARD_ROW_H: f32 = 25.0;
const CARD_INDENT: f32 = 12.0;

/// Whether the dashes have enough clear space right of the text column. With a
/// 708 pt column centred in a viewport, the dashes start 39 pt from the right edge;
/// 906 pt is the width where the gap to the column is ~60 pt.
const MIN_VIEWPORT_WIDTH: f32 = M::CONTENT_MAX_WIDTH + M::SIDE_PADDING * 2.0 + 6.0;

pub(crate) fn wide_enough(viewport_width: f32) -> bool {
    viewport_width.is_finite() && viewport_width >= MIN_VIEWPORT_WIDTH
}

/// Shown when the page's setting is not `off`, the page has at least two headings,
/// and the viewport leaves room beside the text column.
pub(crate) fn visible_for(records: &RecordMap, page_id: &str, heading_count: usize, viewport_width: f32) -> bool {
    notion_model::actions::page_floating_toc(records, page_id)
        && heading_count >= 2
        && wide_enough(viewport_width)
}

/// The current heading index: the last heading whose text top is above the
/// viewport's top plus a third of its height.
pub(crate) fn current_section(
    entries: &[Entry],
    offsets: &FxHashMap<String, f32>,
    scroll: f32,
    viewport_height: f32,
) -> Option<usize> {
    let threshold = scroll + viewport_height / 3.0;
    let mut best: Option<(usize, f32)> = None;
    for (index, entry) in entries.iter().enumerate() {
        let Some(&y) = offsets.get(&entry.id) else { continue };
        if y <= threshold && best.is_none_or(|(_, best_y)| y >= best_y) {
            best = Some((index, y));
        }
    }
    best.map(|(index, _)| index)
}

pub(crate) fn overlay<S: 'static>(
    editor: &Editor,
    records: &RecordMap,
    headings: &[toc_view::Heading],
    p: &Pal,
    cx: &mut rune::Cx<S>,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> Option<El> {
    let page = editor.page_id().to_owned();
    // Reading the scroller's rect makes the view re-run once layout has its size
    // (first frame, resizes) so the overlay mounts with the right right-edge position.
    let scroller_key = format!("editor-scroll-{page}");
    let viewport = cx
        .layout(&scroller_key)
        .filter(|rect| rect[2] > 0.0 && rect[3] > 0.0)
        .unwrap_or(editor.viewport);
    let viewport_width = viewport[2];
    if !visible_for(records, &page, headings.len(), viewport_width) {
        let mut state = editor.toc_float.borrow_mut();
        state.hover = false;
        return None;
    }
    let entries = toc_view::entries(headings);
    let scroll = editor.scroll_y.get();
    let top = viewport[1];
    let mut updates = Vec::new();
    for heading in headings {
        let key = format!("text-{}", heading.id);
        if let Some(rect) = cx.window_layout(&key) {
            updates.push((heading.id.clone(), rect[1] - top + scroll));
        }
    }
    let current = {
        let mut state = editor.toc_float.borrow_mut();
        if state.page != page {
            state.page.clone_from(&page);
            state.offsets.clear();
            state.hover = false;
        }
        for (id, y) in updates {
            state.offsets.insert(id, y);
        }
        let current = current_section(&entries, &state.offsets, scroll, viewport[3]);
        (current, state.hover)
    };
    let (current, hover) = current;
    let count = entries.len();
    let stack_h = (count.saturating_sub(1) as f32 * PITCH + DASH_H).max(DASH_H);
    let max_card_h = (viewport[3] * 0.6).min(480.0).max(CARD_PAD * 2.0 + CARD_ROW_H);
    let card_h = (CARD_PAD * 2.0 + count as f32 * CARD_ROW_H).min(max_card_h);
    let wrapper_x = viewport_width - RIGHT - 16.0 - if hover { CARD_W + CARD_GAP } else { 0.0 };
    let wrapper_w = STACK_W + if hover { CARD_W + CARD_GAP } else { 0.0 };
    let wrapper_h = if hover { card_h.max(stack_h) + 2.0 } else { stack_h };
    let stack_x = if hover { CARD_W + CARD_GAP } else { 0.0 };

    let mut el = col()
        .key("toc-float")
        .absolute(wrapper_x, TOP)
        .w(wrapper_w)
        .h(wrapper_h)
        .on_hover_change(move |s: &mut S, on, tx| {
            let state = lens(s);
            let mut floating = state.editor.toc_float.borrow_mut();
            if floating.hover != on {
                floating.hover = on;
                tx.instant();
            }
        })
        // Above the page, but inside the editor's layers: the page menu and other app
        // popovers must still cover it (`raise` would paint it over them).
        .paint_order(1);

    if hover {
        let card = card(&entries, current, p, lens, card_h);
        el = el.child(card.absolute(0.0, 0.0));
    }
    for (index, entry) in entries.iter().enumerate() {
        let width = (16.0 - 4.0 * entry.depth as f32).max(8.0);
        let x = stack_x + 16.0 + 4.0 * entry.depth as f32 - width;
        let color = if current == Some(index) {
            p.text
        } else {
            p.text.alpha(if p.dark { 0.16 } else { 0.11 })
        };
        el = el.child(el_stack_dash(entry, index, x, width, color, lens));
    }
    Some(el)
}

fn el_stack_dash<S: 'static>(
    entry: &Entry,
    index: usize,
    x: f32,
    width: f32,
    color: Color,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let id = entry.id.clone();
    el()
        .key(format!("toc-float-dash-{}", entry.id))
        .absolute(x, index as f32 * PITCH)
        .size(width, DASH_H)
        .radius(2.0)
        .fill(color)
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(move |s: &mut S, tx| {
            let mut state = lens(s);
            let mut floating = state.editor.toc_float.borrow_mut();
            floating.hover = false;
            drop(floating);
            toc_view::go_to_heading(&mut state, &id);
            tx.request_poll();
            tx.instant();
        })
}

fn card<S: 'static>(
    entries: &[Entry],
    current: Option<usize>,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    height: f32,
) -> El {
    let list_h = (height - CARD_PAD * 2.0).max(CARD_ROW_H);
    let ring = p.text.alpha(if p.dark { 0.10 } else { 0.07 });
    let shadow_strong = if p.dark { 0.32 } else { 0.05 };
    let shadow_soft = if p.dark { 0.24 } else { 0.027 };
    let mut list = col().w_full();
    for (index, entry) in entries.iter().enumerate() {
        let indent = entry.depth as f32 * CARD_INDENT;
        let color = if current == Some(index) { p.accent } else { toc_view::muted(p) };
        let target = entry.id.clone();
        let item = row()
            .key(format!("toc-float-item-{}", entry.id))
            .w_full()
            .h(CARD_ROW_H)
            .pl(4.0 + indent)
            .pr(4.0)
            .center_y()
            .radius(6.0)
            .hover_fill(p.hover)
            .hover_motion(HOVER_FADE, HOVER_FADE)
            .cursor(rune::Cursor::Pointer)
            .child(
                text(entry.text.clone())
                    .font(T::CHROME)
                    .color(color)
                    .truncate()
                    .grow(1.0),
            )
            .on_press_tx(move |s: &mut S, tx| {
                let mut state = lens(s);
                let mut floating = state.editor.toc_float.borrow_mut();
                floating.hover = false;
                drop(floating);
                toc_view::go_to_heading(&mut state, &target);
                tx.request_poll();
                tx.instant();
            });
        list = list.child(item);
    }
    let list = col()
        .key("toc-float-list")
        .w_full()
        .h(list_h)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(8.0)
        .child(list);
    col()
        .key("toc-float-card")
        .w(CARD_W)
        .h(height)
        .radius(14.0)
        .fill(p.surface)
        .border(1.0, ring)
        .box_shadow(Shadow { y: 20.0, blur: 24.0, color: Color::BLACK.alpha(shadow_strong), ..Shadow::default() })
        .box_shadow(Shadow { y: 5.0, blur: 8.0, color: Color::BLACK.alpha(shadow_soft), ..Shadow::default() })
        .pt(CARD_PAD)
        .px(CARD_PAD)
        .pb(CARD_PAD)
        .child(list)
}