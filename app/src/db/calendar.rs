//! Calendar view: month grid by calendar_by, rows as event bars.
//!
//! The grid always shows whole weeks (Sunday to Saturday) covering the shown month, 5 or 6
//! week rows. The server filters rows by the date property to the grid range; the client still
//! drops rows outside the range so stale rows from a previous month never draw after a month
//! change while the new query is in flight.

use super::chrome::{self, CARD_INSET, ViewCtx};
use super::DbState;
use crate::state::AppState;
use chrono::{Datelike, Days, NaiveDate};
use notion_model::RecordMap;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Color, El, col, row, text};
use serde_json::Value;

const DAY_HEADER_H: f32 = 28.0;
const WEEKDAY_H: f32 = 26.0;
/// Event cards show title and visible properties, so they are taller than single-line chips.
const CARD_H: f32 = 52.0;
const LANE_H: f32 = 58.0;
const MORE_H: f32 = 24.0;
/// Event lanes a week row shows before the rest collapses into "+N more".
const MAX_LANES: usize = 3;
const WEEK_H: f32 = DAY_HEADER_H + MAX_LANES as f32 * LANE_H + MORE_H;

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];
const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Notion's today marker: a solid red circle with the day number in white, same in both themes.
static TODAY_RED: std::sync::LazyLock<Color> =
    std::sync::LazyLock::new(|| rune::color::hex("#eb5757").unwrap_or(Color::BLACK));

/// The calendar view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let state = ctx.state(s).cloned().unwrap_or_default();
    let (year, month) = shown_month(&state);
    let grid = grid_range(year, month);
    let property = match calendar_property(s, ctx) {
        Some(property) => property,
        None => {
            let frame = chrome::frame(ctx.key("calendar-frame"), pal)
                .padding(CARD_INSET)
                .child(
                    chrome::card(ctx.key("calendar-card"), pal)
                        .w_full()
                        .child(chrome::note(
                            &icons::CALENDAR,
                            "Calendar view",
                            "Choose a date property to show pages on the calendar",
                            pal,
                        )),
                );
            return chrome::body(ctx, frame, false);
        }
    };
    let rows = ctx.rows(s);
    let events = events_in_grid(&s.records, &rows, &property, &grid);
    let properties = super::view_properties(&s.records, ctx.block_id, ctx.view_id, "calendar_properties");
    let today = super::today();

    let header = row()
        .key(ctx.key("calendar-header"))
        .w_full()
        .h(44.0)
        .px(14.0)
        .center_y()
        .justify_between()
        .child(
            text(format!("{} {}", MONTHS[(grid.month - 1) as usize], grid.year))
                .key(ctx.key("calendar-month"))
                .font(T::CHROME_LARGE)
                .color(pal.text),
        )
        .child(
            row()
                .gap(2.0)
                .center_y()
                .child(nav_button(
                    ctx.key("calendar-prev"),
                    &icons::CHEVRON_LEFT,
                    "Previous month",
                    pal,
                    {
                        let block = ctx.block_id.to_owned();
                        let property = property.clone();
                        move |s, tx| step_month(s, &block, &property, -1, tx)
                    },
                ))
                .child(today_button(ctx, pal, {
                    let block = ctx.block_id.to_owned();
                    let property = property.clone();
                    move |s, tx| apply_month(s, &block, &property, None, tx)
                }))
                .child(nav_button(
                    ctx.key("calendar-next"),
                    &icons::CHEVRON_RIGHT,
                    "Next month",
                    pal,
                    {
                        let block = ctx.block_id.to_owned();
                        let property = property.clone();
                        move |s, tx| step_month(s, &block, &property, 1, tx)
                    },
                )),
        );

    let weekday_row = row()
        .key(ctx.key("calendar-weekdays"))
        .w_full()
        .h(WEEKDAY_H)
        .children((0..7).map(|col| {
            row()
                .key(ctx.key(format!("calendar-weekday-{col}")))
                .grow(1.0)
                .min_w(0.0)
                .h(WEEKDAY_H)
                .justify_center()
                .center_y()
                .child(
                    text(WEEKDAYS[col])
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted),
                )
        }));

    let weeks: Vec<El> = (0..grid.weeks)
        .map(|week| {
            let layout = layout_week(grid.week_start(week), &events);
            week_row(s, ctx, &grid, week, &layout, today, &properties)
        })
        .collect();

    let card = chrome::card(ctx.key("calendar-card"), pal)
        .w_full()
        .children(weeks);
    let frame = chrome::frame(ctx.key("calendar-frame"), pal)
        .child(header)
        .child(
            col()
                .w_full()
                .px(CARD_INSET + 1.0)
                .child(weekday_row),
        )
        .child(
            col()
                .w_full()
                .px(CARD_INSET)
                .pb(CARD_INSET)
                .child(card),
        );
    chrome::body(ctx, frame, false)
}

