//! Simple table: Confluence-style editing around Notion's look.
//!
//! While the table is hovered or being edited, a rail runs above the columns and left of
//! the rows (plus a corner square for the whole table). A rail segment selects its row or
//! column and opens its menu; dragging it moves the row/column. Between segments, an
//! insertion dot grows into a "+" and previews a blue line where a new row or column goes.
//! Destructive menu items tint what they would remove. Cells select by drag, shift-click,
//! shift+arrows and ⌘A; Backspace clears a selection.
use super::*;
use crate::table::{Danger, Menu, MenuKind, Ui};

/// Room inside the scroller, left of the table, for the row rail.
const L: f32 = 22.0;
/// Room above the table for the column rail.
const T: f32 = 16.0;
/// Rail thickness.
const RAIL: f32 = 6.0;
/// Space between the rails and the table, the same on both sides.
const RAIL_GAP: f32 = 6.0;
/// Rail position: left of the table (x) and above it (y), in table coordinates.
const RAIL_X: f32 = -RAIL_GAP - RAIL;
const RAIL_Y: f32 = -RAIL_GAP - RAIL;
/// Half the gap between two rail segments.
const SEG_GAP: f32 = 1.5;
/// Narrowest a column gets when fitting the table to the page.
const MIN_COL: f32 = 64.0;
/// Insertion dot hit area.
const ZONE: f32 = 14.0;
/// With a header row the table takes a database's look: a tinted, rounded frame holding the
/// header, and the body rows in a white card inset by this much (the database's `CARD_INSET`).
const CARD_INSET: f32 = 2.0;
const FRAME_RADIUS: f32 = 10.0;
const CARD_RADIUS: f32 = 8.0;
/// Height of the header row, as a database's.
const HEADER_H: f32 = 32.0;

