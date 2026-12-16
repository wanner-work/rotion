//! Timeline view: rows as bars on a day axis by timeline_by, optional table on the left.

use super::chrome::{self, CARD_INSET, CELL_PX, ROW_H, ViewCtx};
use super::{Column, ColumnKind};
use crate::state::AppState;
use chrono::{Datelike, NaiveDate};
use notion_ui::{TextStyles as T, icons};
use rune::{Color, El, col, el, row, text};

/// Height of the month title / navigation line above the day labels.
const HEADER_ROW_H: f32 = 32.0;
/// Height of the row with the day labels, aligned with the left table's header.
const LABEL_H: f32 = 28.0;
/// Total header height shared by the left table card and the axis.
const HEADER_H: f32 = HEADER_ROW_H + LABEL_H;
/// Height of a timeline bar inside its 36 pt row.
const BAR_H: f32 = 28.0;
/// Width of the title column of the left table.
const LEFT_W: f32 = 280.0;
/// Width of every additional visible property column in the left table.
const EXTRA_COL_W: f32 = 140.0;
/// Notion's red for today's marker and its day badge.
const TODAY_RED: &str = "#eb5757";
/// Viewport width used before the axis has been measured.
const FALLBACK_FULL_W: f32 = 720.0;
const FALLBACK_INLINE_W: f32 = 420.0;

/// The timeline's zoom preference (`timeline_preference.zoomLevel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zoom {
    Hours,
    Day,
    Week,
    BiWeek,
    Month,
    Quarter,
    Year,
}

impl Zoom {
    fn from_format(format: &serde_json::Value) -> Self {
        Self::from_name(format["timeline_preference"]["zoomLevel"].as_str())
    }

    fn from_name(name: Option<&str>) -> Self {
        match name {
            Some("hours") => Self::Hours,
            Some("day") => Self::Day,
            Some("week") => Self::Week,
            Some("bi_week") | Some("biweek") => Self::BiWeek,
            Some("month") => Self::Month,
            Some("quarter") => Self::Quarter,
            Some("year") => Self::Year,
            _ => Self::Week,
        }
    }

    /// Width of one day column in points. The widths make each zoom show roughly its named
    /// span in a normal timeline viewport (a week, a month, a quarter, a year).
    fn day_width(self) -> f32 {
        match self {
            Self::Hours => 320.0,
            Self::Day => 240.0,
            Self::Week => 80.0,
            Self::BiWeek => 44.0,
            Self::Month => 18.0,
            Self::Quarter => 5.0,
            Self::Year => 1.5,
        }
    }

    /// How many days the previous/next controls move the anchor.
    fn period_days(self) -> i64 {
        match self {
            Self::Hours | Self::Day => 1,
            Self::Week => 7,
            Self::BiWeek => 14,
            Self::Month => 30,
            Self::Quarter => 91,
            Self::Year => 365,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Hours => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::BiWeek => "two weeks",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
        }
    }

    /// Month/quarter/year show month names in the header; day-level zooms show day numbers.
    fn shows_months(self) -> bool {
        matches!(self, Self::Month | Self::Quarter | Self::Year)
    }
}

/// Everything the axis needs to draw its header, grid and bars.
struct Axis<'a> {
    rows: &'a [String],
    date_property: &'a str,
    bar_columns: &'a [Column],
    zoom: Zoom,
    anchor: i64,
    today_day: i64,
    has_table: bool,
    loading: bool,
    viewport_w: f32,
    visible_days: f32,
    total_days: i64,
}