/// The date property the view is grouped by: format.calendar_by, falling back to the
/// collection's first date property when the view has none stored.
fn calendar_property(s: &AppState, ctx: &ViewCtx) -> Option<String> {
    let format = ctx.format(s);
    if let Some(property) = format["calendar_by"].as_str().filter(|p| !p.is_empty()) {
        return Some(property.to_owned());
    }
    let schema = super::schema(&s.records, ctx.block_id);
    schema
        .iter()
        .find(|(_, spec)| spec["type"].as_str() == Some("date"))
        .map(|(id, _)| id.clone())
}

/// The month the view currently shows: state.month, or the month of today.
pub fn shown_month(state: &DbState) -> (i32, u32) {
    match state.month {
        Some((year, month)) => normalize_month(year, month),
        None => {
            let today = super::today();
            (today.year(), today.month())
        }
    }
}

/// Normalises a (year, month) pair; month may be any u32 (0 and beyond wrap around).
fn normalize_month(year: i32, month: u32) -> (i32, u32) {
    let total = year as i64 * 12 + month as i64 - 1;
    let year = total.div_euclid(12) as i32;
    let month = (total.rem_euclid(12) + 1) as u32;
    (year, month)
}

/// Move a (year, month) by `delta` months (negative steps back).
pub fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let (year, month) = normalize_month(year, month);
    let total = year as i64 * 12 + (month as i64 - 1) + delta as i64;
    let year = total.div_euclid(12) as i32;
    let month = (total.rem_euclid(12) + 1) as u32;
    (year, month)
}

/// One month grid: the full Sunday-to-Saturday weeks covering the month, at least 5 weeks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthGrid {
    pub year: i32,
    pub month: u32,
    /// First day shown (a Sunday).
    pub first: NaiveDate,
    /// Last day shown (a Saturday).
    pub last: NaiveDate,
    pub weeks: usize,
}

impl MonthGrid {
    /// The Sunday starting week `week` (0-based).
    pub fn week_start(&self, week: usize) -> NaiveDate {
        self.first + Days::new((week * 7) as u64)
    }
}

/// The grid range for one month: Sunday on or before the 1st through Saturday on or after
/// the last day, padded to at least 5 week rows.
pub fn grid_range(year: i32, month: u32) -> MonthGrid {
    let (year, month) = normalize_month(year, month);
    let first_of_month = NaiveDate::from_ymd_opt(year, month, 1).expect("valid year and month");
    let first =
        first_of_month - Days::new(first_of_month.weekday().num_days_from_sunday() as u64);
    let (next_year, next_month) = add_months(year, month, 1);
    let next_first = NaiveDate::from_ymd_opt(next_year, next_month, 1).expect("valid year and month");
    let last_of_month = next_first - Days::new(1);
    let days_from_sunday = last_of_month.weekday().num_days_from_sunday();
    let mut last = last_of_month + Days::new(((6 + 7 - days_from_sunday) % 7) as u64);
    let mut weeks = ((last - first).num_days() + 1) as usize / 7;
    if weeks < 5 {
        weeks = 5;
        last = first + Days::new((weeks * 7 - 1) as u64);
    }
    MonthGrid { year, month, first, last, weeks }
}

