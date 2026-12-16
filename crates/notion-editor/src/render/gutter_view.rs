//! Hover gutter, block menu, and drop indicator.
use super::*;
use crate::gutter::{self, BlockDrag, BlockMenu, DropSide, MenuSection};

/// The x to hit-test a block drag at, and whether the pointer is over the text column.
/// Like Notion, only the pointer's height picks the drop target: beside the column (in the
/// margin left of the handles, or right of the text) the block at that height is probed at
/// the column's middle, which also reaches rows inside callouts and quotes.
/// `content_width` is the page's effective text column width (`page_content_width`).
pub(crate) fn drag_probe_x(viewport: [f32; 4], x: f32, content_width: f32) -> (f32, bool) {
    let width = content_width.clamp(0.0, viewport[2].max(0.0));
    let middle = viewport[0] + viewport[2] / 2.0;
    let (left, right) = (middle - width / 2.0, middle + width / 2.0);
    if viewport[2] <= 0.0 || (left..right).contains(&x) {
        (x, true)
    } else {
        (middle, false)
    }
}

pub(crate) fn pick_block<S: 'static>(
    tx: &mut rune::Tx,
    root: String,
    point: [f32; 2],
    source: String,
    lens: fn(&mut S) -> EditorMut<'_>,
    viewport: [f32; 4],
    content_width: f32,
) {
    let (probe_x, over_column) = drag_probe_x(viewport, point[0], content_width);
    tx.elements_at_in(root, probe_x, point[1], move |s: &mut S, picked, tx| {
        let state = lens(s);
        if !state
            .editor
            .block_drag
            .as_ref()
            .is_some_and(|d| d.source == source)
        {
            return;
        }
        let ids = super::block_ids(
            state.records,
            state.editor.page_id(),
            &state.env.toggles_open,
        );
        // Rows nested in a toggle, callout or quote carry only their memo key
        // (`<root>:row:<id>:<n>`); top-level rows are keyed by their id. Topmost first, so
        // the innermost row under the pointer wins over the group around it.
        let sources = gutter::targets(&state, &source);
        let row_id = |key: &'_ str| -> Option<String> {
            let key = key.strip_prefix("callout-box-").unwrap_or(key);
            let id = match key.rsplit_once(":row:") {
                Some((_, rest)) => rest.rsplit_once(':').map_or(rest, |(id, _)| id),
                None => key,
            };
            ids.iter().any(|v| v == id).then(|| id.to_owned())
        };
        // The margin addresses the whole callout; inside it the nearest line wins.
        let hit = picked.iter().filter_map(|p| {
            let key = p.key()?;
            let id = row_id(key)?;
            // Virtual rows replace the outer key with the block id.
            let boxed = key.starts_with("callout-box-") || (key == id && state.records.block(&id)
                .is_some_and(|b| b.block_type() == "callout" && b.content_ids().next().is_some()));
            Some((id, p.rect(), boxed))
        }).min_by_key(|(_, _, boxed)| *boxed == over_column);
        if let Some((target, rect, boxed)) = hit
            && !sources.iter().any(|id| within(state.records, &target, id))
        {
            // Nesting into blocks that take children (text, lists, to-dos, toggles, toggle
            // headings, callouts and quotes) when the pointer is clearly right of the target's
            // text start, or over an empty toggle's "drop blocks inside" hint; anywhere else
            // the drop goes between blocks, as in Notion. Beside the column it never nests.
            let block = state.records.block(&target);
            let container = block.is_some_and(|b| {
                matches!(
                    b.block_type(),
                    "text" | "bulleted_list" | "numbered_list" | "to_do" | "toggle" | "callout" | "quote"
                ) || b.format()["toggleable"].as_bool() == Some(true)
            });
            // The first line of a callout or quote with children sits inside its box: below
            // its middle the drop stays in the box, as the box's first child.
            let box_head = block.is_some_and(|b| {
                matches!(b.block_type(), "callout" | "quote") && b.content_ids().next().is_some()
            });
            let text_left = picked
                .iter()
                .find(|p| p.key() == Some(format!("text-{target}").as_str()))
                .map(|p| p.rect()[0]);
            let on_hint = picked
                .iter()
                .any(|p| p.key() == Some(format!("toggle-empty-row-{target}").as_str()));
            let indented = text_left.is_some_and(|left| point[0] > left + M::LIST_INDENT);
            let lower = point[1] >= rect[1] + rect[3] / 2.0;
            let side = if !boxed && container && (on_hint || (over_column && indented) || (box_head && lower)) {
                DropSide::Child
            } else if point[1] < rect[1] + rect[3] / 2.0 {
                DropSide::Before
            } else {
                DropSide::After
            };
            state.editor.block_drag = Some(BlockDrag {
                source,
                target,
                side,
            });
            tx.instant();
        } else if let Some(drag) = &mut state.editor.block_drag {
            // Clear the last valid line over the source or outside the document.
            drag.target.clone_from(&drag.source);
            tx.instant();
        }
    });
}