/// The timeline view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let state = ctx.state(s).cloned().unwrap_or_default();
    let format = ctx.format(s);
    let date_property = format["timeline_by"].as_str().unwrap_or_default().to_owned();
    let has_date_property = super::property_column(&s.records, ctx.block_id, &date_property).is_some_and(|column| {
        matches!(column.kind, ColumnKind::Date | ColumnKind::CreatedTime | ColumnKind::LastEditedTime)
    });
    if !has_date_property {
        return chrome::body(
            ctx,
            chrome::frame(ctx.key("timeline-frame"), pal).padding(CARD_INSET).child(
                chrome::card(ctx.key("timeline-card"), pal).w_full().child(chrome::note(
                    &icons::CHART_GANTT,
                    "Timeline view",
                    "Choose a date property to place rows on the timeline",
                    pal,
                )),
            ),
            false,
        );
    }

    let rows = ctx.rows(s);
    let loading = state.loading && rows.is_empty();
    let zoom = Zoom::from_format(&format);
    let show_table = format["timeline_show_table"].as_bool().unwrap_or(true);
    let today_day = super::date_day(super::today());
    let viewport_w = if state.timeline_viewport > 1.0 {
        state.timeline_viewport
    } else if ctx.inline {
        FALLBACK_INLINE_W
    } else {
        FALLBACK_FULL_W
    };
    let visible_days = visible_days(zoom, viewport_w);
    let anchor = state
        .anchor_day
        .unwrap_or_else(|| centered_anchor(today_day, zoom, viewport_w));
    let table_columns = if show_table { timeline_table_columns(s, ctx) } else { Vec::new() };
    let bar_columns = super::view_properties(&s.records, ctx.block_id, ctx.view_id, "timeline_properties");
    let total_days = total_days(zoom);

    let axis = Axis {
        rows: &rows,
        date_property: &date_property,
        bar_columns: &bar_columns,
        zoom,
        anchor,
        today_day,
        has_table: show_table,
        loading,
        viewport_w,
        visible_days,
        total_days,
    };

    let left = show_table.then(|| left_table(s, ctx, &rows, &table_columns, loading));
    let frame = chrome::frame(ctx.key("timeline-frame"), pal).padding(CARD_INSET).child(
        row()
            .w_full()
            .items_start()
            .gap(if show_table { 8.0 } else { 0.0 })
            .children(left)
            .child(axis_view(s, ctx, &axis)),
    );
    chrome::body(ctx, frame, false)
}

/// The first visible day when no anchor is stored: half a viewport before today, so today
/// sits in the middle of the axis like Notion and items around it are visible.
fn centered_anchor(today_day: i64, zoom: Zoom, viewport_w: f32) -> i64 {
    let span = visible_days(zoom, viewport_w);
    today_day - (span.floor() as i64) / 2
}

fn visible_days(zoom: Zoom, viewport_w: f32) -> f32 {
    (viewport_w.max(1.0) / zoom.day_width()).max(1.0)
}

/// How many day columns the canvas holds: enough to scroll sideways at every zoom. Month-level
/// zooms only draw month grid lines, so their canvas can span years without many elements.
fn total_days(zoom: Zoom) -> i64 {
    let target = (5200.0 / zoom.day_width()).ceil() as i64;
    let cap = if zoom.shows_months() { 1460 } else { 400 };
    target.clamp(42, cap)
}

fn column_width(column: &Column) -> f32 {
    if column.kind == ColumnKind::Title { LEFT_W } else { EXTRA_COL_W }
}

/// The visible columns of the left table, in `timeline_table_properties` order.
fn timeline_table_columns(s: &AppState, ctx: &ViewCtx) -> Vec<Column> {
    let format = ctx.format(s);
    let schema = super::schema(&s.records, ctx.block_id);
    let mut columns = Vec::new();
    for property in format["timeline_table_properties"].as_array().into_iter().flatten() {
        if !property["visible"].as_bool().unwrap_or(false) {
            continue;
        }
        let Some(id) = property["property"].as_str() else { continue };
        if columns.iter().any(|column: &Column| column.id == id) {
            continue;
        }
        let Some(spec) = schema.get(id) else { continue };
        columns.push(super::column_of(id, spec, 0.0));
    }
    if columns.is_empty() {
        if let Some((id, spec)) = schema.iter().find(|(_, spec)| spec["type"].as_str() == Some("title")) {
            columns.push(super::column_of(id, spec, 0.0));
        }
    }
    columns
}

/// The left table card: property header, one row per page and a "New" row.
fn left_table(s: &AppState, ctx: &ViewCtx, rows: &[String], columns: &[Column], loading: bool) -> El {
    let pal = ctx.pal;
    let width: f32 = columns.iter().map(column_width).sum::<f32>().max(LEFT_W);
    let header = row()
        .key(ctx.key("timeline-left-header"))
        .w_full()
        .h(HEADER_H)
        .items_end()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .children(columns.iter().map(|column| left_header_cell(ctx, column)));

    let mut card = chrome::card(ctx.key("timeline-card"), pal).w(width).child(header);
    for row_id in rows {
        card = card.child(left_row(s, ctx, row_id, columns));
    }
    if loading {
        card = card.child(chrome::loading(pal));
    }
    card.child(new_page_row(ctx))
}

fn left_header_cell(ctx: &ViewCtx, column: &Column) -> El {
    let pal = ctx.pal;
    row()
        .key(ctx.key(format!("timeline-col-{}", column.id)))
        .w(column_width(column))
        .h(LABEL_H)
        .px(CELL_PX)
        .center_y()
        .child(
            text(column.name.clone())
                .font(T::CHROME_SMALL)
                .color(pal.text_muted)
                .truncate(),
        )
}