/// Rewrites the two date range filter values of the compiled `calendar_results` request to
/// the first and last days of `grid`, leaving everything else untouched. Returns the request
/// unchanged when it has no calendar filter.
pub fn rewrite_calendar_filter(compiled: &Value, grid: &MonthGrid, property: &str) -> Value {
    let mut out = compiled.clone();
    let first = grid.first.format("%Y-%m-%d").to_string();
    let last = grid.last.format("%Y-%m-%d").to_string();
    let Some(filters) = out
        .pointer_mut("/loader/reducers/calendar_results/filter/filters")
        .and_then(Value::as_array_mut)
    else {
        return out;
    };
    for item in filters {
        if item.get("property").and_then(Value::as_str) != Some(property) {
            continue;
        }
        let operator = item
            .pointer("/filter/operator")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let date = match operator.as_deref() {
            Some("date_is_on_or_after") => &first,
            Some("date_is_on_or_before") => &last,
            _ => continue,
        };
        if let Some(value) = item
            .pointer_mut("/filter/value/value")
            .and_then(Value::as_object_mut)
        {
            value.insert("start_date".into(), Value::String(date.clone()));
        }
    }
    out
}

/// One row on the calendar, its date range inclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CalendarEvent {
    row_id: String,
    start: NaiveDate,
    end: NaiveDate,
}

fn events_in_grid(
    records: &RecordMap,
    rows: &[String],
    property: &str,
    grid: &MonthGrid,
) -> Vec<CalendarEvent> {
    rows.iter()
        .filter_map(|row_id| {
            let (start, end) = super::row_dates(records, row_id, property)?;
            let end = end.unwrap_or(start);
            (end >= grid.first && start <= grid.last).then(|| CalendarEvent {
                row_id: row_id.clone(),
                start,
                end,
            })
        })
        .collect()
}

/// One clipped event bar segment inside a week row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WeekSegment {
    row_id: String,
    start_col: usize,
    end_col: usize,
    lane: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WeekLayout {
    segments: Vec<WeekSegment>,
    lane_count: usize,
}

/// Cuts the events intersecting `week_start`..`week_start + 6` into day-column segments and
/// packs them into lanes: events are ordered by start, each takes the first lane whose
/// occupied columns are free.
fn layout_week(week_start: NaiveDate, events: &[CalendarEvent]) -> WeekLayout {
    let week_end = week_start + Days::new(6);
    let mut pending: Vec<(usize, NaiveDate, WeekSegment)> = Vec::new();
    for (index, event) in events.iter().enumerate() {
        if event.end < week_start || event.start > week_end {
            continue;
        }
        let start = event.start.max(week_start);
        let end = event.end.min(week_end);
        let start_col = (start - week_start).num_days() as usize;
        let end_col = (end - week_start).num_days() as usize;
        pending.push((
            index,
            event.start,
            WeekSegment { row_id: event.row_id.clone(), start_col, end_col, lane: 0 },
        ));
    }
    pending.sort_by(|a, b| {
        (a.2.start_col, a.1, a.0).cmp(&(b.2.start_col, b.1, b.0))
    });
    let mut masks: Vec<u16> = Vec::new();
    let mut segments = Vec::with_capacity(pending.len());
    for (_, _, mut segment) in pending {
        let span = segment.end_col - segment.start_col + 1;
        let mask = ((1u16 << span) - 1) << segment.start_col;
        let lane = match masks.iter().position(|used| used & mask == 0) {
            Some(lane) => {
                masks[lane] |= mask;
                lane
            }
            None => {
                masks.push(mask);
                masks.len() - 1
            }
        };
        segment.lane = lane;
        segments.push(segment);
    }
    WeekLayout { segments, lane_count: masks.len() }
}

