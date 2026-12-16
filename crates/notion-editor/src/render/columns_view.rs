//! Column layouts (`column_list` / `column`): side-by-side columns with Notion's metrics,
//! nested container rendering, and the resize handles in the gaps between neighbours.
use super::*;
use notion_model::actions;

/// Notion's gap between neighbouring columns: 46 pt.
pub(crate) const GAP: f32 = 46.0;
/// Padding above and below each column's content.
pub(crate) const PADDING_Y: f32 = 12.0;
/// The narrowest a column can be dragged (points).
pub(crate) const MIN_COLUMN_WIDTH: f32 = 60.0;

/// A gap being dragged: the list, its two neighbouring columns and the drag distance.
#[derive(Clone, Debug)]
pub(crate) struct Resize {
    pub list: String,
    pub left: String,
    pub right: String,
    pub left_ratio: f32,
    pub right_ratio: f32,
    pub dx: f32,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render<S: 'static>(
    rows: &[Rc<Row>],
    index: usize,
    end: usize,
    render_one: &impl Fn(usize) -> El,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    selection: &Option<Selection>,
    icon: &dyn Fn(&Row) -> Option<El>,
    drag: &Option<crate::gutter::BlockDrag>,
    base_width: f32,
    resize: &Option<Resize>,
    read_only: bool,
) -> El {
    let r = &rows[index];
    let list_width = r.available_width(base_width).max(0.0);
    let columns: Vec<(usize, usize, &Row)> = (index + 1..end)
        .filter(|&j| rows[j].kind == "column")
        .map(|j| {
            let col_end = rows[j].container_end.unwrap_or(j + 1).min(end);
            (j, col_end, &*rows[j])
        })
        .collect();
    let count = columns.len();
    let span = (list_width - (count.saturating_sub(1)) as f32 * GAP).max(0.0);
    let mut ratios: Vec<f32> = columns.iter().map(|(_, _, col)| col.column_ratio.max(0.0)).collect();
    let base_ratios = ratios.clone();
    if let Some(active) = resize.as_ref().filter(|resize| resize.list == r.id) {
        if let (Some(li), Some(ri)) = (
            columns.iter().position(|(_, _, col)| col.id == active.left),
            columns.iter().position(|(_, _, col)| col.id == active.right),
        ) {
            if li < count && ri < count {
                let pair = active.left_ratio + active.right_ratio;
                let min_ratio = if span > 0.0 { (MIN_COLUMN_WIDTH / span).min(pair / 2.0) } else { 0.0 };
                let left = (active.left_ratio + active.dx / span.max(1.0)).clamp(min_ratio, (pair - min_ratio).max(min_ratio));
                ratios[li] = left;
                ratios[ri] = (pair - left).max(0.0);
            }
        }
    }
    let mut row_el = row()
        .key(format!("column-list-{}", r.id))
        .w_full()
        .items_stretch();
    for (ci, (col_index, col_end, column_row)) in columns.iter().enumerate() {
        let ratio = ratios.get(ci).copied().unwrap_or(0.0);
        let width = (span * ratio).max(0.0);
        let mut column_el = col()
            .key(format!("column-{}", column_row.id))
            .w(width)
            .min_w(0.0)
            .pt(PADDING_Y)
            .pb(PADDING_Y);
        let mut child = *col_index + 1;
        while child < *col_end {
            let child_el = if containers::group_end(&rows[child]).is_some() {
                containers::render(rows, child, render_one, p, lens, selection, icon, drag, base_width, resize, read_only)
            } else {
                render_one(child)
            };
            column_el = column_el.child(child_el);
            child = containers::group_end(&rows[child]).unwrap_or(child + 1);
        }
        row_el = row_el.child(column_el);
        if ci + 1 < count {
            let next_col = columns[ci + 1].2;
            let left_id = column_row.id.clone();
            let right_id = next_col.id.clone();
            let left_ratio = base_ratios.get(ci).copied().unwrap_or(1.0);
            let right_ratio = base_ratios.get(ci + 1).copied().unwrap_or(1.0);
            let active = resize.as_ref().is_some_and(|resize| {
                resize.list == r.id && resize.left == left_id && resize.right == right_id && resize.dx.abs() > 0.5
            });
            let group = format!("column-resize-{}-{ci}", r.id);
            let line_color = if active { p.accent } else { p.border };
            // Only a narrow strip in the middle of the gap takes the pointer, so the
            // right column's gutter handle and + button stay reachable in the same gap.
            let mut strip = row()
                .key(format!("column-resize-{}-{}", left_id, right_id))
                .w(8.0)
                .self_stretch()
                .justify_center()
                .hover_group_shared(group.clone())
                .hover_group_pointer()
                .child(
                    el()
                        .w(2.0)
                        .h_full()
                        .radius(1.0)
                        .fill(line_color)
                        .group_opacity(if active { 1.0 } else { 0.0 }, 1.0),
                );
            if !read_only {
                let list_id = r.id.clone();
                let handle_left = left_id.clone();
                let handle_right = right_id.clone();
                let (handle_span, handle_left_ratio, handle_right_ratio) = (span, left_ratio, right_ratio);
                strip = strip
                    .raise()
                    .cursor(rune::Cursor::ResizeColumn)
                    .drag_threshold(0.0)
                    .on_drag(move |s: &mut S, ev, tx| {
                        resize_drag(
                            lens,
                            s,
                            ev,
                            tx,
                            &list_id,
                            &handle_left,
                            &handle_right,
                            handle_left_ratio,
                            handle_right_ratio,
                            handle_span,
                        );
                    });
            }
            let handle = row().w(GAP).self_stretch().justify_center().child(strip);
            row_el = row_el.child(handle);
        }
    }
    row_el
}

#[allow(clippy::too_many_arguments)]
fn resize_drag<S: 'static>(
    lens: fn(&mut S) -> EditorMut<'_>,
    s: &mut S,
    ev: &mut rune::Drag,
    tx: &mut rune::Tx,
    list: &str,
    left: &str,
    right: &str,
    left_ratio: f32,
    right_ratio: f32,
    span: f32,
) {
    let mut state = lens(s);
    if state.env.read_only {
        return;
    }
    match ev.phase {
        rune::Phase::Down | rune::Phase::Move => {
            state.editor.column_resize = Some(Resize {
                list: list.to_owned(),
                left: left.to_owned(),
                right: right.to_owned(),
                left_ratio,
                right_ratio,
                dx: if matches!(ev.phase, rune::Phase::Down) { 0.0 } else { ev.dx },
            });
            tx.instant();
        }
        rune::Phase::Up => {
            state.editor.column_resize = None;
            if ev.cancelled() || ev.dx.abs() <= 1.0 || span <= 0.0 {
                tx.instant();
                return;
            }
            let pair = left_ratio + right_ratio;
            let min_ratio = (MIN_COLUMN_WIDTH / span).min(pair / 2.0);
            let new_left = (left_ratio + ev.dx / span).clamp(min_ratio, (pair - min_ratio).max(min_ratio));
            let new_right = (pair - new_left).max(0.0);
            let action = actions::resize_columns(
                state.records,
                &state.env.ctx,
                list,
                left,
                right,
                new_left as f64,
                new_right as f64,
            );
            crate::input::run_action(&mut state, action, tx.clock());
            tx.instant();
        }
    }
}