/// One row of the left table: page icon and title, then any visible extra properties. The
/// whole row opens the page, like a table row.
fn left_row(s: &AppState, ctx: &ViewCtx, row_id: &str, columns: &[Column]) -> El {
    let pal = ctx.pal;
    let title = chrome::row_title(s, row_id);
    let active = s.db_menu.as_ref().is_some_and(|menu| menu.page == row_id);
    let mut line = row()
        .key(ctx.key(format!("timeline-row-{row_id}")))
        .w_full()
        .h(ROW_H)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
        .fill(if active { pal.hover } else { Color::TRANSPARENT })
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE);
    for column in columns {
        if column.kind == ColumnKind::Title {
            line = line.child(
                row()
                    .key(ctx.key(format!("timeline-title-{row_id}")))
                    .w(column_width(column))
                    .h_full()
                    .px(CELL_PX)
                    .gap(6.0)
                    .center_y()
                    .child(chrome::row_icon(s, row_id, 15.0, pal))
                    .child(
                        text(title.clone())
                            .font(T::CHROME)
                            .color(pal.text)
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
        } else {
            line = line.child(
                row()
                    .key(ctx.key(format!("timeline-cell-{row_id}-{}", column.id)))
                    .w(column_width(column))
                    .h_full()
                    .px(CELL_PX)
                    .center_y()
                    .children(chrome::value_el(s, row_id, column, pal)),
            );
        }
    }
    chrome::row_menu(chrome::opens_row(line, row_id, pal), row_id, ctx.block_id)
}

fn new_page_row(ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let block = ctx.block_id.to_owned();
    let view = ctx.view_id.to_owned();
    row()
        .key(ctx.key("timeline-new"))
        .w_full()
        .h(ROW_H)
        .px(CELL_PX)
        .gap(6.0)
        .center_y()
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| s.add_db_page(&block, &view, true, tx))
        .child(icons::ic(&icons::PLUS, 15.0, pal.text_faint))
        .child(text("New").font(T::CHROME).color(pal.text_faint))
}

/// The right side: month title and navigation, then the sideways-scrolling day grid.
fn axis_view(s: &AppState, ctx: &ViewCtx, axis: &Axis) -> El {
    let pal = ctx.pal;
    let center_day = axis.anchor + (axis.visible_days / 2.0).floor() as i64;
    let month = super::day_date(center_day).format("%B %Y").to_string();
    let header = row()
        .key(ctx.key("timeline-axis-header"))
        .w_full()
        .h(HEADER_ROW_H)
        .px(CELL_PX)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .child(text(month).font(T::CHROME_MEDIUM).color(pal.text).truncate()),
        )
        .child(navigation(ctx, axis.zoom, axis.today_day, axis.viewport_w));

    let day_w = axis.zoom.day_width();
    let total_days = axis.total_days;
    let canvas_w = total_days as f32 * day_w;
    let extra_rows = usize::from(axis.has_table) + usize::from(axis.loading && axis.has_table);
    let stage_h = LABEL_H + (axis.rows.len() + extra_rows) as f32 * ROW_H;
    let stage = timeline_stage(s, ctx, axis, day_w, total_days, canvas_w, stage_h);

    let block_measure = ctx.block_id.to_owned();
    // Anchor in the inner key so previous/next/today start again at the anchor day.
    let scroller = row()
        .key(ctx.key("timeline-scroll"))
        .w_full()
        .min_w(0.0)
        .items_start()
        .on_layout_tx(move |s: &mut AppState, rect, tx| {
            if let Some(state) = s.db.get_mut(&block_measure) {
                let width = rect[2];
                if width > 1.0 && (state.timeline_viewport - width).abs() > 0.5 {
                    state.timeline_viewport = width;
                    tx.instant();
                }
            }
        })
        .child(
            row()
                .key(ctx.key(format!("timeline-axis-{}", axis.anchor)))
                .w_full()
                .min_w(0.0)
                .items_start()
                .scroll_x()
                .child(stage),
        );

    let arrow_top = HEADER_ROW_H
        + (LABEL_H + (axis.rows.len().max(1) as f32 * ROW_H).min(360.0)) / 2.0
        - 13.0;
    let shift = ((axis.visible_days / 4.0).round() as i64).max(1);
    let left_arrow = offscreen_target(s, axis, true).map(|target_start| {
        arrow_button(
            ctx,
            "timeline-arrow-left",
            &icons::CHEVRON_LEFT,
            "Scroll to earlier items",
            target_start,
            shift,
        )
        .absolute(6.0, arrow_top)
    });
    let right_arrow = offscreen_target(s, axis, false).map(|target_start| {
        arrow_button(
            ctx,
            "timeline-arrow-right",
            &icons::CHEVRON_RIGHT,
            "Scroll to later items",
            target_start,
            shift,
        )
        .absolute((axis.viewport_w - 6.0 - 26.0).max(6.0), arrow_top)
    });

    col()
        .key(ctx.key("timeline-axis"))
        .grow(1.0)
        .min_w(0.0)
        .child(header)
        .child(scroller)
        .children(left_arrow)
        .children(right_arrow)
}