/// The drag that draws the selection rectangle from beside the blocks.
pub(crate) fn marquee_drag<S: 'static>(
    root: String,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> impl Fn(&mut S, &mut rune::Drag, &mut rune::Tx) + 'static {
    move |s: &mut S, drag, tx| {
        let editor = &mut *lens(s).editor;
        if drag.cancelled() || drag.phase == rune::Phase::Up {
            editor.marquee = None;
            editor.drag_point = None;
            tx.instant();
            return;
        }
        let point = drag.window_point();
        if drag.phase == rune::Phase::Down && tx.mods().shift {
            let toggle = tx.mods().cmd;
            tx.focus(root.clone(), false);
            tx.elements_at_in(root.clone(), point[0], point[1], move |s: &mut S, picked, tx| {
                let state = lens(s);
                let panel = picked.iter().filter_map(|p| p.key()).find_map(|key| {
                    let id = key.strip_prefix("callout-box-").unwrap_or(key);
                    state.records.block(id).filter(|b| b.block_type() == "callout").map(|_| id)
                });
                if let Some(id) = panel {
                    crate::input::select_click(state, id, toggle);
                    tx.instant();
                }
            });
            return;
        }
        let [left, top, ..] = editor.viewport;
        let at = [point[0] - left, point[1] - top + editor.scroll_y.get()];
        editor.drag_point = Some(point);
        match (drag.phase, editor.marquee) {
            (rune::Phase::Down, _) | (_, None) => {
                // A new rectangle replaces the selection, like Notion.
                editor.marquee = Some((at, at));
                editor.block_anchor = None;
                editor.table_range = None;
                editor.selection = None;
                editor.block_menu = None;
                editor.slash = None;
                editor.mention = None;
                editor.link_prompt = None;
                editor.table_cell = None;
                editor.code_menu = None;
                tx.focus(root.clone(), false);
            }
            (_, Some((start, _))) => editor.marquee = Some((start, at)),
        }
        tx.wake_after(std::time::Duration::from_millis(16));
        select_marquee(tx, root.clone(), lens);
        tx.instant();
    }
}