#[derive(Clone, Debug)]
pub(super) struct Table {
    pub(super) columns: Vec<(String, f32)>,
    /// Per-column format colour names aligned with `columns`.
    colors: Vec<String>,
    pub(super) rows: Vec<(String, Vec<Vec<Segment>>) >,
    column_header: bool,
    row_header: bool,
}
pub(super) fn data(block: Block<'_>, records: &RecordMap) -> Option<Table> {
    if block.block_type() != "table" {
        return None;
    }
    let format = block.format();
    // Columns come from the column order only: width entries in
    // table_block_column_format whose id is no longer in the order
    // (renamed or deleted columns) are ignored.
    let columns: Vec<_> = format["table_block_column_order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str())
        .map(|id| {
            (
                id.to_owned(),
                format["table_block_column_format"][id]["width"]
                    .as_f64()
                    .unwrap_or(240.0)
                    .clamp(40.0, 2000.0) as f32,
            )
        })
        .collect();
    let colors: Vec<String> = columns
        .iter()
        .map(|(id, _)| {
            format["table_block_column_format"][id]["color"]
                .as_str()
                .unwrap_or("default")
                .to_owned()
        })
        .collect();
    let rows = block
        .content_ids()
        .filter_map(|id| records.block(id))
        .filter(|r| r.alive())
        .map(|r| (r.id.to_owned(), columns.iter()
                .map(|(id, _)| display_cell(&r.properties()[id], records))
                .collect()))
        .collect();
    Some(Table {
        columns,
        colors,
        rows,
        column_header: format["table_block_column_header"]
            .as_bool()
            .unwrap_or(false),
        row_header: format["table_block_row_header"].as_bool().unwrap_or(false),
    })
}
fn display_cell(value: &serde_json::Value, records: &RecordMap) -> Vec<Segment> {
    let mut parts = notion_model::parse_segments(value);
    for part in &mut parts {
        if let Some(mark) = part.marks.iter().find(|mark| mark.is_mention())
            && let Some(label) = super::mention_text(records, mark)
        {
            part.text = label.replace(' ', "\u{00a0}");
        }
        let equation=part.marks.iter().find_map(|mark| match mark {
            Mark::Equation(latex)=>Some(latex.clone()),
            _=>None,
        });
        if let Some(latex)=equation {
            part.text=super::equation::pretty(&latex);
        }
    }
    super::normalize_mention_spacing(&mut parts);
    parts
}

/// Everything one render of a table needs, computed once.
struct Ctx<'a, S: 'static> {
    t: &'a Table,
    id: &'a str,
    p: &'a Pal,
    typography: PageTypography,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    ui: &'a Ui,
    rows: Vec<String>,
    cols: Vec<String>,
    /// Drawn column widths (the stored widths, with any live resize applied).
    widths: Vec<f32>,
    /// Left edge of each column and the right edge of the last, from the table's left.
    xs: Vec<f32>,
    /// How far the first column starts in from the table's outer edge (the card inset under a
    /// header row, else 0), and the table's whole outer width.
    off: f32,
    outer: f32,
    has_header: bool,
    focused: bool,
    /// Drawn points per stored width point: above 1 when a narrow table stretches to the text column.
    factor: f32,
    group: String,
    scroller: String,
    /// Selected range as (rows, cols) index bounds.
    range: Option<((usize, usize), (usize, usize))>,
    /// The range or, in text editing mode, the single focused cell.
    outline: Option<((usize, usize), (usize, usize))>,
    /// Find-on-page matches in the cells.
    find: &'a [super::find::Mark],
    /// Cells a hovered destructive item would remove or clear.
    doomed: Option<((usize, usize), (usize, usize))>,
}
impl<S: 'static> Ctx<'_, S> {
    fn doomed(&self, r: usize, c: usize) -> bool {
        self.doomed.is_some_and(|((r0, r1), (c0, c1))| (r0..=r1).contains(&r) && (c0..=c1).contains(&c))
    }
    fn full_rows(&self) -> Option<(usize, usize)> {
        self.range.filter(|(_, (c0, c1))| *c0 == 0 && *c1 + 1 == self.cols.len()).map(|(r, _)| r)
    }
    fn full_cols(&self) -> Option<(usize, usize)> {
        self.range.filter(|((r0, r1), _)| *r0 == 0 && *r1 + 1 == self.rows.len()).map(|(_, c)| c)
    }
}

pub(super) fn view<S: 'static>(table: Option<&Table>, id: &str, p: &Pal, typography: PageTypography, lens: fn(&mut S) -> EditorMut<'_>, read_only: bool, ui: &Ui, block_selected: bool, content_width: f32, find: &[super::find::Mark]) -> El {
    let Some(table) = table else { return el(); };
    let rows: Vec<String> = table.rows.iter().map(|r| r.0.clone()).collect();
    let cols: Vec<String> = table.columns.iter().map(|c| c.0.clone()).collect();
    // A table is never narrower than the text column: narrower stored widths stretch in
    // proportion to fill it. Wider tables keep their widths and scroll horizontally.
    let inset = if table.column_header && !table.rows.is_empty() { CARD_INSET } else { 0.0 };
    let stored: f32 = table.columns.iter().map(|(_, w)| *w).sum();
    // A table only a little wider than the column (up to SNAP, as Notion's default 3 × 240pt
    // against a 708pt column) shrinks to fit instead of scrolling a few points.
    const SNAP: f32 = 1.05;
    let fit = if stored > 0.0 { (content_width - 2.0 * inset) / stored } else { 1.0 };
    let factor = if fit >= 1.0 / SNAP { fit } else { 1.0 };
    let mut widths: Vec<f32> = table.columns.iter().map(|(_, w)| *w * factor).collect();
    if let Some(r) = ui.resize.as_ref().filter(|r| r.table == id) {
        if let Some(j) = cols.iter().position(|c| *c == r.col).filter(|j| j + 1 < widths.len()) {
            let dx = r.dx.clamp(MIN_COL - widths[j], widths[j + 1] - MIN_COL);
            widths[j] += dx; widths[j + 1] -= dx;
        }
    }
    let frame: f32 = widths.iter().sum();
    let mut xs = vec![0.0];
    for w in &widths { xs.push(xs.last().unwrap() + w); }
    let range = ui.range.as_ref().filter(|r| r.table == id).and_then(|r| crate::table::range_bounds(r, &rows, &cols));
    let outline = ui.cell.as_ref().filter(|cell| cell.table == id && !block_selected).and_then(|cell| {
        let row = rows.iter().position(|r| r == &cell.row)?;
        let col = cols.iter().position(|c| c == &cell.col)?;
        Some(range.unwrap_or(((row, row), (col, col))))
    });
    let menu = ui.menu.as_ref().filter(|m| m.table == id);
    let doomed = menu.and_then(|m| doomed(m, range, &rows, &cols));
    let focused = ui.cell.as_ref().is_some_and(|c| c.table == id) || menu.is_some() || ui.moving.as_ref().is_some_and(|m| m.table == id);
    let has_header = table.column_header && !table.rows.is_empty();
    let off = if has_header { CARD_INSET } else { 0.0 };
    let outer_w = frame + 2.0 * off;
    let cx = Ctx { t: table, id, p, typography, lens, read_only, ui, rows, cols, widths, xs, off, outer: outer_w, has_header, focused, factor,
        group: format!("table-hover-{id}"), scroller: format!("table-{id}"), range, outline, doomed, find };

    // The body rows sit in a rounded card, like a database's rows. A header row goes above
    // it in a tinted frame, styled like a database's column header.
    let first_body = usize::from(has_header);
    let last = table.rows.len().saturating_sub(1);
    let mut body = col().radius(CARD_RADIUS).border(1.0, p.table_card_border).fill(p.table_card_bg)
        .shadow(1.0, 1.0, p.table_card_shadow);
    for i in first_body..table.rows.len() {
        // Rail segment ends: flush with the table's outer edge at the ends, an even gap
        // between rows (the frame's inset under the card taken into account).
        let top = if i > first_body || has_header { SEG_GAP } else { 0.0 };
        let bottom = if i < last { SEG_GAP } else { -off };
        body = body.child(table_row(&cx, i, off, false, (top, bottom)));
    }
    let mut outer = if has_header {
        col().key(format!("table-grid-{id}")).w(outer_w).radius(FRAME_RADIUS)
            .border(1.0, p.table_frame_border).fill(p.table_frame_bg)
            .child(table_row(&cx, 0, 0.0, true, (0.0, SEG_GAP)))
            .child(col().w_full().px(off).pb(off).child(body.key(format!("table-card-{id}")).w_full()))
    } else {
        body.key(format!("table-grid-{id}")).w(outer_w)
    };

    if block_selected {
        outer = outer.child(gutter_view::highlight(0.0, 0.0, p).key(format!("table-block-halo-{id}")));
    }

    // The stage holds the table plus its rails, in the scroller's padding so nothing clips.
    let mut stage = col().pl(L).pt(T).child(outer);
    if !read_only {
        stage = column_rail(&cx, stage);
    }
    // Every vertical blue line (move target, resize, hovered resize handle, insertion preview)
    // is 2pt wide and centred on the column edge it marks, and runs the table's full height
    // in one piece (the scroller clips it at the table's bottom).
    if let Some(m) = ui.moving.as_ref().filter(|m| m.table == id && !m.row) {
        let from = cx.cols.iter().position(|c| *c == m.id).unwrap_or(0);
        let x = if m.to > from { col_edge(&cx, m.to + 1) } else { col_edge(&cx, m.to) };
        stage = stage.child(el().key("table-move-line").absolute(L + x - 1.0, T).size(2.0, 4000.0).fill(p.accent));
    }
    if let Some(j) = ui.resize.as_ref().filter(|r| r.table == id).and_then(|r| cx.cols.iter().position(|c| *c == r.col)) {
        stage = stage.child(el().key("table-resize-line").absolute(L + col_edge(&cx, j + 1) - 1.0, T).size(2.0, 4000.0).fill(p.accent));
    }
    // A little room past the right edge too, for the last insertion dot.
    let scroller = row().key(cx.scroller.clone()).scroll_x()
        .hover_group_shared(cx.group.clone()).hover_group_pointer().child(stage);
    // A wide table scrolls sideways under a scroll bar, shown while it overflows, in room
    // left under the table. The scroller reaches L into the left margin (for the row rail)
    // and ZONE past the text column: the track skips both and runs along the text column only
    // (it starts `top + inset` in and is `top + 2 * inset` shorter), BAR_GAP below the table.
    const BAR_GAP: f32 = 6.0;
    let overflows = outer_w > content_width + 0.5;
    let bar = rune_kit::ScrollBarStyle::native(p.text_faint.alpha(0.35), p.text_faint.alpha(0.7)).horizontal().always_visible()
        .track_inset(ZONE).track_offset(L - ZONE, -BAR_GAP);
    let scroller = rune_kit::ScrollBar::scroll_bar_styled(scroller, bar)
        .w(content_width + L + ZONE).ml(-L).mt(-T).pb(if overflows { bar.strip() + BAR_GAP } else { 0.0 })
        // The arrow over the scroll bar and the gaps around the table, not the page's text cursor.
        .cursor(rune::Cursor::Default);
    let mut card = col().w_full().child(scroller);
    if !read_only {
        let table_id = id.to_owned(); let rows_n = cx.rows.len();
        let plus = row().key("table-add-row").w_full().h(24.0).center().radius(4.0)
            .hover_fill(p.hover).child(row().hover_group_shared(cx.group.clone()).hover_group_pointer().child(
                notion_ui::icons::ic(&notion_ui::icons::PLUS,14.0,p.text_muted).group_opacity(0.0,1.0)))
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S,tx| {
                match crate::table::insert_row_at(lens(s),&table_id,rows_n,None,tx.clock()) { Some(key) => tx.focus(key,false), None => tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false) }
                tx.instant();
            });
        let table_id = id.to_owned(); let index=table.columns.len();
        let plus_col = row().key("table-add-column").absolute(outer_w+2.0,0.0).size(20.0,32.0).center().radius(4.0)
            .hover_fill(p.hover).child(row().hover_group_shared(cx.group.clone()).hover_group_pointer().child(
                notion_ui::icons::ic(&notion_ui::icons::PLUS,14.0,p.text_muted).group_opacity(0.0,1.0)))
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S,tx| {
                match crate::table::insert_col_at(lens(s),&table_id,index,None,tx.clock()) { Some(key) => tx.focus(key,false), None => tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false) }
                tx.instant();
            });
        card = card.child(plus).child(plus_col);
        if focused { card = card.child(header_toolbar(&cx)); }
        if let Some(menu) = menu { card = card.child(menu_panel(&cx, menu)); }
    }
    card
}