/// The closest row completely outside the visible range on the left or right.
fn offscreen_target(s: &AppState, axis: &Axis, left: bool) -> Option<i64> {
    let visible_end = axis.anchor + axis.visible_days.ceil() as i64;
    let mut best: Option<(i64, i64)> = None;
    for row_id in axis.rows {
        let Some((start, end)) = super::row_dates(&s.records, row_id, axis.date_property) else { continue };
        let start_day = super::date_day(start);
        let end_day = end.map(super::date_day).unwrap_or(start_day).max(start_day);
        if left {
            if end_day < axis.anchor && best.is_none_or(|(edge, _)| end_day > edge) {
                best = Some((end_day, start_day));
            }
        } else if start_day >= visible_end && best.is_none_or(|(edge, _)| start_day < edge) {
            best = Some((start_day, start_day));
        }
    }
    best.map(|(_, start)| start)
}

fn arrow_button(
    ctx: &ViewCtx,
    key: &str,
    icon: &'static rune::Icon,
    label: &str,
    target_start: i64,
    shift: i64,
) -> El {
    let pal = ctx.pal;
    let block = ctx.block_id.to_owned();
    row()
        .key(ctx.key(key))
        .role("button")
        .label(label)
        .help(label)
        .size(26.0, 26.0)
        .center()
        .radius(13.0)
        .border(1.0, pal.table_card_border)
        .fill(pal.surface)
        .shadow(1.0, 2.0, pal.table_card_shadow)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .raise()
        .on_press_tx(move |s: &mut AppState, tx| {
            if let Some(state) = s.db.get_mut(&block) {
                state.anchor_day = Some(target_start - shift);
            }
            tx.instant();
        })
        .child(icons::ic(icon, 15.0, pal.text_muted))
}

fn navigation(ctx: &ViewCtx, zoom: Zoom, today_day: i64, viewport_w: f32) -> El {
    row()
        .key(ctx.key("timeline-nav"))
        .gap(2.0)
        .center_y()
        .child(step_button(
            ctx,
            "timeline-prev",
            &icons::CHEVRON_LEFT,
            format!("Previous {}", zoom.label()),
            -zoom.period_days(),
            today_day,
            zoom,
            viewport_w,
        ))
        .child(today_button(ctx, today_day, zoom, viewport_w))
        .child(step_button(
            ctx,
            "timeline-next",
            &icons::CHEVRON_RIGHT,
            format!("Next {}", zoom.label()),
            zoom.period_days(),
            today_day,
            zoom,
            viewport_w,
        ))
}

fn step_button(
    ctx: &ViewCtx,
    key: &str,
    icon: &'static rune::Icon,
    label: String,
    delta: i64,
    today_day: i64,
    zoom: Zoom,
    viewport_w: f32,
) -> El {
    let pal = ctx.pal;
    let block = ctx.block_id.to_owned();
    row()
        .key(ctx.key(key))
        .label(label)
        .w(26.0)
        .h(24.0)
        .center()
        .radius(5.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            if let Some(state) = s.db.get_mut(&block) {
                let current = state
                    .anchor_day
                    .unwrap_or_else(|| centered_anchor(today_day, zoom, viewport_w));
                state.anchor_day = Some(current + delta);
            }
            tx.instant();
        })
        .child(icons::ic(icon, 15.0, pal.text_muted))
}

fn today_button(ctx: &ViewCtx, today_day: i64, zoom: Zoom, viewport_w: f32) -> El {
    let pal = ctx.pal;
    let block = ctx.block_id.to_owned();
    row()
        .key(ctx.key("timeline-today"))
        .label("Today")
        .h(24.0)
        .px(8.0)
        .center_y()
        .radius(5.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            if let Some(state) = s.db.get_mut(&block) {
                state.anchor_day = Some(centered_anchor(today_day, zoom, viewport_w));
            }
            tx.instant();
        })
        .child(text("Today").font(T::CHROME_SMALL).color(pal.text))
}