/// Select the blocks the selection rectangle touches: the outermost of them, in document
/// order (a selected block brings its children along, as everywhere).
pub(crate) fn select_marquee<S: 'static>(tx: &mut rune::Tx, root: String, lens: fn(&mut S) -> EditorMut<'_>) {
    tx.read_elements(move |s: &mut S, elements, tx| {
        let state = lens(s);
        let Some((a, b)) = state.editor.marquee else { return };
        let [left, top, ..] = state.editor.viewport;
        let scroll = state.editor.scroll_y.get();
        let to_window = |p: [f32; 2]| [p[0] + left, p[1] + top - scroll];
        let (a, b) = (to_window(a), to_window(b));
        let (x0, x1, y0, y1) = (a[0].min(b[0]), a[0].max(b[0]), a[1].min(b[1]), a[1].max(b[1]));
        let page = state.editor.page_id().to_owned();
        let visible = super::block_ids(state.records, &page, &state.env.toggles_open);
        let known: FxHashSet<&str> = visible.iter().map(String::as_str).collect();
        // Top-level rows are keyed by their block id; rows nested in a toggle, callout or
        // quote carry their memo key (`<root>:row:<id>:<n>`), as `pick_block` reads them.
        let prefix = format!("{root}:row:");
        let mut hit = FxHashSet::default();
        let mut boxes = Vec::new();
        for e in elements {
            let Some(key) = e.key.as_deref() else { continue };
            let key = key.strip_prefix("callout-box-").unwrap_or(key);
            let id = match key.strip_prefix(prefix.as_str()) {
                Some(rest) => rest.rsplit_once(':').map_or(rest, |(id, _)| id),
                None => key,
            };
            let [x, y, w, h] = e.rect;
            if known.contains(id) && x < x1 && x + w > x0 && y < y1 && y + h > y0 {
                hit.insert(id.to_owned());
                if key == id && state.records.block(id).is_some_and(|b| b.block_type() == "callout")
                    && y0 >= y && y1 <= y + h
                {
                    boxes.push(id.to_owned());
                }
            }
        }
        // A rectangle confined to a callout can select its individual lines.
        // Stopping in the padding, or coming from another block, selects the box.
        for panel in boxes {
            if hit.iter().any(|id| id != &panel && within(state.records, id, &panel)) {
                hit.remove(&panel);
            }
        }
        // Virtualization retires rows behind the pointer during edge scrolling.
        // Keep the range back to the original edge until it is on screen again.
        if (a[1] < top || a[1] > top + state.editor.viewport[3])
            && let Some(Selection::Blocks(previous)) = &state.editor.selection
        {
            let down = a[1] < b[1];
            let anchor = if down { previous.first() } else { previous.last() };
            let mut hits = visible.iter().filter(|id| hit.contains(*id));
            let edge = if down { hits.next_back() } else { hits.next() };
            if let (Some(anchor), Some(edge)) = (anchor, edge)
                && let Some(range) = crate::input::block_range(&state, anchor, edge)
            {
                hit.extend(range);
            }
        }
        // A block inside another selected block comes along with it.
        let outer: Vec<String> = visible
            .iter()
            .filter(|id| hit.contains(*id))
            .filter(|id| {
                let mut parent = state.records.block(id).and_then(|b| b.parent_id().map(str::to_owned));
                for _ in 0..64 {
                    match parent {
                        Some(p) if p == page => return true,
                        Some(p) if hit.contains(&p) => return false,
                        Some(p) => parent = state.records.block(&p).and_then(|b| b.parent_id().map(str::to_owned)),
                        None => return true,
                    }
                }
                true
            })
            .cloned()
            .collect();
        let next = (!outer.is_empty()).then(|| crate::input::Selection::Blocks(outer));
        if next != state.editor.selection {
            state.editor.block_anchor = match &next {
                Some(Selection::Blocks(ids)) if a[1] > b[1] => ids.last().cloned(),
                _ => None,
            };
            state.editor.selection = next;
            tx.instant();
        }
    });
}

/// Whether `id` is `ancestor` or nested in it: a block never drops into itself (a callout
/// dragged by its first line never targets the lines inside it).
fn within(records: &notion_model::RecordMap, id: &str, ancestor: &str) -> bool {
    let mut current = Some(id);
    for _ in 0..64 {
        let Some(at) = current else { return false };
        if at == ancestor {
            return true;
        }
        current = records
            .block(at)
            .filter(|b| b.parent_table() == Some("block"))
            .and_then(|b| b.parent_id());
    }
    false
}

/// Top offset that centers the gutter buttons on the block's FIRST text line,
/// below a heading's top margin (Notion aligns +/⋮⋮ with the heading text).
fn handle_top(kind: &str, space_top: f32) -> f32 {
    if kind == "divider" {
        return (M::DIVIDER_HEIGHT - M::HANDLE_HEIGHT) / 2.0;
    }
    space_top + M::BLOCK_PADDING_Y + (first_line_height(kind) - M::HANDLE_HEIGHT) / 2.0
}

/// Height of a block's first text line: markers (a toggle heading's chevron) and the
/// gutter buttons center on it.
pub(super) fn first_line_height(kind: &str) -> f32 {
    match kind {
        "header" => 39.0,
        "sub_header" => 31.2,
        "sub_sub_header" => 26.0,
        "header_4" => 23.4,
        _ => 24.0,
    }
}