fn week_row(
    s: &AppState,
    ctx: &ViewCtx,
    grid: &MonthGrid,
    week: usize,
    layout: &WeekLayout,
    today: NaiveDate,
    properties: &[super::Column],
) -> El {
    let pal = ctx.pal;
    let week_start = grid.week_start(week);
    let mut children: Vec<El> = Vec::with_capacity(2 + MAX_LANES);

    let day_cells = (0..7).map(|col| {
        let date = week_start + Days::new(col as u64);
        let in_month = date.year() == grid.year && date.month() == grid.month;
        day_cell(ctx, week, col, date, in_month, date == today, pal)
    });
    children.push(
        row()
            .key(ctx.key(format!("calendar-days-{week}")))
            .w_full()
            .h(DAY_HEADER_H)
            .children(day_cells),
    );

    let mut hidden = [0usize; 7];
    for segment in &layout.segments {
        if segment.lane >= MAX_LANES {
            for count in hidden
                .iter_mut()
                .take(segment.end_col + 1)
                .skip(segment.start_col)
            {
                *count += 1;
            }
        }
    }

    for lane in 0..layout.lane_count.min(MAX_LANES) {
        let mut slots: Vec<El> = Vec::new();
        let mut col = 0usize;
        let mut lane_segments: Vec<&WeekSegment> =
            layout.segments.iter().filter(|seg| seg.lane == lane).collect();
        lane_segments.sort_by_key(|seg| seg.start_col);
        for segment in lane_segments {
            if segment.start_col > col {
                slots.push(empty_slot((segment.start_col - col) as f32));
            }
            let span = segment.end_col - segment.start_col + 1;
            let key = ctx.key(format!("calendar-event-{}-{week}", segment.row_id));
            slots.push(event_slot(s, ctx, &segment.row_id, key, span, properties));
            col = segment.end_col + 1;
        }
        if col < 7 {
            slots.push(empty_slot((7 - col) as f32));
        }
        children.push(
            row()
                .key(ctx.key(format!("calendar-lane-{week}-{lane}")))
                .w_full()
                .h(LANE_H)
                .children(slots),
        );
    }

    if hidden.iter().any(|count| *count > 0) {
        let cells = (0..7).map(|col| {
            let count = hidden[col];
            row()
                .key(ctx.key(format!("calendar-more-{week}-{col}")))
                .grow(1.0)
                .min_w(0.0)
                .h(MORE_H)
                .px(7.0)
                .center_y()
                .children((count > 0).then(|| {
                    text(format!("+{count} more"))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate()
                }))
        });
        children.push(
            row()
                .key(ctx.key(format!("calendar-more-row-{week}")))
                .w_full()
                .h(MORE_H)
                .children(cells),
        );
    }

    let divider = pal.table_row_divider;
    let week_el = col()
        .key(ctx.key(format!("calendar-week-{week}")))
        .w_full()
        .h(WEEK_H)
        .shape_with(move |size, _| week_lines(size, divider))
        .children(children);
    if week + 1 < grid.weeks {
        week_el.border_sides([0.0, 0.0, 1.0, 0.0], divider)
    } else {
        week_el
    }
}

/// The six vertical hairlines splitting a week row into seven equal day columns.
fn week_lines(size: [f32; 2], color: Color) -> rune::Shape {
    let [width, height] = size;
    let mut shape = rune::Shape::new();
    for col in 1..7 {
        let x = (width * col as f32 / 7.0).round();
        shape = shape.rect([x, 0.0, 1.0, height], color);
    }
    shape
}

fn day_cell(
    ctx: &ViewCtx,
    week: usize,
    col: usize,
    date: NaiveDate,
    in_month: bool,
    is_today: bool,
    pal: &'static Pal,
) -> El {
    let label = if date.day() == 1 {
        format!("{} {}", SHORT_MONTHS[(date.month() - 1) as usize], date.day())
    } else {
        date.day().to_string()
    };
    let marker = if is_today {
        row()
            .h(22.0)
            .min_w(22.0)
            .px(4.0)
            .radius(11.0)
            .fill(*TODAY_RED)
            .center_y()
            .justify_center()
            .child(text(label).font(T::CHROME_SMALL).color(Color::WHITE))
    } else {
        row()
            .h(22.0)
            .pr(5.0)
            .center_y()
            .child(
                text(label)
                    .font(T::CHROME_SMALL)
                    .color(if in_month { pal.text } else { pal.text_faint }),
            )
    };
    row()
        .key(ctx.key(format!("calendar-day-{week}-{col}")))
        .grow(1.0)
        .min_w(0.0)
        .h(DAY_HEADER_H)
        .justify_end()
        .pt(3.0)
        .pr(7.0)
        .child(marker)
}

fn empty_slot(weight: f32) -> El {
    row().grow(weight).min_w(0.0).h(LANE_H)
}