fn timeline_stage(
    s: &AppState,
    ctx: &ViewCtx,
    axis: &Axis,
    day_w: f32,
    total_days: i64,
    canvas_w: f32,
    stage_h: f32,
) -> El {
    let pal = ctx.pal;
    let mut stage = col().key(ctx.key("timeline-stage")).w(canvas_w).h(stage_h);

    let grid_offsets: Vec<i64> = if axis.zoom.shows_months() {
        month_line_offsets(axis.anchor, total_days)
    } else {
        (0..total_days).collect()
    };
    for offset in grid_offsets {
        let x = offset as f32 * day_w;
        stage = stage.child(
            el()
                .key(ctx.key(format!("timeline-grid-{}", axis.anchor + offset)))
                .absolute(x, LABEL_H)
                .w(1.0)
                .h(stage_h - LABEL_H)
                .fill(pal.table_row_divider),
        );
    }

    let today_in_range = axis.today_day >= axis.anchor && axis.today_day < axis.anchor + total_days;
    let today_x = (axis.today_day - axis.anchor) as f32 * day_w + day_w / 2.0;
    if today_in_range {
        let red = rune::color::hex(TODAY_RED).unwrap_or(pal.danger);
        stage = stage.child(
            el()
                .key(ctx.key("timeline-today-line"))
                .absolute(today_x - 0.75, LABEL_H)
                .w(1.5)
                .h(stage_h - LABEL_H)
                .fill(red),
        );
        if axis.zoom.shows_months() {
            stage = stage.child(
                el()
                    .key(ctx.key("timeline-today-badge"))
                    .label(format!("Today, {}", super::day_date(axis.today_day)))
                    .absolute(today_x - 4.0, LABEL_H - 12.0)
                    .w(8.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(red),
            );
        } else {
            stage = stage.child(
                el()
                    .key(ctx.key("timeline-today-dot"))
                    .absolute(today_x - 3.0, LABEL_H - 3.0)
                    .w(6.0)
                    .h(6.0)
                    .radius(3.0)
                    .fill(red),
            );
        }
    }

    if axis.zoom.shows_months() {
        stage = stage.children(month_labels(ctx, axis, day_w, total_days));
    } else {
        stage = stage.children(
            (0..total_days).filter_map(|offset| day_label(ctx, axis, day_w, offset, today_x, today_in_range)),
        );
    }
    stage = stage.children(
        axis.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row_id)| timeline_bar(s, ctx, axis, row_id, index, day_w)),
    );
    stage
}

fn first_of_month(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1).unwrap_or(date)
}

fn next_month(date: NaiveDate) -> NaiveDate {
    if date.month() == 12 {
        NaiveDate::from_ymd_opt(date.year() + 1, 1, 1).unwrap_or(date)
    } else {
        NaiveDate::from_ymd_opt(date.year(), date.month() + 1, 1).unwrap_or(date)
    }
}

fn month_line_offsets(anchor: i64, total_days: i64) -> Vec<i64> {
    let mut offsets = Vec::new();
    let end = anchor + total_days;
    let mut date = first_of_month(super::day_date(anchor));
    while super::date_day(date) < end {
        let day = super::date_day(date);
        if day >= anchor {
            offsets.push(day - anchor);
        }
        date = next_month(date);
    }
    offsets
}

fn month_labels(ctx: &ViewCtx, axis: &Axis, day_w: f32, total_days: i64) -> Vec<El> {
    let pal = ctx.pal;
    let end = axis.anchor + total_days;
    let mut labels = Vec::new();
    let mut date = first_of_month(super::day_date(axis.anchor));
    while super::date_day(date) < end {
        let month_start = super::date_day(date);
        let next = next_month(date);
        let month_end = super::date_day(next);
        let visible_start = month_start.max(axis.anchor);
        let visible_end = month_end.min(end);
        if visible_end > visible_start {
            let x = (visible_start - axis.anchor) as f32 * day_w;
            let width = (visible_end - visible_start) as f32 * day_w;
            let first = labels.is_empty();
            let label = if width >= 52.0 && (first || date.month() == 1) {
                format!("{} {}", date.format("%b"), date.year())
            } else if width >= 22.0 {
                date.format("%b").to_string()
            } else {
                String::new()
            };
            if !label.is_empty() {
                labels.push(
                    row()
                        .key(ctx.key(format!("timeline-month-{}-{}", date.year(), date.month())))
                        .label(format!("{} {}", date.format("%B"), date.year()))
                        .absolute(x, 0.0)
                        .w(width)
                        .h(LABEL_H)
                        .pl(6.0)
                        .center_y()
                        .child(text(label).font(T::CHROME_SMALL).color(pal.text_muted).truncate()),
                );
            }
        }
        date = next;
    }
    labels
}