pub(super) fn wrap<S: 'static>(
    content: El,
    r: &Row,
    space: (f32, f32),
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    root_key: &str,
    menu: &Option<BlockMenu>,
    drag: &Option<BlockDrag>,
    selected: bool,
    menus_at_root: bool,
) -> El {
    if r.kind == "page_title" {
        return content;
    }
    // The click target follows the hover area: a press anywhere the gutter shows
    // (block padding, beside short lines) places the caret in the block's text,
    // as a press on the text does. Controls inside keep their own handlers.
    let content = if super::text_view::is_text_kind(&r.kind) {
        col()
            .w_full()
            .drag_threshold(0.0)
            .cursor(rune::Cursor::Text)
            .on_drag(super::text_view::text_drag(&r.id, root_key, lens))
            .child(content)
    } else {
        content
    };
    // Pointer-only shared group: the gutter shows on row hover, never from the
    // caret's keyboard focus.
    let group = format!("editor-gutter-{}", r.id);
    let mut wrapper = col()
        .w_full()
        .hover_group_shared(group.clone())
        .hover_group_pointer()
        .child(content);
    // Callout and table renderers own their box/grid-sized halo.
    if selected && !matches!(r.kind.as_str(), "callout" | "table") {
        let indent = r.depth.saturating_sub(r.base) as f32 * M::LIST_INDENT;
        wrapper = wrapper.child(highlight(indent, 4.0, p));
    }
    if !read_only {
        // A table's row rail sits where the handle would; its handle moves further out.
        // Inside a callout's box the buttons move out left of the box, clear of its icon.
        let shift = if r.kind == "table" { -16.0 } else { 0.0 }
            - r.callout_inset;
        // Keep the handle visible across the padding and icon on the way to the gutter.
        if r.callout_inset > 0.0 {
            wrapper = wrapper.child(el().pin(Some(shift), Some(0.0), None, Some(0.0))
                .w(r.callout_inset).hover_group_shared(group.clone()).hover_group_pointer());
        }
        let id = r.id.clone();
        let root = root_key.to_owned();
        let plus_id = id.clone();
        let plus_root = root.clone();
        let plus = row()
            .key(format!("gutter-plus-{id}"))
            .size(M::PLUS_SIZE, M::HANDLE_HEIGHT)
            .center()
            .radius(4.0)
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .child(
                row()
                    .hover_group_shared(group.clone())
                    .hover_group_pointer()
                    .child(
                        notion_ui::icons::ic(&notion_ui::icons::PLUS, 16.0, p.text_muted)
                            .group_opacity(0.0, 1.0),
                    ),
            )
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                gutter::insert_below(lens(s), &plus_id, tx.clock());
                tx.focus(plus_root.clone(), false);
                tx.instant();
            });
        // The first line of a callout (v2) is the callout's: its handle drags and opens the
        // menu of the whole callout, like Notion.
        let handle_id = r.handle_for.clone().unwrap_or_else(|| id.clone());
        let handle_root = root.clone();
        let row_id = id.clone();
        let handle = row()
            .key(format!("gutter-handle-{id}"))
            .size(M::HANDLE_WIDTH, M::HANDLE_HEIGHT)
            .center()
            .radius(4.0)
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .child(
                row()
                    .hover_group_shared(group.clone())
                    .hover_group_pointer()
                    .child(
                        notion_ui::icons::ic(&notion_ui::icons::GRIP_VERTICAL, 16.0, p.text_muted)
                            .group_opacity(0.0, 1.0),
                    ),
            )
            .drag_threshold(0.0)
            .on_drag(move |s: &mut S, event, tx| {
                if event.cancelled() {
                    let editor = lens(s).editor;
                    editor.block_drag = None;
                    editor.drag_point = None;
                    return;
                }
                match event.phase {
                    rune::Phase::Down => {
                        tx.focus(handle_root.clone(), false);
                        let state = lens(s);
                        state.editor.table_cell = None;
                        state.editor.table_range = None;
                        // An explicitly selected line takes precedence over the default
                        // first-line handle; dragging anywhere in a selected box moves it.
                        let source = match &state.editor.selection {
                            Some(Selection::Blocks(ids)) => ids.iter()
                                .find(|id| within(state.records, &row_id, id))
                                .cloned().unwrap_or_else(|| handle_id.clone()),
                            _ => handle_id.clone(),
                        };
                        state.editor.block_drag = Some(BlockDrag {
                            source: source.clone(),
                            target: source,
                            side: DropSide::After,
                        });
                    }
                    rune::Phase::Move => {
                        let point = event.window_point();
                        let state = lens(s);
                        let Some(source) = state.editor.block_drag.as_ref().map(|d| d.source.clone()) else { return };
                        if event.dx.abs() < 4.0 && event.dy.abs() < 4.0 && state.editor.drag_point.is_none() {
                            return;
                        }
                        if state.editor.drag_point.is_none() {
                            state.editor.selection = Some(Selection::Blocks(gutter::targets(&state, &source)));
                        }
                        let content_width = crate::page_content_width(state.records, state.editor.page_id(), state.editor.viewport[2]);
                        let editor = state.editor;
                        editor.drag_point = Some(point);
                        let viewport = editor.viewport;
                        tx.wake_after(std::time::Duration::from_millis(16));
                        pick_block(tx, handle_root.clone(), point, source, lens, viewport, content_width);
                    }
                    rune::Phase::Up => {
                        let mut state = lens(s);
                        let moved = state.editor.drag_point.take().is_some();
                        let Some(chosen) = state.editor.block_drag.take() else { return };
                        if !moved && event.dx.abs() < 4.0 && event.dy.abs() < 4.0 {
                            if tx.mods().shift && crate::input::select_click(state.reborrow(), &handle_id, tx.mods().cmd) {
                                tx.instant();
                                return;
                            }
                            // Like Notion: the block turns blue (a selection it's already in
                            // stays, and the menu acts on all of it) and the menu opens with
                            // its search focused.
                            let selected = matches!(&state.editor.selection, Some(crate::input::Selection::Blocks(ids)) if ids.contains(&handle_id));
                            if !selected {
                                state.editor.selection = Some(crate::input::Selection::Blocks(vec![handle_id.clone()]));
                            }
                            let mut menu = BlockMenu::new(handle_id.clone(), MenuSection::Main, false);
                            menu.anchor = format!("gutter-handle-{row_id}");
                            state.editor.block_menu = Some(menu);
                            tx.focus("block-menu-search", false);
                        } else {
                            gutter::relocate(state, &chosen, tx.clock());
                        }
                        tx.instant();
                    }
                }
            });
        wrapper = wrapper
            .child(
                row()
                    .absolute(M::PLUS_X + shift, handle_top(&r.kind, space.0))
                    .hover_group_shared(group.clone())
                    .hover_group_pointer()
                    .child(plus),
            )
            .child(
                row()
                    .absolute(M::HANDLE_X + shift, handle_top(&r.kind, space.0))
                    .hover_group_shared(group)
                    .hover_group_pointer()
                    .child(handle),
            );
    }
    if let Some(drag) = drag
        .as_ref()
        .filter(|d| d.target == r.id && d.source != r.id &&
            !(r.kind == "callout" && r.box_end.is_some() && d.side != DropSide::Child))
    {
        // The line starts at the row's own indent (one level deeper when nesting into it),
        // so a drop beside or into a nested block shows where it ends up.
        let indent = if r.box_end.is_some() {
            0.0
        } else {
            r.depth.saturating_sub(r.base) as f32 * M::LIST_INDENT
        };
        // Nested into a callout or quote, the line starts where its text does: a callout
        // with children draws its first line already inside the box, after the icon.
        let child = match r.kind.as_str() {
            "callout" => 0.0,
            "quote" => M::QUOTE_BORDER + M::QUOTE_PADDING_LEFT,
            _ => M::LIST_INDENT,
        };
        let line = if drag.side == DropSide::Before {
            el().pin(Some(indent), Some(0.0), Some(0.0), None).h(2.0)
        } else {
            el().pin(
                Some(if drag.side == DropSide::Child {
                    indent + child
                } else {
                    indent
                }),
                None,
                Some(0.0),
                Some(0.0),
            )
            .h(2.0)
        };
        wrapper = wrapper.child(line.key("block-drop-line").fill(p.accent));
    }
    if let Some(menu) = menu
        .as_ref()
        .filter(|menu| menu.id == r.id || r.handle_for.as_ref() == Some(&menu.id))
    {
        // The host mounts the ⋮⋮ menu at its root (see `Editor::block_menu_overlay`), so
        // the page panel's clip doesn't cut it where it overlaps the sidebar.
        if menu.from_toolbar || !menus_at_root {
            wrapper = wrapper.child(block_menu(p, lens, menu, root_key, &MenuBlock::of(r)));
        }
    }
    wrapper
}