/// Which cells a hovered destructive menu item would hit.
fn doomed(menu: &Menu, range: Option<((usize, usize), (usize, usize))>, rows: &[String], cols: &[String]) -> Option<((usize, usize), (usize, usize))> {
    let danger = menu.danger?;
    let (nr, nc) = (rows.len().checked_sub(1)?, cols.len().checked_sub(1)?);
    let r = menu.row().and_then(|r| rows.iter().position(|x| x == r));
    let c = menu.col().and_then(|c| cols.iter().position(|x| x == c));
    let in_range = |own: Option<usize>, row: bool| range.filter(|((r0, r1), (c0, c1))| own.is_none_or(|o| if row { (*r0..=*r1).contains(&o) } else { (*c0..=*c1).contains(&o) }));
    Some(match danger {
        Danger::Table => ((0, nr), (0, nc)),
        Danger::Row => match in_range(r, true) { Some((rr, _)) => (rr, (0, nc)), None => ((r?, r?), (0, nc)) },
        Danger::Col => match in_range(c, false) { Some((_, cc)) => ((0, nr), cc), None => ((0, nr), (c?, c?)) },
        Danger::Cells => match (&menu.kind, range) {
            (MenuKind::Table, _) => ((0, nr), (0, nc)),
            (_, Some(range)) if in_range(r, true).is_some() && in_range(c, false).is_some() => range,
            (MenuKind::Row(_), _) => ((r?, r?), (0, nc)),
            (MenuKind::Col(_), _) => ((0, nr), (c?, c?)),
            _ => ((r?, r?), (c?, c?)),
        },
    })
}

/// A rail segment's look: grey, darker on hover, accent when its row/column is selected.
/// Hidden until the table is hovered, unless the table is being edited.
fn rail_look<S: 'static>(cx: &Ctx<'_, S>, selected: bool) -> El {
    let p = cx.p;
    let fill = if selected { p.accent } else { p.text_faint.alpha(0.22) };
    let hover = if selected { p.accent } else { p.text_faint.alpha(0.5) };
    let look = el().w_full().h_full().radius(RAIL / 2.0).fill(fill).hover_fill(hover);
    row().w_full().h_full().hover_group_shared(cx.group.clone()).hover_group_pointer()
        .child(look.group_opacity(if cx.focused { 1.0 } else { 0.0 }, 1.0))
}

/// The column rail, the corner square and the column insertion dots, on the stage.
fn column_rail<S: 'static>(cx: &Ctx<'_, S>, mut stage: El) -> El {
    let (p, lens) = (cx.p, cx.lens);
    let y = T + RAIL_Y;
    let full_cols = cx.full_cols();
    let n = cx.cols.len();
    for (j, col) in cx.cols.iter().enumerate() {
        // Flush with the table's outer edges, an even gap between columns.
        let start = if j == 0 { 0.0 } else { col_edge(cx, j) + SEG_GAP };
        let end = if j + 1 == n { cx.outer } else { col_edge(cx, j + 1) - SEG_GAP };
        let x = L + start;
        let selected = full_cols.is_some_and(|(a, b)| (a..=b).contains(&j));
        let (tid, cid, scroller) = (cx.id.to_owned(), col.clone(), cx.scroller.clone());
        let key = format!("table-column-menu-{col}");
        let seg = row().key(key.clone()).absolute(x, y).size((end - start).max(RAIL), RAIL)
            .cursor(rune::Cursor::Pointer).drag_threshold(0.0)
            .on_drag(move |s: &mut S, ev, tx| rail_drag(lens, s, ev, tx, &tid, &cid, false, &scroller))
            .child(rail_look(cx, selected));
        stage = stage.child(seg);
    }
    // Corner: the whole table.
    let all = cx.range.is_some_and(|((r0, r1), (c0, c1))| r0 == 0 && c0 == 0 && r1 + 1 == cx.rows.len() && c1 + 1 == cx.cols.len());
    let tid = cx.id.to_owned();
    stage = stage.child(row().key("table-corner").absolute(L + RAIL_X, y).size(RAIL, RAIL)
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(move |s: &mut S, tx| {
            let key = crate::table::select_all(lens(s), &tid);
            lens(s).editor.table_menu = Some(Menu { table: tid.clone(), kind: MenuKind::Table, danger: None });
            if let Some(key) = key { tx.focus(key, false); }
            tx.instant();
        })
        .child(rail_look(cx, all)));
    // Insertion dots between (and around) the column segments.
    for j in 0..=n {
        let x = L + if j == 0 { 0.0 } else if j == n { cx.outer } else { col_edge(cx, j) };
        let g = format!("table-ins-{}-c{j}", cx.id);
        let tid = cx.id.to_owned();
        let row_hint = cx.ui.cell.as_ref().filter(|c| c.table == cx.id).map(|c| c.row.clone());
        let zone = row().key(format!("table-insert-col-{j}")).absolute(x - ZONE / 2.0, y + RAIL / 2.0 - ZONE / 2.0).size(ZONE, ZONE).center()
            .hover_group_shared(g.clone()).hover_group_pointer().cursor(rune::Cursor::Pointer)
            .child(plus_dot(p))
            // Preview of the new column's position, clipped by the scroller to the table.
            .child(el().absolute(ZONE / 2.0 - 1.0, ZONE / 2.0 + RAIL / 2.0 + RAIL_GAP - 1.0).size(2.0, 4000.0).fill(p.accent).group_opacity(0.0, 1.0))
            .on_press_tx(move |s: &mut S, tx| {
                if let Some(key) = crate::table::insert_col_at(lens(s), &tid, j, row_hint.as_deref(), tx.clock()) { tx.focus(key, false); }
                tx.instant();
            });
        stage = stage.child(zone);
    }
    stage
}