fn day_label(
    ctx: &ViewCtx,
    axis: &Axis,
    day_w: f32,
    offset: i64,
    _today_x: f32,
    _today_in_range: bool,
) -> Option<El> {
    let pal = ctx.pal;
    let day = axis.anchor + offset;
    let date = super::day_date(day);
    let is_today = day == axis.today_day;
    let number = date.day();
    let key = ctx.key(format!("timeline-day-{day}"));
    let x = offset as f32 * day_w;
    let full = format!("{} {}", date.format("%B"), number);
    let label = if is_today { format!("Today, {full}") } else { full };

    let content = if is_today {
        let red = rune::color::hex(TODAY_RED).unwrap_or(pal.danger);
        row()
            .key(ctx.key("timeline-today-badge"))
            .label(format!("Today, {number}"))
            .w(22.0)
            .h(22.0)
            .radius(11.0)
            .fill(red)
            .center()
            .child(text(number.to_string()).font(T::CHROME_SMALL).color(Color::WHITE))
    } else {
        row().child(
            text(number.to_string())
                .font(T::CHROME_SMALL)
                .color(pal.text_muted)
                .truncate(),
        )
    };
    Some(
        row()
            .key(key)
            .label(label)
            .absolute(x, 0.0)
            .w(day_w)
            .h(LABEL_H)
            .center_y()
            .justify_center()
            .child(content),
    )
}