pub(super) fn highlight(indent: f32, radius: f32, p: &Pal) -> El {
    // Notion leaves a two-point reveal on every side, even between selected rows.
    el().pin(Some(indent + 2.0), Some(2.0), Some(2.0), Some(2.0)).radius(radius).fill(p.selection)
}

/// What the block menu shows about its block.
pub(crate) struct MenuBlock {
    pub kind: String,
    pub toggleable: bool,
    pub block_color: String,
}
impl MenuBlock {
    fn of(r: &Row) -> Self {
        Self { kind: r.kind.clone(), toggleable: r.toggleable, block_color: r.block_color.clone() }
    }
    pub(crate) fn from_record(block: &notion_model::Block<'_>) -> Self {
        Self {
            kind: block.block_type().to_owned(),
            toggleable: block.format()["toggleable"].as_bool() == Some(true),
            block_color: block.format()["block_color"].as_str().unwrap_or_default().to_owned(),
        }
    }
}

/// The block menu: Notion's ⋮⋮ menu left of the handle (search, the block's type, Turn
/// into and Color submenus that open on hover, the block actions), or, from the selection
/// toolbar, the Turn into list under the toolbar.
pub(crate) fn block_menu<S: 'static>(
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    menu: &BlockMenu,
    root_key: &str,
    r: &MenuBlock,
) -> El {
    let from_toolbar = menu.from_toolbar;
    let root = root_key.to_owned();
    let dismiss_root = root.clone();
    let frame = notion_ui::widgets::popover(p).key("block-menu");
    // From the selection toolbar the menu drops down flush with the toolbar's left edge,
    // flipping above it when the window has no room below (like Notion); from the handle
    // it opens to the handle's left.
    let frame = if from_toolbar {
        frame.anchored_fit("selection-toolbar", rune::Side::Bottom, rune::Align::Start, 6.0)
    } else {
        frame.anchored_fit(menu.anchor.clone(), rune::Side::Left, rune::Align::Start, 6.0)
    };
    let frame = frame
        .w(if from_toolbar { 232.0 } else { 265.0 })
        .radius(10.0)
        .raise()
        // Click outside (or Esc) dismisses the menu, like Notion; the block stays selected.
        .modal_tx(true, move |s: &mut S, tx| {
            lens(s).editor.block_menu = None;
            tx.focus(dismiss_root.clone(), false);
            tx.instant();
        });
    if from_toolbar {
        let list = entry_list(p, lens, &menu.id, &gutter::turn_entries(), None, true, &root, r);
        return frame.max_h(400.0).child(scrolling(list));
    }
    let query = menu.query().to_owned();
    let entries = gutter::main_entries(&query);
    let highlighted = menu.highlight().min(entries.len().saturating_sub(1));
    let search_root = root.clone();
    let search = rune::text_input(&menu.search, T::CHROME)
        .key("block-menu-search")
        .label("Search actions…")
        .single_line()
        .align_y(rune::Align::Center)
        .w_full()
        .h(30.0)
        .px(9.0)
        .color(p.text)
        .caret(p.caret, p.text_selection)
        .placeholder("Search actions…", p.text_faint)
        .fill(p.hover)
        .radius(6.0)
        .border(1.0, p.border)
        // Notion's search field: a blue outline while typing.
        .focus_border(p.accent.alpha(0.68))
        .focus_ring(2.0, 1.0, p.accent.alpha(0.16))
        .on_edit(move |s: &mut S| &mut lens(s).editor.block_menu.as_mut().expect("open block menu").search)
        .on_input_key(move |s: &mut S, ev, tx| menu_key(lens, s, ev, tx, &search_root));
    let mut body = col().w_full().gap(1.0).child(col().w_full().pb(6.0).child(search));
    if query.is_empty() {
        body = body.child(header(p, crate::menus::block_title(&r.kind, r.toggleable)));
    }
    body = body.child(entry_list(p, lens, &menu.id, &entries, Some(highlighted), false, &root, r));
    if entries.is_empty() {
        body = body.child(text("No results").font(T::CHROME).color(p.text_muted).px(8.0).py(6.0));
    }
    let mut frame = frame.max_h(560.0).child(scrolling(body));
    // The submenu of the hovered Turn into / Color row, beside the menu. It's a child of
    // the menu, so a click in it isn't an outside click.
    if menu.section != MenuSection::Main && query.is_empty() {
        let anchor = if menu.section == MenuSection::TurnInto { "block-menu-turn" } else { "block-menu-color" };
        let sub = notion_ui::widgets::popover(p)
            .key("block-submenu")
            .anchored_fit(anchor, rune::Side::Right, rune::Align::Start, 10.0)
            .w(232.0)
            .max_h(400.0)
            .radius(10.0)
            .raise()
            .child(scrolling(entry_list(p, lens, &menu.id, &gutter::sub_entries(menu.section), menu.sub_highlighted, true, &root, r)));
        frame = frame.child(sub);
    }
    frame
}