/// The "+" an insertion dot grows into while hovered.
fn plus_dot(p: &Pal) -> El {
    row().size(16.0, 16.0).radius(8.0).center().fill(p.accent)
        .child(notion_ui::icons::ic(&notion_ui::icons::PLUS, 12.0, rune::Color::WHITE))
        .group_opacity(0.0, 1.0)
}

/// Press, drag and release on a rail segment: a click selects the row/column and opens its
/// menu, a drag moves it to where it's dropped.
#[allow(clippy::too_many_arguments)]
fn rail_drag<S: 'static>(lens: fn(&mut S) -> EditorMut<'_>, s: &mut S, ev: &mut rune::Drag, tx: &mut rune::Tx, table: &str, id: &str, row: bool, scroller: &str) {
    if ev.cancelled() { lens(s).editor.table_move = None; tx.instant(); return; }
    let moved = if row { ev.dy.abs() > 4.0 } else { ev.dx.abs() > 4.0 };
    match ev.phase {
        rune::Phase::Down => {}
        rune::Phase::Move if moved => {
            let point = ev.window_point();
            // Probe inside the table: right of the row rail, or below the column rail.
            let probe = if row { [point[0] + 30.0, point[1]] } else { [point[0], point[1] + 24.0] };
            let (table, id) = (table.to_owned(), id.to_owned());
            if lens(s).editor.table_move.is_none() {
                let state = lens(s);
                let to = crate::table::grid_of(state.records, &table).and_then(|(rows, cols)| if row { rows.iter().position(|x| *x == id) } else { cols.iter().position(|x| *x == id) }).unwrap_or(0);
                state.editor.table_menu = None;
                state.editor.table_move = Some(crate::table::Moving { table: table.clone(), row, id: id.clone(), to });
            }
            tx.elements_at_in(scroller.to_owned(), probe[0], probe[1], move |s: &mut S, picked, tx| {
                let state = lens(s);
                let Some((rows, cols)) = crate::table::grid_of(state.records, &table) else { return };
                let Some((r, c)) = picked.iter().filter_map(|p| p.key()).find_map(|k| crate::table::parse_cell_key(k, &rows, &cols)) else { return };
                let to = if row { rows.iter().position(|x| *x == r) } else { cols.iter().position(|x| *x == c) };
                if let (Some(to), Some(m)) = (to, state.editor.table_move.as_mut()) { if m.to != to { m.to = to; tx.instant(); } }
            });
            tx.instant();
        }
        rune::Phase::Move => {}
        rune::Phase::Up => {
            let state = lens(s);
            if let Some(m) = state.editor.table_move.take() {
                let mut state = state;
                crate::table::move_to(state.reborrow(), &m.table, m.row, &m.id, m.to, tx.clock());
                if let Some(c) = &state.editor.table_cell { tx.focus(format!("table-input-{}-{}", c.row, c.col), false); }
            } else {
                let key = if row { crate::table::select_row(lens(s), table, id) } else { crate::table::select_col(lens(s), table, id) };
                let kind = if row { MenuKind::Row(id.to_owned()) } else { MenuKind::Col(id.to_owned()) };
                lens(s).editor.table_menu = Some(Menu { table: table.to_owned(), kind, danger: None });
                if let Some(key) = key { tx.focus(key, false); }
            }
            tx.instant();
        }
    }
}