fn timeline_bar(
    s: &AppState,
    ctx: &ViewCtx,
    axis: &Axis,
    row_id: &str,
    row_index: usize,
    day_w: f32,
) -> Option<El> {
    let pal = ctx.pal;
    let (start, end) = super::row_dates(&s.records, row_id, axis.date_property)?;
    let start_day = super::date_day(start);
    let end_day = end.map(super::date_day).unwrap_or(start_day).max(start_day);
    let left = (start_day - axis.anchor) as f32 * day_w + 1.0;
    let width = (end_day - start_day + 1) as f32 * day_w - 2.0;
    let top = LABEL_H + row_index as f32 * ROW_H + (ROW_H - BAR_H) / 2.0;
    let title = chrome::row_title(s, row_id);
    let hover_fill = if pal.dark {
        pal.table_card_bg.mix(Color::WHITE, 0.06)
    } else {
        pal.table_card_bg.mix(Color::BLACK, 0.03)
    };
    // A bar that starts left of the canvas starts off-screen (or behind the anchored view):
    // keep its icon and title at the visible left edge of the bar instead of off-screen.
    let left_pad = 7.0 + (-left).max(0.0);

    let mut card = row()
        .key(ctx.key(format!("timeline-bar-{row_id}")))
        .absolute(left, top)
        .w(width)
        .h(BAR_H)
        .pl(left_pad)
        .pr(7.0)
        .gap(5.0)
        .center_y()
        .radius(6.0)
        .border(1.0, pal.table_card_border)
        .fill(pal.table_card_bg)
        .shadow(1.0, 1.0, pal.table_card_shadow)
        .clip_rounded(6.0)
        .hover_fill(hover_fill)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .child(chrome::row_icon(s, row_id, 15.0, pal))
        .child(
            text(title)
                .font(T::CHROME)
                .color(pal.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    for column in axis.bar_columns {
        if let Some(value) = chrome::value_el(s, row_id, column, pal) {
            card = card.child(value);
        }
    }
    Some(chrome::row_menu(chrome::opens_row(card, row_id, pal), row_id, ctx.block_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Location;

    fn runtime(inline: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "timeline", inline);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        for _ in 0..3 {
            rt.frame(0.05);
        }
        rt
    }

    fn key(inline: bool, name: &str) -> String {
        if inline { format!("db-pt:{name}") } else { name.to_owned() }
    }

    fn set_zoom(rt: &mut rune::Runtime<AppState>, zoom: &str, show_table: bool) {
        rt.update(|s, _| {
            let mut format = s.records.get("collection_view", "v-timeline").unwrap().value["format"].clone();
            format["timeline_preference"]["zoomLevel"] = serde_json::json!(zoom);
            format["timeline_show_table"] = serde_json::json!(show_table);
            s.records
                .apply_operations(&[notion_model::Operation::update(
                    notion_model::Pointer::new("collection_view", "v-timeline", None),
                    serde_json::json!({"format": format}),
                )])
                .unwrap();
        });
        for _ in 0..20 {
            rt.frame(0.05);
        }
    }

    #[test]
    fn zoom_widths_and_periods_follow_the_preference() {
        assert_eq!(Zoom::from_name(None), Zoom::Week);
        assert_eq!(Zoom::from_name(Some("month")), Zoom::Month);
        assert_eq!(Zoom::from_name(Some("quarter")), Zoom::Quarter);
        assert_eq!(Zoom::Week.day_width(), 80.0);
        assert_eq!(Zoom::Month.day_width(), 18.0);
        assert_eq!(Zoom::Quarter.day_width(), 5.0);
        assert_eq!(Zoom::Week.period_days(), 7);
        assert_eq!(Zoom::Month.period_days(), 30);
        assert!(Zoom::Month.shows_months());
        assert!(Zoom::Quarter.shows_months());
        assert!(!Zoom::Week.shows_months());
    }

    #[test]
    fn centered_anchor_puts_today_in_the_middle_of_the_visible_range() {
        let today = 20_000;
        let anchor = centered_anchor(today, Zoom::Week, 720.0);
        let span = visible_days(Zoom::Week, 720.0);
        assert!((today - anchor) as f32 >= span / 2.0 - 1.0);
        assert!((today - anchor) as f32 <= span / 2.0 + 1.0);
    }

    #[test]
    fn table_rows_bars_and_today_axis_sit_in_the_frame() {
        for inline in [false, true] {
            let rt = runtime(inline);
            let frame = rt.presented(&key(inline, "timeline-frame")).expect("frame");
            let card = rt.presented(&key(inline, "timeline-card")).expect("left card");
            assert!(frame.0[2] > 0.0 && card.0[2] > 0.0);
            assert_eq!(card.0[3], HEADER_H + 11.0 * ROW_H);
            assert!(card.0[0] >= frame.0[0] && card.0[0] + card.0[2] <= frame.0[0] + frame.0[2] + 0.5);

            let row_count = rt
                .elements()
                .iter()
                .filter(|element| {
                    element
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with(&key(inline, "timeline-row-")))
                })
                .count();
            assert_eq!(row_count, 10);
            assert!(rt.find(&key(inline, "timeline-new")).is_some());

            // Dated rows have bars at their row's height; undated rows do not.
            for row_id in ["pt-1", "pt-3", "pt-4", "pt-5", "pt-6", "pt-7", "pt-8"] {
                let bar_key = key(inline, &format!("timeline-bar-{row_id}"));
                assert!(
                    rt.elements().iter().any(|element| element.key.as_deref() == Some(bar_key.as_str())),
                    "{row_id} has a bar"
                );
            }
            for row_id in ["pt-2", "pt-9", "pt-10"] {
                assert!(rt.find(&key(inline, &format!("timeline-bar-{row_id}"))).is_none());
            }

            let row = rt.presented(&key(inline, "timeline-row-pt-7")).expect("row pt-7");
            let bar = rt.presented(&key(inline, "timeline-bar-pt-7")).expect("bar pt-7");
            assert_eq!(row.0[3], ROW_H);
            assert_eq!(bar.0[3], BAR_H);
            assert!((bar.0[1] + BAR_H / 2.0 - row.0[1] - ROW_H / 2.0).abs() < 0.6);
            // Single-day pt-7 (2026-12-16) is one day wide at week zoom.
            assert!((bar.0[2] - (Zoom::Week.day_width() - 2.0)).abs() < 0.6);

            // Multi-day pt-8 (2026-12-14..18) spans five inclusive days.
            let bar = rt.presented(&key(inline, "timeline-bar-pt-8")).expect("bar pt-8");
            assert!((bar.0[2] - (5.0 * Zoom::Week.day_width() - 2.0)).abs() < 0.6);

            assert!(rt.find(&key(inline, "timeline-today-line")).is_some());
            assert!(rt.find(&key(inline, "timeline-today-badge")).is_some());
            let elements = rt.elements();
            assert!(elements.iter().any(|element| element.text.as_deref() == Some("December 2026")));
            // Day-level headers show plain day numbers, not one-letter weekdays.
            assert!(elements.iter().any(|element| element.text.as_deref() == Some("14")));
            assert!(!elements.iter().any(|element| element.text.as_deref() == Some("M 14")));
            assert!(elements.iter().any(|element| element.text.as_deref() == Some("Today")));
        }
    }

    #[test]
    fn month_zoom_and_hidden_table_use_the_same_axis() {
        let mut rt = runtime(false);
        set_zoom(&mut rt, "month", false);
        assert!(rt.find("timeline-card").is_none());
        assert!(rt.find("timeline-today-badge").is_some());
        assert!(rt.find("timeline-today-line").is_some());
        let bar = rt.presented("timeline-bar-pt-7").expect("single-day bar");
        assert!((bar.0[2] - (Zoom::Month.day_width() - 2.0)).abs() < 0.6, "bar rect {:?}", bar.0);
        let elements = rt.elements();
        assert!(elements.iter().any(|element| element.text.as_deref() == Some("December 2026")));
        assert!(elements.iter().any(|element| {
            element.text.as_deref().is_some_and(|label| label == "Dec" || label.starts_with("Dec "))
        }));
        assert!(elements
            .iter()
            .any(|element| element.key.as_deref() == Some("timeline-month-2026-12")));
        assert!(!elements.iter().any(|element| element.text.as_deref() == Some("14")));
    }

    #[test]
    fn quarter_zoom_shows_month_names_and_keeps_bars_visible() {
        let mut rt = runtime(false);
        set_zoom(&mut rt, "quarter", true);
        let elements = rt.elements();
        assert!(elements.iter().any(|element| element.key.as_deref() == Some("timeline-month-2026-10")));
        assert!(elements.iter().any(|element| element.key.as_deref() == Some("timeline-month-2026-11")));
        assert!(elements.iter().any(|element| element.key.as_deref() == Some("timeline-month-2026-12")));
        assert!(elements.iter().any(|element| element.key.as_deref() == Some("timeline-month-2027-1")));
        for month in ["Oct", "Nov", "Dec", "Jan"] {
            assert!(
                elements.iter().any(|element| {
                    element.text.as_deref().is_some_and(|label| {
                        label == month || label.starts_with(&format!("{month} "))
                    })
                }),
                "quarter header has {month}"
            );
        }
        assert!(rt.find("timeline-bar-pt-7").is_some());
        assert!(rt.find("timeline-bar-pt-8").is_some());
    }

    #[test]
    fn edge_arrows_scroll_to_offscreen_items() {
        let mut rt = runtime(false);
        let arrow = rt.find("timeline-arrow-right").expect("right arrow for later items");
        rt.pointer_down(arrow.0, arrow.1);
        rt.pointer_up(arrow.0, arrow.1);
        rt.frame(0.1);
        let moved = rt.state.db["db-pt"].anchor_day.expect("arrow sets an anchor");
        // The closest later item (pt-4, Dec 22) is brought into view near the left quarter.
        let dec22 = super::super::date_day(chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
        assert!(moved < dec22, "anchor {moved} before Dec 22");
        assert!(rt.find("timeline-bar-pt-4").is_some());

        let feb = super::super::date_day(chrono::NaiveDate::from_ymd_opt(2027, 2, 1).unwrap());
        rt.update(|s, tx| {
            s.db.get_mut("db-pt").unwrap().anchor_day = Some(feb);
            tx.instant();
        });
        rt.frame(0.1);
        let arrow = rt.find("timeline-arrow-left").expect("left arrow for earlier items");
        rt.pointer_down(arrow.0, arrow.1);
        rt.pointer_up(arrow.0, arrow.1);
        rt.frame(0.1);
        let moved = rt.state.db["db-pt"].anchor_day.unwrap();
        assert!(moved < feb, "left arrow moves the axis back to an item");
    }

    #[test]
    fn navigation_moves_the_anchor_by_one_week_and_today_recentres() {
        let mut rt = runtime(false);
        let today_day = super::super::date_day(super::super::today());
        let initial = super::centered_anchor(today_day, Zoom::Week, rt.state.db["db-pt"].timeline_viewport);
        let (x, y) = rt.find("timeline-next").expect("next");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.db["db-pt"].anchor_day, Some(initial + 7));

        let (x, y) = rt.find("timeline-prev").expect("prev");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert_eq!(rt.state.db["db-pt"].anchor_day, Some(initial));

        let (x, y) = rt.find("timeline-prev").expect("prev");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert_eq!(rt.state.db["db-pt"].anchor_day, Some(initial - 7));

        let (x, y) = rt.find("timeline-today").expect("today");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.4);
        assert_eq!(rt.state.db["db-pt"].anchor_day, Some(initial));
    }

    #[test]
    fn bar_and_left_row_clicks_open_the_page() {
        let mut rt = runtime(false);
        let (x, y) = rt.find("timeline-bar-pt-7").expect("visible bar");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let location = rt.state.tabs.active_tab().unwrap().current().unwrap().location.clone();
        assert_eq!(location, Location::Page("pt-7".into()));

        let mut rt = runtime(false);
        let (x, y) = rt.find("timeline-row-pt-1").expect("left row");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        let location = rt.state.tabs.active_tab().unwrap().current().unwrap().location.clone();
        assert_eq!(location, Location::Page("pt-1".into()));
    }
}