fn scrolling(list: El) -> El {
    list.shrink().min_h(0.0).scroll(ScrollSpec { stick_bottom: false })
}

fn header(p: &Pal, label: &str) -> El {
    text(label).font(T::CHROME_SMALL).color(p.text_muted).px(8.0).pt(4.0).pb(4.0)
}

/// Rows with dividers between groups (or a group's header), highlighted row filled. In a
/// submenu, hovering a row moves the submenu's highlight; in the main list it also opens
/// that row's submenu, or closes the open one.
#[allow(clippy::too_many_arguments)]
fn entry_list<S: 'static>(
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    id: &str,
    entries: &[gutter::MenuEntry],
    highlighted: Option<usize>,
    submenu: bool,
    root: &str,
    r: &MenuBlock,
) -> El {
    use notion_ui::icons;
    let current_type = crate::menus::block_title(&r.kind, r.toggleable);
    let mut list = col().w_full().gap(1.0);
    let mut group = None;
    for (index, e) in entries.iter().enumerate() {
        if group != Some(e.group) {
            if let Some(header_label) = e.header {
                if group.is_some() {
                    list = list.child(el().w_full().h(1.0).my(4.0).fill(p.border));
                }
                list = list.child(header(p, header_label));
            } else if group.is_some() {
                list = list.child(el().w_full().h(1.0).my(4.0).fill(p.border));
            }
            group = Some(e.group);
        }
        let (icon, trailing, checked) = match &e.act {
            gutter::MenuAct::Open(_) => {
                let icon = if e.key == "block-menu-turn" { &icons::REFRESH_CW } else { &icons::PALETTE };
                (icons::ic(icon, 16.0, p.text_muted), Some(icons::ic(&icons::CHEVRON_RIGHT, 14.0, p.text_faint)), false)
            }
            gutter::MenuAct::Turn(kind) => {
                let command = crate::menus::COMMANDS.iter().find(|c| c.kind == *kind).expect("block type");
                (icons::ic(command.presentation().0, 15.0, p.text_muted), None, command.title == current_type)
            }
            gutter::MenuAct::Color(value) => (color_swatch(p, value), None, *value == r.block_color || (value == "default" && r.block_color.is_empty() && e.group == 0)),
            gutter::MenuAct::CopyLink => (icons::ic(&icons::LINK, 16.0, p.text_muted), None, false),
            gutter::MenuAct::Duplicate => (icons::ic(&icons::COPY, 16.0, p.text_muted), None, false),
            gutter::MenuAct::Delete => (icons::ic(&icons::TRASH_2, 16.0, p.text_muted), None, false),
        };
        let trailing = trailing.or_else(|| checked.then(|| icons::ic(&icons::CHECK, 14.0, p.text)));
        let mut item = menu_item(p, Some(icon), &e.label, e.hint, trailing).key(e.key.clone());
        if highlighted == Some(index) {
            item = item.fill(p.hover);
        }
        let act = e.act.clone();
        let hover_act = e.act.clone();
        let id = id.to_owned();
        let root = root.to_owned();
        list = list.child(
            item.on_hover_change(move |s: &mut S, on, tx| {
                if !on {
                    return;
                }
                let Some(menu) = lens(s).editor.block_menu.as_mut() else { return };
                if submenu {
                    menu.sub_highlighted = Some(index);
                } else {
                    menu.set_highlight(index);
                    menu.sub_highlighted = None;
                    menu.section = match hover_act {
                        gutter::MenuAct::Open(section) => section,
                        _ => MenuSection::Main,
                    };
                }
                tx.instant();
            })
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(move |s: &mut S, tx| {
                run_entry(lens, s, tx, &id, &act, &root);
            }),
        );
    }
    list
}