fn column_color(table: &Table, j: usize) -> &str {
    table.colors.get(j).map(String::as_str).unwrap_or("default")
}
/// Notion's cell background: the column's colour tint when set, otherwise the grey
/// of a header row or header column.
/// A header row sits on the tinted frame, so only a column colour fills it.
fn cell_background(table: &Table, p: &Pal, header: bool, j: usize) -> Option<rune::Color> {
    let color = column_color(table, j);
    if color != "default" && color != "default_background" && color.ends_with("_background") {
        Some(p.notion_color(color))
    } else if !header && table.row_header && j == 0 {
        Some(p.table_frame_bg)
    } else {
        None
    }
}
/// A column's text colour, or the normal text ink (a database header's muted ink in the
/// header row).
fn cell_ink(table: &Table, p: &Pal, header: bool, j: usize) -> rune::Color {
    let color = column_color(table, j);
    if color != "default" && color != "default_background" && !color.ends_with("_background") {
        p.notion_color(color)
    } else if header {
        p.text_muted
    } else {
        p.text
    }
}
/// The header row's text style: a database's column header.
fn cell_style(typography: PageTypography, header: bool) -> rune::TextStyle {
    if header { T::CHROME_SMALL } else { typography.style("text") }
}
/// The left edge of column `j` (or the right edge of the last for `j == n`) from the table's
/// outer left edge.
fn col_edge<S: 'static>(cx: &Ctx<'_, S>, j: usize) -> f32 {
    cx.off + cx.xs[j]
}
fn table_row<S: 'static>(cx: &Ctx<'_, S>, index: usize, inset: f32, header: bool, pins: (f32, f32)) -> El {
    let (table, id, p, lens, read_only) = (cx.t, cx.id, cx.p, cx.lens, cx.read_only);
    let (row_id, cells) = &table.rows[index];
    let min_h = if header { HEADER_H } else { 36.0 };
    let moving_this = cx.ui.moving.as_ref().is_some_and(|m| m.table == id && m.row && m.id == *row_id);
    // `inset` is where this row's box starts from the table's outer left edge: the header row
    // spans the frame and pads its cells in by the card inset, body rows sit in the card.
    let mut line = row().w_full().min_h(min_h).pl(cx.off - inset);
    if moving_this { line = line.fill(p.hover); }
    // Fills at the card's (or frame's) corners follow its rounding.
    let first_body = usize::from(cx.has_header);
    let last_row = table.rows.len() - 1;
    let mut strips = Vec::new();
    let round = if header { FRAME_RADIUS - 1.0 - cx.off } else { CARD_RADIUS - 1.0 };
    for (j, cell) in cells.iter().enumerate() {
        let col_id = &table.columns[j].0;
        let width = cx.widths[j];
        let active = cx.ui.cell.as_ref().filter(|a| a.table==id && a.row==*row_id && a.col==*col_id);
        let ink = cell_ink(table, p, header, j);
        let (first_col, last_col) = (j == 0, j + 1 == cells.len());
        let (top_row, bottom_row) = (header || index == first_body, !header && index == last_row);
        let corner = |on: bool| if on { round } else { 0.0 };
        // Body cells are split by hairlines like a database's rows, and between columns too;
        // the header row has no lines, like a database's.
        let right_border = if !header && !last_col { 1.0 } else { 0.0 };
        let bottom_border = if !header && !bottom_row { 1.0 } else { 0.0 };
        let mut item = col().key(format!("table-cell-{row_id}-{col_id}")).w(width).min_h(min_h).px(12.0).py(if header {4.0} else {6.0})
            .border_sides([0.0, right_border, bottom_border, 0.0], p.table_row_divider)
            .corners([corner(top_row && first_col), corner(top_row && last_col), corner(bottom_row && last_col), corner(bottom_row && first_col)]);
        if header { item = item.justify_center(); }
        if let Some(fill) = cell_background(table, p, header, j) { item = item.fill(fill); }
        let moving_col = cx.ui.moving.as_ref().is_some_and(|m| m.table == id && !m.row && m.id == *col_id);
        if moving_col { item = item.fill(p.hover); }
        if cx.doomed(index, j) {item=item.fill(p.danger.alpha(0.14));}
        if let Some(cell_state) = active {
            let mut input = cell_input(cell_state, row_id, col_id, ink, p, cell_style(cx.typography, header), lens);
            if cx.range.is_some_and(|((r0, r1), (c0, c1))| r0 != r1 || c0 != c1) {
                // The input handles its own presses, bypassing the surrounding cell's drag.
                // Clear the range even if the click lands at the current caret offset.
                input = input.caret(rune::Color::TRANSPARENT, rune::Color::TRANSPARENT)
                    .on_any_press(move |s: &mut S, button, point, tx| {
                        if button == rune::PointerButton::Primary && point.x >= 0.0 && point.x < point.w
                            && point.y >= 0.0 && point.y < point.h && lens(s).editor.table_menu.is_none()
                        {
                            lens(s).editor.table_range = None;
                            tx.instant();
                        }
                    });
            }
            item = item.child(input);
        } else {
            let marks: Vec<(usize, usize, bool)> = cx.find.iter()
                .filter(|m| m.cell.as_ref().is_some_and(|(r, c)| r == row_id && c == col_id))
                .map(|m| (m.start, m.end, m.current)).collect();
            item = item.child(cell_lines(cell, p, ink, cell_style(cx.typography, header), &marks));
            if !read_only { item = item.cursor(rune::Cursor::Text); }
        }
        if !read_only {
            let (tid, rid, cid, scroller) = (id.to_owned(), row_id.clone(), col_id.clone(), cx.scroller.clone());
            item = item.drag_threshold(0.0).on_drag(move |s: &mut S, ev, tx| cell_drag(lens, s, ev, tx, &tid, &rid, &cid, &scroller));
            let (tid, row_key, col) = (id.to_owned(), row_id.clone(), col_id.clone());
            item = item.on_secondary_press(move |s: &mut S, _, tx| {
                let state = lens(s);
                let inside = state.editor.table_range.as_ref().filter(|r| r.table == tid).and_then(|r| {
                    let (rows, cols) = crate::table::grid_of(state.records, &tid)?;
                    let ((r0, r1), (c0, c1)) = crate::table::range_bounds(r, &rows, &cols)?;
                    let (ri, ci) = (rows.iter().position(|x| *x == row_key)?, cols.iter().position(|x| *x == col)?);
                    Some((r0..=r1).contains(&ri) && (c0..=c1).contains(&ci))
                }).unwrap_or(false);
                if !inside && crate::table::open(lens(s), &tid, &row_key, &col) { tx.focus(format!("table-input-{row_key}-{col}"), false); }
                lens(s).editor.table_menu = Some(Menu { table: tid.clone(), kind: MenuKind::Cell { row: row_key.clone(), col: col.clone() }, danger: None });
                tx.instant();
            });
            // Resize strip on the cell's right edge; every strip of the column lights together.
            if j + 1 < cells.len() {
            let table_id=id.to_owned(); let col=col_id.clone(); let next=table.columns[j+1].0.clone();
            let (left_w, right_w, factor) = ((table.columns[j].1 * cx.factor).max(MIN_COL), (table.columns[j+1].1 * cx.factor).max(MIN_COL), cx.factor);
            let g = format!("table-rs-{id}-{col_id}");
            let resize=row().key(format!("table-resize-{index}-{col_id}"))
                // Centred on the column edge, like the line drawn while resizing; added to the
                // row after every cell so the next cell doesn't cover its right half.
                .pin(Some(col_edge(cx, j + 1) - inset - 4.0),Some(0.0),None,Some(0.0)).w(8.0).justify_center()
                .hover_group_shared(g).hover_group_pointer()
                .child(el().w(2.0).h_full().fill(p.accent).group_opacity(0.0,1.0))
                .cursor(rune::Cursor::ResizeColumn).drag_threshold(0.0)
                .on_drag(move |s: &mut S,ev,tx| {
                    let refocus = crate::table::resize_drag(lens(s),&table_id,(&col,left_w),(&next,right_w),factor,ev.dx,ev.phase,ev.cancelled(),tx.clock());
                    if matches!(ev.phase, rune::Phase::Up) {
                        match &lens(s).editor.table_cell { Some(c) if refocus => tx.focus(format!("table-input-{}-{}",c.row,c.col),false), _ => tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false) }
                    }
                    tx.instant();
                });
            strips.push(resize);
            }
        }
        line=line.child(item);
    }
    if !read_only {
        line = row_rail(cx, line, index, inset, pins);
    }
    // Draw one continuous perimeter, following each row's actual (possibly wrapped)
    // height. The body under a header is inset, so use the grid's column coordinates.
    if let Some(((first, last), (left, right))) = cx.outline.filter(|((a, b), _)| (*a..=*b).contains(&index)) {
        let top = if index == first { 2.0 } else { 0.0 };
        let bottom = if index == last { 2.0 } else { 0.0 };
        line = line.child(el().key(format!("table-cell-outline-{row_id}"))
            .pin(Some(col_edge(cx, left) - inset), Some(0.0), None, Some(0.0))
            .w(cx.xs[right + 1] - cx.xs[left])
            .corners([top, top, bottom, bottom])
            .border_sides([top, 2.0, bottom, 2.0], rune::color::hex("#2783de").unwrap()));
    }
    // Drop line where a dragged row would land.
    if let Some(m) = cx.ui.moving.as_ref().filter(|m| m.table == id && m.row) {
        let from = cx.rows.iter().position(|r| *r == m.id).unwrap_or(0);
        if m.to == index && m.to != from {
            // Across the table's whole outer width, as the column move line runs its height.
            let bar = el().key("table-move-line").w(cx.outer).h(2.0).fill(p.accent);
            line = line.child(if m.to < from { bar.pin(Some(-inset), Some(-1.0), None, None) } else { bar.pin(Some(-inset), None, None, Some(-1.0)) });
        }
    }
    line.children(strips)
}

