//! Table of contents block: lists the page's headings (including headings inside
//! columns and closed toggles) in document order. Clicking an entry scrolls the page
//! so the heading sits near the top, opening any closed toggle around it first.
use super::*;
use notion_model::Block;

/// One heading of the page (`header` through `header_4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Heading {
    pub id: String,
    pub text: String,
    /// 0..=3 for H1..H4.
    pub level: u8,
}

/// A heading ready to draw: its depth relative to the shallowest heading present.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub id: String,
    pub text: String,
    pub depth: usize,
}

const TOC_FONT: f32 = 14.0;
const TOC_LINE_HEIGHT: f32 = 18.2;
const TOC_ROW_HEIGHT: f32 = 30.2;
const TOC_INDENT: f32 = 24.0;
const TOC_PADDING: f32 = 8.0;
const SCROLL_TOP: f32 = 80.0;

fn heading_level(kind: &str) -> Option<u8> {
    match kind {
        "header" => Some(0),
        "sub_header" => Some(1),
        "sub_sub_header" => Some(2),
        "header_4" => Some(3),
        _ => None,
    }
}

fn heading_text(block: Block<'_>) -> String {
    let text = block
        .crdt()
        .map(|crdt| crdt.visible_text())
        .unwrap_or_else(|_| block.title());
    text.trim().to_owned()
}

/// All headings of the page in document order, walking the record tree (so headings
/// inside columns, callouts and closed toggles are included). Nested pages are not
/// descended into, and the page title is excluded.
pub(crate) fn headings(records: &RecordMap, page_id: &str) -> Vec<Heading> {
    fn descend(
        records: &RecordMap,
        parent: Block<'_>,
        visited: &mut FxHashSet<String>,
        out: &mut Vec<Heading>,
    ) {
        for id in parent.content_ids() {
            if !visited.insert(id.to_owned()) {
                continue;
            }
            let Some(block) = records.block(id) else { continue };
            if !block.alive() {
                visited.remove(id);
                continue;
            }
            let kind = block.block_type();
            if let Some(level) = heading_level(kind) {
                out.push(Heading { id: id.to_owned(), text: heading_text(block), level });
            }
            if kind == "page" || kind == "link_to_page" || kind == "alias" {
                visited.remove(id);
                continue;
            }
            if kind == "transclusion_reference" {
                if let Some(source_id) = block.format()["transclusion_reference_pointer"]["id"]
                    .as_str()
                    .or_else(|| block.value()["transclusion_reference_pointer"]["id"].as_str())
                    && let Some(source) = records.block(source_id)
                    && visited.insert(source.id.to_owned())
                {
                    descend(records, source, visited, out);
                    visited.remove(source.id);
                }
                visited.remove(id);
                continue;
            }
            descend(records, block, visited, out);
            visited.remove(id);
        }
    }
    let mut out = Vec::new();
    if let Some(page) = records.block(page_id) {
        let mut visited = FxHashSet::default();
        visited.insert(page_id.to_owned());
        descend(records, page, &mut visited, &mut out);
    }
    out
}

/// Heading entries with depths relative to the shallowest heading level present
/// (H1/H2/H3 with no H1 start at depth 0).
pub(crate) fn entries(headings: &[Heading]) -> Vec<Entry> {
    let base = headings.iter().map(|h| h.level).min().unwrap_or(0);
    headings
        .iter()
        .map(|h| Entry {
            id: h.id.clone(),
            text: h.text.clone(),
            depth: h.level.saturating_sub(base) as usize,
        })
        .collect()
}

/// Notion's muted grey in the editor: a touch lighter than the chrome's muted
/// text in light mode, matching Notion's measured rgb(125, 122, 117).
pub(crate) fn muted(p: &Pal) -> rune::Color {
    if p.dark { p.text_muted } else { p.text_faint }
}

fn ink(block_color: &str, p: &Pal) -> rune::Color {
    match block_color {
        "" | "default" | "gray" => muted(p),
        color if color.ends_with("_background") => muted(p),
        color => p.notion_color(color),
    }
}