fn run_entry<S: 'static>(lens: fn(&mut S) -> EditorMut<'_>, s: &mut S, tx: &mut rune::Tx, id: &str, act: &gutter::MenuAct, root: &str) {
    if let Some(link) = gutter::perform(lens(s), id, act, tx.clock()) {
        tx.copy(link);
    }
    if lens(s).editor.block_menu.is_none() {
        tx.focus(root.to_owned(), false);
    }
    tx.instant();
}

/// Arrow keys move the highlight (→ goes into a submenu, ← back out), Enter runs the
/// highlighted row, Esc closes the submenu, then the menu.
fn menu_key<S: 'static>(lens: fn(&mut S) -> EditorMut<'_>, s: &mut S, ev: &rune::KeyEvent, tx: &mut rune::Tx, root: &str) -> bool {
    let Some(menu) = lens(s).editor.block_menu.clone() else { return false };
    let entries = gutter::main_entries(menu.query());
    let sub = (menu.section != MenuSection::Main && menu.query().is_empty()).then(|| gutter::sub_entries(menu.section));
    let step = |at: usize, len: usize, down: bool| if len == 0 { 0 } else if down { (at + 1) % len } else { (at + len - 1) % len };
    let state = lens(s);
    let m = state.editor.block_menu.as_mut().expect("open block menu");
    match ev.key {
        rune::Key::Down | rune::Key::Up => {
            let down = matches!(ev.key, rune::Key::Down);
            match (&sub, m.sub_highlighted) {
                (Some(sub), Some(at)) => m.sub_highlighted = Some(step(at, sub.len(), down)),
                _ => {
                    let at = step(m.highlight().min(entries.len().saturating_sub(1)), entries.len(), down);
                    m.set_highlight(at);
                    m.section = MenuSection::Main;
                }
            }
        }
        rune::Key::Right if menu.query().is_empty() => match entries.get(m.highlight()).map(|e| &e.act) {
            Some(gutter::MenuAct::Open(section)) => {
                m.section = *section;
                m.sub_highlighted = Some(0);
            }
            _ => return false,
        },
        rune::Key::Left if m.sub_highlighted.is_some() => {
            m.section = MenuSection::Main;
            m.sub_highlighted = None;
        }
        rune::Key::Escape => {
            if m.sub_highlighted.is_some() || m.section != MenuSection::Main {
                m.section = MenuSection::Main;
                m.sub_highlighted = None;
            } else {
                state.editor.block_menu = None;
                tx.focus(root.to_owned(), false);
            }
        }
        rune::Key::Enter => {
            let act = match (&sub, m.sub_highlighted) {
                (Some(sub), Some(at)) => sub.get(at).map(|e| e.act.clone()),
                _ => entries.get(m.highlight()).map(|e| e.act.clone()),
            };
            let Some(act) = act else { return true };
            if let gutter::MenuAct::Open(section) = act {
                m.section = section;
                m.sub_highlighted = Some(0);
            } else {
                let id = menu.id.clone();
                run_entry(lens, s, tx, &id, &act, root);
                return true;
            }
        }
        _ => return false,
    }
    tx.instant();
    true
}