/// The row's rail segment and the insertion dot(s) on its edges, pinned left of the row.
fn row_rail<S: 'static>(cx: &Ctx<'_, S>, mut line: El, index: usize, inset: f32, pins: (f32, f32)) -> El {
    let (p, lens) = (cx.p, cx.lens);
    let row_id = &cx.rows[index];
    let left = RAIL_X - inset;
    let selected = cx.full_rows().is_some_and(|(a, b)| (a..=b).contains(&index));
    let (tid, rid, scroller) = (cx.id.to_owned(), row_id.clone(), cx.scroller.clone());
    line = line.child(row().key(format!("table-row-menu-{row_id}")).pin(Some(left), Some(pins.0), None, Some(pins.1)).w(RAIL)
        .cursor(rune::Cursor::Pointer).drag_threshold(0.0)
        .on_drag(move |s: &mut S, ev, tx| rail_drag(lens, s, ev, tx, &tid, &rid, true, &scroller))
        .child(rail_look(cx, selected)));
    let col_hint = cx.ui.cell.as_ref().filter(|c| c.table == cx.id).map(|c| c.col.clone());
    let mut edges = vec![(index, true)];
    if index + 1 == cx.rows.len() { edges.push((index + 1, false)); }
    for (at, top) in edges {
        let zx = left + RAIL / 2.0 - ZONE / 2.0;
        let g = format!("table-ins-{}-r{at}", cx.id);
        let tid = cx.id.to_owned(); let col_hint = col_hint.clone();
        let zone = row().key(format!("table-insert-row-{at}")).size(ZONE, ZONE).center()
            .hover_group_shared(g).hover_group_pointer().cursor(rune::Cursor::Pointer)
            .child(plus_dot(p))
            // Preview line across the table where the new row goes.
            .child(el().absolute(-zx - inset, ZONE / 2.0 - 1.0).size(cx.outer, 2.0).fill(p.accent).group_opacity(0.0, 1.0))
            .on_press_tx(move |s: &mut S, tx| {
                if let Some(key) = crate::table::insert_row_at(lens(s), &tid, at, col_hint.as_deref(), tx.clock()) { tx.focus(key, false); }
                tx.instant();
            });
        let zone = if top { zone.pin(Some(zx), Some(-ZONE / 2.0), None, None) } else { zone.pin(Some(zx), None, None, Some(-ZONE / 2.0)) };
        line = line.child(zone);
    }
    line
}

/// Press in a cell puts the caret there (shift extends the selection from the caret's cell);
/// dragging on selects the cells passed over.
#[allow(clippy::too_many_arguments)]
fn cell_drag<S: 'static>(lens: fn(&mut S) -> EditorMut<'_>, s: &mut S, ev: &mut rune::Drag, tx: &mut rune::Tx, table: &str, row: &str, col: &str, scroller: &str) {
    if ev.cancelled() { return; }
    match ev.phase {
        rune::Phase::Down => {
            let state = lens(s);
            let active = state.editor.table_cell.as_ref().is_some_and(|c| c.table == table);
            if tx.mods().shift && active {
                crate::table::drag_to(lens(s), table, row, col);
                if let Some(c) = &lens(s).editor.table_cell { tx.focus(format!("table-input-{}-{}", c.row, c.col), false); }
            } else if crate::table::open(lens(s), table, row, col) {
                tx.focus(format!("table-input-{row}-{col}"), false);
            }
            tx.instant();
        }
        rune::Phase::Move => {
            if ev.dx.abs() < 3.0 && ev.dy.abs() < 3.0 { return; }
            let point = ev.window_point();
            let table = table.to_owned();
            tx.elements_at_in(scroller.to_owned(), point[0], point[1], move |s: &mut S, picked, tx| {
                let state = lens(s);
                let Some((rows, cols)) = crate::table::grid_of(state.records, &table) else { return };
                if let Some((r, c)) = picked.iter().filter_map(|p| p.key()).find_map(|k| crate::table::parse_cell_key(k, &rows, &cols)) {
                    let before = format!("{:?}", state.editor.table_range);
                    crate::table::drag_to(lens(s), &table, &r, &c);
                    if format!("{:?}", lens(s).editor.table_range) != before { tx.instant(); }
                }
            });
        }
        rune::Phase::Up => {}
    }
}