/// The table of contents block itself. Draws no editable text and no caret.
pub(super) fn view<S: 'static>(
    r: &Row,
    space: (f32, f32),
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    headings: &[Heading],
    content_width: f32,
) -> El {
    let entries = entries(headings);
    let color = ink(&r.block_color, p);
    let underline = p.text.alpha(if p.dark { 0.12 } else { 0.16 });
    let mut box_el = col()
        .key(format!("toc-{}", r.id))
        .w_full()
        .padding(TOC_PADDING);
    if entries.is_empty() {
        box_el = box_el.child(
            text("Add headings to create a table of contents.")
                .key(format!("toc-hint-{}", r.id))
                .font(rune::TextStyle::new(TOC_FONT, 400.0).lh(TOC_LINE_HEIGHT))
                .color(muted(p)),
        );
    } else {
        let mut list = col().w_full();
        for entry in entries {
            let indent = entry.depth as f32 * TOC_INDENT;
            let available = (content_width - TOC_PADDING * 2.0 - indent - 4.0).max(80.0);
            let label = row()
                .w_fit()
                .max_w(available)
                .border_sides([0.0, 0.0, 1.0, 0.0], underline)
                .child(
                    text(entry.text.clone())
                        .font(rune::TextStyle::new(TOC_FONT, 400.0).lh(TOC_LINE_HEIGHT))
                        .color(color)
                        .wrap(),
                );
            let target = entry.id.clone();
            let item = row()
                .key(format!("toc-item-{}", entry.id))
                .w_full()
                .min_h(TOC_ROW_HEIGHT)
                .py(6.0)
                .pl(indent + 2.0)
                .pr(2.0)
                .radius(4.0)
                .hover_fill(p.hover)
                .cursor(rune::Cursor::Pointer)
                .child(label)
                .on_press_tx(move |s: &mut S, tx| {
                    let mut state = lens(s);
                    go_to_heading(&mut state, &target);
                    tx.request_poll();
                    tx.instant();
                });
            list = list.child(item);
        }
        box_el = box_el.child(list);
    }
    col().w_full().pt(space.0).pb(space.1).child(box_el)
}

/// Scroll the page to heading `id`, opening closed toggles around it. Leaves the
/// caret and selection untouched, as Notion's table of contents does.
pub(crate) fn go_to_heading(state: &mut EditorMut<'_>, id: &str) {
    let page = state.editor.page_id().to_owned();
    let mut closed = Vec::new();
    let mut at = state
        .records
        .block(id)
        .and_then(|b| b.parent_id())
        .map(str::to_owned);
    for _ in 0..64 {
        let Some(parent) = at else { break };
        if parent == page {
            break;
        }
        let Some(block) = state.records.block(&parent) else { break };
        if (block.block_type() == "toggle" || block.format()["toggleable"].as_bool() == Some(true))
            && !state.env.toggles_open.contains(&parent)
        {
            closed.push(parent.clone());
        }
        at = block.parent_id().filter(|p| *p != block.id).map(str::to_owned);
    }
    for toggle in closed.into_iter().rev() {
        state.editor.set_toggle(toggle, true);
    }
    state.editor.scroll_to_block(id);
}

/// Resolves a pending [`Editor::scroll_to_block`] after layout: once the heading is
/// mounted (or its group's virtual row is in the list), scroll its text to sit
/// [`SCROLL_TOP`] points below the viewport's top. Retries while a toggle is opening.
pub(crate) fn poll_scroll<S: 'static>(
    editor: &mut Editor,
    tx: &mut rune::Tx,
    lens: fn(&mut S) -> EditorMut<'_>,
) {
    let Some((id, tries)) = editor.pending_scroll_to.borrow_mut().take() else {
        return;
    };
    let scroller = format!("editor-scroll-{}", editor.page_id);
    let text_key = format!("text-{id}");
    tx.read_layout(text_key.clone(), move |s: &mut S, rect, tx| {
        if let Some([_, y, _, _]) = rect {
            let state = lens(s);
            let top = state.editor.viewport[1];
            let content = y - top + state.editor.scroll_y();
            tx.scroll_to_y(scroller.clone(), (content - SCROLL_TOP).max(0.0));
            tx.instant();
            return;
        }
        let state = lens(s);
        let page = state.editor.page_id().to_owned();
        let rows = super::flatten(state.records, &page, &state.env.toggles_open);
        let Some(index) = rows.iter().position(|r| r.id == id) else {
            if tries < 6 {
                *state.editor.pending_scroll_to.borrow_mut() = Some((id.clone(), tries + 1));
                tx.request_poll();
            }
            return;
        };
        let wrapped: Vec<std::rc::Rc<super::Row>> =
            rows.iter().cloned().map(std::rc::Rc::new).collect();
        let groups = super::containers::groups(&wrapped);
        let group_start = groups
            .iter()
            .copied()
            .take_while(|&g| g <= index)
            .last()
            .unwrap_or(0);
        let group_key = rows[group_start].id.clone();
        // Bring the virtual row (callout, toggle, column group) into layout first, then
        // on the next poll place the heading's own text exactly at SCROLL_TOP.
        if tries < 6 {
            *state.editor.pending_scroll_to.borrow_mut() = Some((id.clone(), tries + 1));
            tx.request_poll();
        }
        tx.scroll_key_to(format!("{group_key}/{text_key}"), SCROLL_TOP);
    });
}