/// Notion's colour icon: an "A" in the text colour, or on the background colour.
fn color_swatch(p: &Pal, value: &str) -> El {
    let background = value.ends_with("_background") || value == "default";
    let mut cell = row().size(20.0, 20.0).center().radius(4.0).border(1.0, p.border);
    let fg = if value.ends_with("_background") || value == "default" { p.text } else { p.notion_color(value) };
    if background && value != "default" {
        cell = cell.fill(p.notion_color(value));
    }
    cell.child(text("A").font(T::CHROME_MEDIUM).color(fg))
}

/// One menu row: leading icon or swatch, label, right-aligned muted hint or a
/// trailing submenu chevron.
fn menu_item(
    p: &Pal,
    icon: Option<El>,
    label: &str,
    hint: Option<&str>,
    trailing: Option<El>,
) -> El {
    let mut item = row()
        .w_full()
        .h(30.0)
        .px(8.0)
        .items_center()
        .gap(8.0)
        .radius(5.0)
        .hover_fill(p.hover);
    if let Some(icon) = icon {
        item = item.child(row().w(18.0).center().child(icon));
    }
    item = item.child(text(label).font(T::CHROME).color(p.text));
    item = item.child(match (hint, trailing) {
        (Some(hint), _) => row()
            .grow(1.0)
            .justify_end()
            .child(text(hint).font(T::CHROME_SMALL).color(p.text_faint)),
        (None, Some(chevron)) => row().grow(1.0).justify_end().child(chevron),
        (None, None) => row().grow(1.0),
    });
    item
}