fn cell_input<S: 'static>(cell_state: &crate::table::Cell, row_id: &str, col_id: &str, ink: rune::Color, p: &Pal, style: rune::TextStyle, lens: fn(&mut S) -> EditorMut<'_>) -> El {
    rune::text_input(&cell_state.edit, style)
        .key(format!("table-input-{row_id}-{col_id}"))
        .w_full().color(ink).caret(p.caret,p.text_selection)
        .on_edit(move |s: &mut S| &mut lens(s).editor.table_cell.as_mut().expect("active table cell").edit)
        .on_input_change(move |s: &mut S,tx| { lens(s).editor.table_range = None; crate::table::commit(lens(s),tx.clock()); tx.instant(); })
        .on_input_copy(move |s: &mut S,_cut,_tx| crate::table::copy(lens(s)))
        .on_input_paste(move |s: &mut S,content,tx| {let handled=crate::table::paste(lens(s),content.text(),tx.clock()); if handled { if let Some(cell)=&lens(s).editor.table_cell {tx.focus(format!("table-input-{}-{}",cell.row,cell.col),false);} tx.instant();} handled})
        .on_input_key(move |s: &mut S,ev,tx| {
            if ev.is_command('c') {
                if let Some(content)=crate::table::copy(lens(s)) {tx.copy_rich(content);return true;}
            }
            if ev.is_command('z') {
                let mut state = lens(s);
                let cell = state.editor.table_cell.take();
                state.editor.table_range = None;
                crate::input::history(&mut state, ev.mods.shift, tx.clock());
                // Undo can remove the row or column that owned the input.
                let key = cell.and_then(|cell| {
                    let (rows, cols) = crate::table::grid_of(state.records, &cell.table)?;
                    if !rows.contains(&cell.row) || !cols.contains(&cell.col) { return None; }
                    crate::table::open(state.reborrow(), &cell.table, &cell.row, &cell.col)
                        .then(|| format!("table-input-{}-{}", cell.row, cell.col))
                });
                tx.focus(key.unwrap_or_else(|| format!("editor-scroll-{}", state.editor.page_id())), false);
                tx.instant(); return true;
            }
            let mark = if ev.is_command('b') { Some(rune_edit::Mark::Bold) }
                else if ev.is_command('i') { Some(rune_edit::Mark::Italic) }
                else if ev.is_command('u') { Some(rune_edit::Mark::Underline) } else { None };
            if let Some(mark) = mark {
                if let Some(cell) = lens(s).editor.table_cell.as_mut() { cell.edit.toggle_mark(mark); }
                crate::table::commit(lens(s), tx.clock()); tx.instant(); return true;
            }
            crate::table::key(lens(s), ev, tx)
        })
}

/// A cell for reading: its segments split at newline boundaries into
/// lines -- Notion keeps soft breaks in a cell as "\n" inside the segment
/// text -- so each line lays out (and wraps) on its own like in the browser.
fn cell_lines(cell: &[Segment], p: &Pal, ink: rune::Color, style: rune::TextStyle, marks: &[(usize, usize, bool)]) -> El {
    let mut lines: Vec<Vec<Segment>> = vec![Vec::new()];
    for part in cell {
        let mut pieces = part.text.split('\n');
        if let Some(first) = pieces.next() {
            if !first.is_empty() {
                lines.last_mut().unwrap().push(Segment { text: first.to_owned(), marks: part.marks.clone() });
            }
        }
        for piece in pieces {
            lines.push(Vec::new());
            if !piece.is_empty() {
                lines.last_mut().unwrap().push(Segment { text: piece.to_owned(), marks: part.marks.clone() });
            }
        }
    }
    let mut stack = col().w_full();
    // Find marks are bytes of the whole cell; each line starts one "\n" after the last.
    let mut at = 0;
    for line in &lines {
        let len: usize = line.iter().map(|s| s.text.len()).sum();
        let content = rich_text_word(line, " ", style, p).text_highlights(marks.iter().filter_map(|&(start, end, current)| {
            let (start, end) = (start.max(at), end.min(at + len));
            (start < end).then(|| super::find::highlight(start - at..end - at, current, p))
        }));
        at += len + 1;
        stack = stack.child(content.color(ink));
    }
    stack
}