/// One event card inside a week lane, taking `span` of the seven day columns: page icon
/// and title, then the view's visible calendar properties like Notion's calendar cards.
fn event_slot(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    key: String,
    span: usize,
    properties: &[super::Column],
) -> El {
    let pal = ctx.pal;
    let title = chrome::row_title(s, row_id);
    let title_row = row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(chrome::row_icon(s, row_id, 14.0, pal))
        .child(
            text(title.clone())
                .font(T::CHROME_MEDIUM)
                .color(pal.text)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    let values: Vec<El> = properties
        .iter()
        .filter_map(|column| chrome::value_el(s, row_id, column, pal))
        .collect();
    let mut card = col()
        .key(key)
        .label(title)
        .w_full()
        .h(CARD_H)
        .px(6.0)
        .py(4.0)
        .gap(2.0)
        .radius(5.0)
        .border(1.0, pal.table_card_border)
        .fill(pal.table_card_bg)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .child(title_row);
    if !values.is_empty() {
        card = card.child(
            row()
                .w_full()
                .gap(4.0)
                .children(values),
        );
    }
    let card = chrome::row_menu(chrome::opens_row(card, row_id, pal), row_id, ctx.block_id);
    row()
        .grow(span as f32)
        .min_w(0.0)
        .h(LANE_H)
        .px(3.0)
        .center_y()
        .child(card)
}

fn nav_button(
    key: String,
    icon: &'static rune::Icon,
    label: &str,
    pal: &'static Pal,
    on_press: impl Fn(&mut AppState, &mut rune::Tx) + 'static,
) -> El {
    row()
        .key(key)
        .label(label)
        .w(26.0)
        .h(26.0)
        .center()
        .radius(6.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| on_press(s, tx))
        .child(icons::ic(icon, 15.0, pal.text_muted))
}

fn today_button(
    ctx: &ViewCtx,
    pal: &'static Pal,
    on_press: impl Fn(&mut AppState, &mut rune::Tx) + 'static,
) -> El {
    row()
        .key(ctx.key("calendar-today"))
        .label("Today")
        .h(26.0)
        .px(8.0)
        .center_y()
        .radius(6.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| on_press(s, tx))
        .child(text("Today").font(T::CHROME_SMALL).color(pal.text_muted))
}

fn step_month(
    s: &mut AppState,
    block: &str,
    property: &str,
    delta: i32,
    tx: &mut rune::Tx,
) {
    let Some(state) = s.db.get(block) else { return };
    let (year, month) = shown_month(state);
    let (year, month) = add_months(year, month, delta);
    apply_month(s, block, property, Some((year, month)), tx);
}

/// Sets the shown month (None = today's month) and re-queries the calendar rows for its grid.
fn apply_month(
    s: &mut AppState,
    block: &str,
    property: &str,
    month: Option<(i32, u32)>,
    tx: &mut rune::Tx,
) {
    let grid = match month {
        Some((year, month)) => grid_range(year, month),
        None => {
            let today = super::today();
            grid_range(today.year(), today.month())
        }
    };
    let compiled = match s.db.get_mut(block) {
        Some(state) => {
            state.month = month;
            state.compiled.clone()
        }
        None => return,
    };
    if let Some(compiled) = compiled {
        let updated = rewrite_calendar_filter(&compiled, &grid, property);
        s.requery_db(block, updated);
    }
    tx.instant();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::views_scene;
    use serde_json::json;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn fixture_compiled() -> Value {
        views_scene::queries()["v-calendar"]["compiledRequest"].clone()
    }

    fn fixture_events() -> Vec<CalendarEvent> {
        let s = {
            let mut s = AppState::default();
            views_scene::install(&mut s, "calendar", false);
            s
        };
        let grid = grid_range(2026, 12);
        let rows = s.db["db-pt"].rows.clone();
        events_in_grid(&s.records, &rows, "due~", &grid)
    }

    #[test]
    fn month_grid_covers_whole_weeks_from_sunday_to_saturday() {
        let december = grid_range(2026, 12);
        assert_eq!(december.year, 2026);
        assert_eq!(december.month, 12);
        assert_eq!(december.first, date(2026, 11, 29));
        assert_eq!(december.last, date(2027, 1, 2));
        assert_eq!(december.weeks, 5);
        assert_eq!(december.week_start(4), date(2026, 12, 27));

        // August 2026 starts on a Saturday and needs six week rows.
        let august = grid_range(2026, 8);
        assert_eq!(august.first, date(2026, 7, 26));
        assert_eq!(august.last, date(2026, 9, 5));
        assert_eq!(august.weeks, 6);

        // February 2026 fits four weeks; the grid pads to five.
        let february = grid_range(2026, 2);
        assert_eq!(february.first, date(2026, 2, 1));
        assert_eq!(february.weeks, 5);
        assert_eq!(february.last, date(2026, 3, 7));

        // January 2027 starts on a Friday and spans six weeks.
        let january = grid_range(2027, 1);
        assert_eq!(january.first, date(2026, 12, 27));
        assert_eq!(january.last, date(2027, 2, 6));
        assert_eq!(january.weeks, 6);
    }

    #[test]
    fn month_arithmetic_wraps_years() {
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2027, 1, -1), (2026, 12));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(add_months(2026, 3, -1), (2026, 2));
        assert_eq!(add_months(2026, 12, 13), (2028, 1));
        assert_eq!(normalize_month(2026, 0), (2025, 12));
        assert_eq!(shown_month(&DbState::default()), (2026, 12));
    }

    #[test]
    fn filter_rewrite_replaces_both_range_dates_and_keeps_the_rest() {
        let compiled = fixture_compiled();
        let december = grid_range(2026, 12);
        assert_eq!(rewrite_calendar_filter(&compiled, &december, "due~"), compiled);

        let january = grid_range(2027, 1);
        let updated = rewrite_calendar_filter(&compiled, &january, "due~");
        let filters = updated["loader"]["reducers"]["calendar_results"]["filter"]["filters"]
            .as_array()
            .unwrap();
        assert_eq!(filters.len(), 2);
        assert_eq!(
            filters[0]["filter"]["value"]["value"]["start_date"],
            json!("2026-12-27")
        );
        assert_eq!(
            filters[1]["filter"]["value"]["value"]["start_date"],
            json!("2027-02-06")
        );
        // Everything else (limit, source, collection view) stays as compiled.
        assert_eq!(updated["source"], compiled["source"]);
        assert_eq!(
            updated["loader"]["reducers"]["calendar_results"]["limit"],
            json!(5000)
        );
        assert_eq!(updated["loader"]["reducers"]["calendar_results"]["filter"]["operator"], json!("and"));

        // A request without calendar filters is returned unchanged.
        let bare = json!({"loader": {"reducers": {"calendar_results": {"type": "results"}}}});
        assert_eq!(rewrite_calendar_filter(&bare, &january, "due~"), bare);
    }

    #[test]
    fn events_only_include_rows_inside_the_grid_range() {
        let events = fixture_events();
        let ids: Vec<&str> = events.iter().map(|event| event.row_id.as_str()).collect();
        assert_eq!(ids, ["pt-3", "pt-4", "pt-5", "pt-6", "pt-7", "pt-8"]);
        // pt-3 runs Dec 28 to Jan 4, clipped to the December grid only at draw time.
        let pt3 = events.iter().find(|event| event.row_id == "pt-3").unwrap();
        assert_eq!(pt3.start, date(2026, 12, 28));
        assert_eq!(pt3.end, date(2027, 1, 4));
    }

    #[test]
    fn week_lanes_pack_events_like_notion() {
        let events = fixture_events();

        // Week of Dec 13: Design Mon-Fri lane 0; Fix sync (Wed) and Calendar (Thu-Sat) share lane 1.
        let week = layout_week(date(2026, 12, 13), &events);
        assert_eq!(week.lane_count, 2);
        let find = |row: &str| {
            week.segments
                .iter()
                .find(|segment| segment.row_id == row)
                .unwrap()
                .clone()
        };
        let design = find("pt-8");
        assert_eq!((design.start_col, design.end_col, design.lane), (1, 5, 0));
        let fix = find("pt-7");
        assert_eq!((fix.start_col, fix.end_col, fix.lane), (3, 3, 1));
        let prototype = find("pt-5");
        assert_eq!((prototype.start_col, prototype.end_col, prototype.lane), (4, 6, 1));

        // Week of Dec 20: the prototype continues Sun-Wed in lane 0, Release sits below on Tue.
        let week = layout_week(date(2026, 12, 20), &events);
        let prototype = week
            .segments
            .iter()
            .find(|segment| segment.row_id == "pt-5")
            .unwrap();
        assert_eq!((prototype.start_col, prototype.end_col, prototype.lane), (0, 3, 0));
        let release = week
            .segments
            .iter()
            .find(|segment| segment.row_id == "pt-4")
            .unwrap();
        assert_eq!((release.start_col, release.end_col, release.lane), (2, 2, 1));

        // Week of Dec 27: Board drag and drop runs Mon-Sat, clipped from Dec 28-Jan 4.
        let week = layout_week(date(2026, 12, 27), &events);
        let drag = week
            .segments
            .iter()
            .find(|segment| segment.row_id == "pt-3")
            .unwrap();
        assert_eq!((drag.start_col, drag.end_col, drag.lane), (1, 6, 0));
    }

    #[test]
    fn overflow_beyond_three_lanes_counts_hidden_events_per_day() {
        let events: Vec<CalendarEvent> = (0..5)
            .map(|i| CalendarEvent {
                row_id: format!("r{i}"),
                start: date(2026, 12, 15),
                end: date(2026, 12, 15),
            })
            .collect();
        let week = layout_week(date(2026, 12, 13), &events);
        assert_eq!(week.lane_count, 5);
        let visible = week.segments.iter().filter(|s| s.lane < MAX_LANES).count();
        let hidden = week.segments.iter().filter(|s| s.lane >= MAX_LANES).count();
        assert_eq!((visible, hidden), (3, 2));
    }

    fn runtime(view: &str, inline: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        views_scene::install(&mut s, view, inline);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    #[test]
    fn calendar_scene_shows_the_month_grid_and_only_in_range_events() {
        let rt = runtime("calendar", false);
        assert!(rt.find("calendar-frame").is_some());
        assert!(rt.find("calendar-card").is_some());
        assert!(rt.find("calendar-month").is_some());
        assert!(rt.find("calendar-prev").is_some());
        assert!(rt.find("calendar-today").is_some());
        assert!(rt.find("calendar-next").is_some());
        let elements = rt.elements();
        let month = elements
            .iter()
            .find(|el| el.key.as_deref() == Some("calendar-month"))
            .expect("month title");
        assert_eq!(month.text.as_deref(), Some("December 2026"));
        // Five week rows with 7 day cells each; day 1 shows its short month name.
        for week in 0..5 {
            assert!(rt.find(&format!("calendar-week-{week}")).is_some());
        }
        assert!(rt.find("calendar-week-5").is_none());
        let first_day = elements
            .iter()
            .find(|el| el.key.as_deref() == Some("calendar-day-0-2"))
            .expect("Dec 1 cell");
        assert_eq!(first_day.rect[2] > 0.0 && first_day.rect[3] > 0.0, true);
        assert!(elements.iter().any(|el| el.key.as_deref() == Some("calendar-day-2-2")));

        // All six December events draw; the rows without a due date never do.
        let keys: Vec<String> = elements
            .iter()
            .filter_map(|el| el.key.clone())
            .collect();
        for row in ["pt-3", "pt-4", "pt-5", "pt-6", "pt-7", "pt-8"] {
            assert!(
                keys.iter().any(|key| key.starts_with(&format!("calendar-event-{row}-"))),
                "{row} should be drawn"
            );
        }
        for row in ["pt-1", "pt-2", "pt-9", "pt-10"] {
            assert!(
                !keys.iter().any(|key| key.contains(row)),
                "{row} should not be drawn"
            );
        }
    }

    #[test]
    fn calendar_cards_show_visible_properties_and_taller_cards() {
        let mut s = AppState::default();
        views_scene::install(&mut s, "calendar", false);
        // Make the Tags property visible on calendar cards.
        s.merge_records(&json!({"recordMap": {"collection_view": {"v-calendar": {"value": {"value": {
            "id": "v-calendar", "version": 5, "type": "calendar", "alive": true,
            "format": {
                "calendar_by": "due~",
                "calendar_properties": [
                    {"property": "title", "visible": true},
                    {"property": "tags", "visible": true}
                ]
            }
        }}}}}}));
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let card = elements
            .iter()
            .find(|el| el.key.as_deref().is_some_and(|key| key.starts_with("calendar-event-pt-3-")))
            .expect("pt-3 event card");
        assert_eq!(card.rect[3], CARD_H);
        assert!(
            elements.iter().any(|el| {
                el.text.as_deref() == Some("Design")
                    && el.rect[0] >= card.rect[0] - 0.5
                    && el.rect[0] <= card.rect[0] + card.rect[2] + 0.5
                    && el.rect[1] >= card.rect[1] - 0.5
                    && el.rect[1] <= card.rect[1] + card.rect[3] + 0.5
            }),
            "tag property on card"
        );
    }

    #[test]
    fn stale_rows_outside_the_shown_range_are_not_drawn() {
        let mut s = AppState::default();
        views_scene::install(&mut s, "calendar", false);
        // Something from the previous query (or another month) remains in the row list.
        s.db.get_mut("db-pt").unwrap().rows.push("pt-1".into());
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let keys: Vec<String> = rt
            .elements()
            .iter()
            .filter_map(|el| el.key.clone())
            .collect();
        assert!(!keys.iter().any(|key| key.contains("pt-1")), "January event must not show in December");
    }

    #[test]
    fn navigation_buttons_change_month_and_rewrite_the_compiled_filter() {
        let mut rt = runtime("calendar", false);
        let (x, y) = rt.find("calendar-next").expect("next button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.db["db-pt"].month, Some((2027, 1)));
        let elements = rt.elements();
        let month = elements
            .iter()
            .find(|el| el.key.as_deref() == Some("calendar-month"))
            .unwrap();
        assert_eq!(month.text.as_deref(), Some("January 2027"));
        assert!(rt.find("calendar-week-5").is_some(), "January 2027 spans six weeks");
        assert!(rt.find("calendar-week-6").is_none());
        let (x, y) = rt.find("calendar-prev").expect("previous button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert_eq!(rt.state.db["db-pt"].month, Some((2026, 12)));
        let (x, y) = rt.find("calendar-prev").expect("previous button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert_eq!(rt.state.db["db-pt"].month, Some((2026, 11)));
        let state = &rt.state.db["db-pt"];
        let filters = state.compiled.as_ref().unwrap()["loader"]["reducers"]["calendar_results"]
            ["filter"]["filters"]
            .as_array()
            .unwrap();
        let november = grid_range(2026, 11);
        assert_eq!(
            filters[0]["filter"]["value"]["value"]["start_date"],
            json!(november.first.format("%Y-%m-%d").to_string())
        );
        assert_eq!(
            filters[1]["filter"]["value"]["value"]["start_date"],
            json!(november.last.format("%Y-%m-%d").to_string())
        );
        // Only events in November draw from the stale December answer (none of the fixture rows).
        let keys: Vec<String> = rt
            .elements()
            .iter()
            .filter_map(|el| el.key.clone())
            .collect();
        assert!(!keys.iter().any(|key| key.starts_with("calendar-event-")));

        // Today returns to December even after navigating away.
        let (x, y) = rt.find("calendar-today").expect("today button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.4);
        assert_eq!(rt.state.db["db-pt"].month, None);
        let month = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("calendar-month"))
            .unwrap();
        assert_eq!(month.text.as_deref(), Some("December 2026"));
        let state = &rt.state.db["db-pt"];
        let filters = state.compiled.as_ref().unwrap()["loader"]["reducers"]["calendar_results"]
            ["filter"]["filters"]
            .as_array()
            .unwrap();
        assert_eq!(
            filters[0]["filter"]["value"]["value"]["start_date"],
            json!("2026-11-29")
        );
        assert_eq!(
            filters[1]["filter"]["value"]["value"]["start_date"],
            json!("2027-01-02")
        );
    }

    #[test]
    fn inline_calendar_renders_inside_the_page_with_scoped_keys() {
        let rt = runtime("calendar", true);
        assert!(rt.find("db-pt:calendar-frame").is_some());
        assert!(rt.find("db-pt:calendar-card").is_some());
        assert!(rt.find("db-pt:calendar-event-pt-4-3").is_some());
        assert!(rt.find("calendar-frame").is_none());
    }
}