/// One menu entry: (icon, label, shortcut hint, choice, danger preview, checked).
type Item = (&'static rune::Icon, String, Option<&'static str>, &'static str, Option<Danger>, bool);

fn menu_panel<S: 'static>(cx: &Ctx<'_, S>, menu: &Menu) -> El {
    use notion_ui::icons as i;
    let (p, lens) = (cx.p, cx.lens);
    let plural = |n: usize, one: &str, many: &str| if n > 1 { format!("{many} ({n})") } else { one.to_owned() };
    let (nrows, ncols) = match cx.range { Some(((r0, r1), (c0, c1))) => (r1 - r0 + 1, c1 - c0 + 1), None => (1, 1) };
    let sep: Item = (&i::DOT, String::new(), None, "", None, false);
    let mut items: Vec<Item> = Vec::new();
    let (anchor, side) = match &menu.kind {
        MenuKind::Row(r) => {
            items.extend([
                (&i::ARROW_UP, "Insert row above".into(), Some("⌥⌘↑"), "above", None, false),
                (&i::ARROW_DOWN, "Insert row below".into(), Some("⌥⌘↓"), "below", None, false),
                sep.clone(),
                (&i::CHEVRON_UP, "Move up".into(), Some("⇧⌘↑"), "move-up", None, false),
                (&i::CHEVRON_DOWN, "Move down".into(), Some("⇧⌘↓"), "move-down", None, false),
                (&i::COPY, "Duplicate row".into(), None, "duplicate-row", None, false),
            ]);
            items.extend([
                sep.clone(),
                (&i::X, "Clear contents".into(), Some("⌫"), "clear", Some(Danger::Cells), false),
                (&i::TRASH_2, plural(nrows, "Delete row", "Delete rows"), None, "delete-row", Some(Danger::Row), false),
            ]);
            (format!("table-row-menu-{r}"), rune::Side::Bottom)
        }
        MenuKind::Col(c) => {
            items.extend([
                (&i::ARROW_LEFT, "Insert column left".into(), Some("⌥⌘←"), "left", None, false),
                (&i::ARROW_RIGHT, "Insert column right".into(), Some("⌥⌘→"), "right", None, false),
                sep.clone(),
                (&i::CHEVRON_LEFT, "Move left".into(), Some("⇧⌘←"), "move-left", None, false),
                (&i::CHEVRON_RIGHT, "Move right".into(), Some("⇧⌘→"), "move-right", None, false),
                (&i::ARROW_UP, "Sort ascending".into(), None, "sort-asc", None, false),
                (&i::ARROW_DOWN, "Sort descending".into(), None, "sort-desc", None, false),
            ]);
            items.extend([
                sep.clone(),
                (&i::X, "Clear contents".into(), Some("⌫"), "clear", Some(Danger::Cells), false),
                (&i::TRASH_2, plural(ncols, "Delete column", "Delete columns"), None, "delete-col", Some(Danger::Col), false),
            ]);
            (format!("table-column-menu-{c}"), rune::Side::Right)
        }
        MenuKind::Table => {
            items.extend([
                (&i::CHEVRONS_UP_DOWN, "Distribute columns evenly".into(), None, "distribute", None, false),
                sep.clone(),
                (&i::X, "Clear contents".into(), Some("⌫"), "clear", Some(Danger::Cells), false),
                (&i::TRASH_2, "Delete table".into(), None, "delete-table", Some(Danger::Table), false),
            ]);
            ("table-corner".to_owned(), rune::Side::Bottom)
        }
        MenuKind::Cell { row, col } => {
            items.extend([
                (&i::ARROW_UP, "Insert row above".into(), Some("⌥⌘↑"), "above", None, false),
                (&i::ARROW_DOWN, "Insert row below".into(), Some("⌥⌘↓"), "below", None, false),
                (&i::ARROW_LEFT, "Insert column left".into(), Some("⌥⌘←"), "left", None, false),
                (&i::ARROW_RIGHT, "Insert column right".into(), Some("⌥⌘→"), "right", None, false),
                sep.clone(),
                (&i::X, "Clear contents".into(), Some("⌫"), "clear", Some(Danger::Cells), false),
                (&i::TRASH_2, plural(nrows, "Delete row", "Delete rows"), None, "delete-row", Some(Danger::Row), false),
                (&i::TRASH_2, plural(ncols, "Delete column", "Delete columns"), None, "delete-col", Some(Danger::Col), false),
            ]);
            (format!("table-cell-{row}-{col}"), rune::Side::Bottom)
        }
    };
    let mut panel = notion_ui::widgets::popover(p).key("table-context-menu").w(250.0).raise()
        .anchored(anchor, side, rune::Align::Start, 6.0)
        // Click outside (or Esc) dismisses the menu, like the block menu.
        .modal_tx(true, move |s: &mut S, tx| { lens(s).editor.table_menu = None; tx.instant(); });
    for (icon, label, hint, choice, danger, checked) in items {
        if choice.is_empty() { panel = panel.child(el().w_full().h(1.0).my(4.0).fill(p.table_row_divider)); continue; }
        let tone = if danger == Some(Danger::Row) || danger == Some(Danger::Col) || danger == Some(Danger::Table) { p.danger } else { p.text };
        let mut item = row().key(format!("table-action-{choice}")).w_full().h(30.0).px(8.0).gap(8.0).items_center().radius(5.0).hover_fill(p.hover)
            .child(row().w(18.0).center().child(notion_ui::icons::ic(icon, 15.0, if tone == p.danger { p.danger } else { p.text_muted })))
            .child(text(label).font(T::CHROME).color(tone));
        item = item.child(row().grow(1.0).justify_end().child(if checked {
            notion_ui::icons::ic(&i::CHECK, 14.0, p.accent)
        } else if let Some(hint) = hint { text(hint).font(T::CHROME_SMALL).color(p.text_faint) } else { el() }));
        if danger.is_some() {
            item = item.on_hover_change(move |s: &mut S, on, tx| {
                if let Some(m) = lens(s).editor.table_menu.as_mut() { m.danger = if on { danger } else { None }; }
                tx.instant();
            });
        }
        panel = panel.child(item.cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
            match crate::table::menu_action(lens(s), choice, tx.clock()) {
                Some(key) => tx.focus(key, false),
                None => tx.focus(format!("editor-scroll-{}", lens(s).editor.page_id()), false),
            }
            tx.instant();
        }));
    }
    panel
}
/// Floating box above the table while it's being edited: header row and header column.
fn header_toolbar<S: 'static>(cx: &Ctx<'_, S>) -> El {
    use notion_ui::icons as i;
    let (p, lens) = (cx.p, cx.lens);
    let mut bar = notion_ui::widgets::floating(p, row().padding(3.0).gap(2.0).radius(8.0).items_center())
        .key("table-header-toolbar")
        // Right-aligned, floating just above the column rail.
        .pin(None, Some(RAIL_Y - 6.0 - 30.0), Some(0.0), None)
        .raise();
    for (icon, label, column, on) in [(&i::TABLE, "Header row", false, cx.t.column_header), (&i::COLUMNS_2, "Header column", true, cx.t.row_header)] {
        let tid = cx.id.to_owned();
        let tone = if on { p.accent } else { p.text_muted };
        let mut button = row().key(if column { "table-toggle-header-col" } else { "table-toggle-header-row" })
            .h(24.0).px(8.0).gap(6.0).items_center().radius(5.0).hover_fill(p.hover)
            .child(notion_ui::icons::ic(icon, 14.0, tone))
            .child(text(label).font(T::CHROME_SMALL).color(if on { p.accent } else { p.text }));
        if on { button = button.fill(p.accent.alpha(0.12)); }
        bar = bar.child(button.cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
            crate::table::toggle_header(lens(s), &tid, column, tx.clock());
            match &lens(s).editor.table_cell { Some(c) => tx.focus(format!("table-input-{}-{}", c.row, c.col), false), None => tx.focus(format!("editor-scroll-{}", lens(s).editor.page_id()), false) }
            tx.instant();
        }));
    }
    bar
}

#[cfg(test)]
mod tests {
    #[test]
    fn equation_cells_show_their_latex_inline() {
        let value = serde_json::json!([["⁍", [["e", "\\Delta t < 30\\,\\text{s}"]]]]);
        let cell = super::display_cell(&value, &notion_model::RecordMap::new());
        assert_eq!(cell[0].text, "Δt < 30 s");
    }
}
