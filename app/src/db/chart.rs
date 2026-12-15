//! Chart view: chart_config (column/bar/line/donut/number) over grouped_chart_results.

use super::chrome::{self, ViewCtx};
use super::DbGroup;
use crate::state::AppState;
use notion_model::RecordMap;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Color, El, TextStyle, col, row, text};
use serde_json::Value;

/// Height of the plotting area above the x-axis labels.
const PLOT_H: f32 = 300.0;
/// Space kept above the tallest bar for its value label.
const HEADROOM: f32 = 18.0;
/// Drawable height of the y axis (top tick down to the baseline).
const DRAW_H: f32 = PLOT_H - HEADROOM;
/// Width of the y-axis tick label gutter.
const AXIS_W: f32 = 36.0;
/// Height of the x-axis label row under the plot.
const X_LABEL_H: f32 = 26.0;
/// Width of a column bar; kept thin like Notion's charts.
const BAR_W: f32 = 16.0;
/// Width of the category label gutter of a horizontal bar chart.
const BAR_LABEL_W: f32 = 112.0;
/// Big number style of the number chart.
const NUMBER_STYLE: TextStyle = TextStyle::new(36.0, 600.0).lh(42.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChartKind {
    Column,
    Bar,
    Line,
    Donut,
    Number,
}

impl ChartKind {
    fn from_name(name: &str) -> Self {
        match name {
            "bar" => Self::Bar,
            "line" => Self::Line,
            "donut" | "pie" => Self::Donut,
            "number" => Self::Number,
            _ => Self::Column,
        }
    }

    fn icon(self) -> &'static rune::Icon {
        match self {
            Self::Column => &icons::CHART_COLUMN,
            Self::Bar => &icons::CHART_BAR,
            Self::Line => &icons::CHART_LINE,
            Self::Donut => &icons::CHART_PIE,
            Self::Number => &icons::CHART_COLUMN,
        }
    }
}

/// One plotted category: its label, Notion colour name and aggregated value.
#[derive(Clone, Debug, PartialEq)]
struct ChartGroup {
    label: String,
    color: String,
    value: f64,
}

/// The chart's kind and resolved series.
#[derive(Clone, Debug, PartialEq)]
struct ChartModel {
    kind: ChartKind,
    groups: Vec<ChartGroup>,
    /// Human name of the aggregation ("Count", "Sum", ...) for the number chart.
    measure: String,
}

/// The chart view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let state = ctx.state(s).cloned().unwrap_or_default();
    let model = chart_model(&s.records, ctx.block_id, &ctx.format(s), &state.groups);
    let loading = state.loading && model.groups.is_empty();

    let card = chrome::card(ctx.key("chart-card"), pal).w_full();
    let card = if loading {
        card.child(chrome::loading(pal))
    } else if model.groups.is_empty() {
        card.child(chrome::note(model.kind.icon(), "No chart data", "There are no groups to chart yet", pal))
    } else {
        card.child(
            col()
                .w_full()
                .pt(22.0)
                .px(24.0)
                .pb(14.0)
                .child(match model.kind {
                    ChartKind::Column => column_chart(ctx, &model, pal),
                    ChartKind::Bar => bar_chart(ctx, &model, pal),
                    ChartKind::Line => line_chart(ctx, &model, pal),
                    ChartKind::Donut => donut_chart(ctx, &model, pal),
                    ChartKind::Number => number_chart(ctx, &state, &model, pal),
                }),
        )
    };

    let frame = chrome::frame(ctx.key("chart-frame"), pal)
        .padding(chrome::CARD_INSET)
        .child(card);
    chrome::body(ctx, frame, false)
}

/// Resolves the view's chart_config and its grouped query answer into a model.
fn chart_model(records: &RecordMap, block_id: &str, format: &Value, groups: &[DbGroup]) -> ChartModel {
    let config = &format["chart_config"];
    let kind = ChartKind::from_name(config["type"].as_str().unwrap_or("column"));
    if config.is_null() {
        return ChartModel { kind, groups: Vec::new(), measure: "Count".to_owned() };
    }
    let data = &config["dataConfig"];
    let group_by = &data["groupBy"];
    let aggregation = &data["aggregationConfig"]["aggregation"];
    let hide_empty = config["chartFormat"]["axisHideEmptyGroups"].as_bool().unwrap_or(false)
        || group_by["hideEmptyGroups"].as_bool().unwrap_or(false);
    let property = group_by["property"]
        .as_str()
        .filter(|property| !property.is_empty())
        .unwrap_or_default();

    let mut out = Vec::new();
    for group in groups {
        if !group.visible {
            continue;
        }
        let value = group_value(group, aggregation);
        if hide_empty && value == 0.0 {
            continue;
        }
        // A group without a configured groupBy property still falls back to its value.
        let (label, color) = super::group_label(records, block_id, property, &group.value);
        out.push(ChartGroup {
            label,
            color,
            value: if value.is_finite() { value } else { 0.0 },
        });
    }
    let aggregator = aggregation["aggregator"].as_str().unwrap_or("count");
    let measure = match aggregator {
        "sum" => "Sum",
        "average" | "avg" | "mean" => "Average",
        "min" => "Minimum",
        "max" => "Maximum",
        "median" => "Median",
        _ => "Count",
    }
    .to_owned();
    ChartModel { kind, groups: out, measure }
}

/// A group's aggregated value: the server's group aggregation when it sent one, else its
/// property aggregation (sum/average over a property), else the group's row count.
fn group_value(group: &DbGroup, aggregation: &Value) -> f64 {
    if let Some(property) = aggregation["property"].as_str() {
        if let Some(value) = group.aggregations[property]["value"].as_f64() {
            return value;
        }
    }
    if let Some(count) = group.count {
        return count;
    }
    if aggregation["aggregator"].as_str() == Some("count") || aggregation.is_null() || aggregation.as_object().is_some_and(|a| a.is_empty()) {
        return group.rows.len() as f64;
    }
    group.aggregations["value"].as_f64().unwrap_or(group.rows.len() as f64)
}

/// Notion option colour to a muted bar fill that reads well on light and dark cards.
fn bar_color(pal: &Pal, name: &str) -> Color {
    let name = if name.is_empty() || name == "default" { "gray" } else { name };
    let ink = pal.color_pair(name).text;
    if pal.dark {
        ink.mix(pal.table_card_bg, 0.70)
    } else {
        ink
    }
}

fn hover_color(pal: &Pal, base: Color) -> Color {
    base.mix(if pal.dark { Color::WHITE } else { Color::BLACK }, 0.12)
}

/// Faint horizontal grid lines and y-axis tick labels shared by column and line charts.
fn y_axis(ctx: &ViewCtx, ticks: &[f64], top: f64, pal: &'static Pal) -> (El, El) {
    let grid: Vec<El> = ticks
        .iter()
        .enumerate()
        .map(|(i, tick)| {
            let ratio = if top > 0.0 { (tick / top).clamp(0.0, 1.0) } else { 0.0 };
            let y = (HEADROOM + (1.0 - ratio) as f32 * DRAW_H).min(PLOT_H - 1.0);
            let baseline = tick.abs() < 1e-9;
            col()
                .key(ctx.key(format!("chart-grid-{i}")))
                .absolute(0.0, y)
                .w_full()
                .h(1.0)
                .fill(if baseline { pal.border } else { pal.table_row_divider })
        })
        .collect();
    let labels: Vec<El> = ticks
        .iter()
        .enumerate()
        .map(|(i, tick)| {
            let ratio = if top > 0.0 { (tick / top).clamp(0.0, 1.0) } else { 0.0 };
            let center = HEADROOM + (1.0 - ratio) as f32 * DRAW_H;
            let top_y = (center - 8.0).clamp(0.0, PLOT_H - 16.0);
            row()
                .key(ctx.key(format!("chart-tick-{i}")))
                .absolute(0.0, top_y)
                .w_full()
                .h(16.0)
                .pr(8.0)
                .justify_end()
                .center_y()
                .child(
                    text(format_number(*tick))
                        .key(ctx.key(format!("chart-tick-text-{i}")))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_faint),
                )
        })
        .collect();
    (
        col()
            .key(ctx.key("chart-grid-lines"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .children(grid),
        col().key(ctx.key("chart-y-axis")).w(AXIS_W).h_full().children(labels),
    )
}

/// Vertical column chart: one thin bar per group, centred in an equal slot.
fn column_chart(ctx: &ViewCtx, model: &ChartModel, pal: &'static Pal) -> El {
    let values: Vec<f64> = model.groups.iter().map(|group| group.value).collect();
    let ticks = nice_ticks(max_value(&values));
    let top = ticks.last().copied().unwrap_or(1.0);
    let (grid, y_axis) = y_axis(ctx, &ticks, top, pal);

    let slots: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let frac = (group.value / top).clamp(0.0, 1.0) as f32;
            let bar_h = frac * DRAW_H;
            let color = bar_color(pal, &group.color);
            let bar = row()
                .key(ctx.key(format!("chart-bar-{i}")))
                .w(BAR_W)
                .h(bar_h.max(if group.value > 0.0 { 2.0 } else { 0.0 }))
                .radius(2.0)
                .fill(color)
                .hover_fill(hover_color(pal, color))
                .hover_motion(HOVER_FADE, HOVER_FADE)
                .cursor(rune::Cursor::Pointer)
                .focusable(true)
                .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                .role("img")
                .label(format!("{}: {}", group.label, format_number(group.value)));
            col()
                .key(ctx.key(format!("chart-slot-{i}")))
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .justify_end()
                .items_center()
                .child(text(format_number(group.value)).font(T::CHROME_SMALL).color(pal.text_muted))
                .child(bar)
        })
        .collect();

    let x_labels: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            row()
                .key(ctx.key(format!("chart-xlabel-{i}")))
                .grow(1.0)
                .min_w(0.0)
                .px(4.0)
                .justify_center()
                .child(
                    text(group.label.clone())
                        .key(ctx.key(format!("chart-xlabel-text-{i}")))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
        })
        .collect();

    col()
        .key(ctx.key("chart-column"))
        .w_full()
        .child(
            row()
                .w_full()
                .h(PLOT_H)
                .child(y_axis)
                .child(
                    col()
                        .key(ctx.key("chart-plot"))
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .child(grid)
                        .child(row().key(ctx.key("chart-bars")).w_full().h_full().children(slots)),
                ),
        )
        .child(
            row()
                .w_full()
                .h(X_LABEL_H)
                .child(row().w(AXIS_W))
                .child(row().key(ctx.key("chart-xlabels")).grow(1.0).min_w(0.0).children(x_labels)),
        )
}

/// Horizontal bar chart: category label on the left, bar growing right, value at its end.
fn bar_chart(ctx: &ViewCtx, model: &ChartModel, pal: &'static Pal) -> El {
    let values: Vec<f64> = model.groups.iter().map(|group| group.value).collect();
    let ticks = nice_ticks(max_value(&values));
    let top = ticks.last().copied().unwrap_or(1.0);
    let max_row_h = (PLOT_H / model.groups.len().max(1) as f32).clamp(28.0, 64.0);

    let rows: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let frac = (group.value / top).clamp(0.0, 1.0) as f32;
            let color = bar_color(pal, &group.color);
            let label = row()
                .w(BAR_LABEL_W)
                .shrink()
                .justify_end()
                .pr(4.0)
                .child(
                    text(group.label.clone())
                        .key(ctx.key(format!("chart-ylabel-{i}")))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                );
            let mut track = row().key(ctx.key(format!("chart-track-{i}"))).grow(1.0).min_w(0.0).h_full().center_y();
            if frac > 0.0 {
                let bar = row()
                    .key(ctx.key(format!("chart-hbar-{i}")))
                    .h(14.0)
                    .grow(frac)
                    .min_w(2.0)
                    .radius(2.0)
                    .fill(color)
                    .hover_fill(hover_color(pal, color))
                    .hover_motion(HOVER_FADE, HOVER_FADE)
                    .cursor(rune::Cursor::Pointer)
                    .focusable(true)
                    .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                    .role("img")
                    .label(format!("{}: {}", group.label, format_number(group.value)));
                track = track
                    .child(bar)
                    .child(
                        row()
                            .px(6.0)
                            .child(text(format_number(group.value)).font(T::CHROME_SMALL).color(pal.text_muted)),
                    )
                    .child(row().grow(1.0 - frac).min_w(0.0));
            } else {
                track = track
                    .child(row().grow(1.0).min_w(0.0))
                    .child(
                        row()
                            .px(6.0)
                            .child(text(format_number(group.value)).font(T::CHROME_SMALL).color(pal.text_muted)),
                    );
            }
            row()
                .key(ctx.key(format!("chart-bar-row-{i}")))
                .w_full()
                .h(max_row_h)
                .items_center()
                .gap(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], pal.table_row_divider)
                .child(label)
                .child(track)
        })
        .collect();

    col()
        .key(ctx.key("chart-bar-list"))
        .w_full()
        .min_h(PLOT_H)
        .justify_center()
        .children(rows)
}

/// Line chart: light area strips under each point plus a dot per point. Rune has no
/// free-form path, so the points are connected by the stepped area rather than an angled line.
fn line_chart(ctx: &ViewCtx, model: &ChartModel, pal: &'static Pal) -> El {
    let values: Vec<f64> = model.groups.iter().map(|group| group.value).collect();
    let ticks = nice_ticks(max_value(&values));
    let top = ticks.last().copied().unwrap_or(1.0);
    let (grid, y_axis) = y_axis(ctx, &ticks, top, pal);

    let areas: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let frac = (group.value / top).clamp(0.0, 1.0) as f32;
            let color = bar_color(pal, &group.color);
            let strip = col()
                .key(ctx.key(format!("chart-area-{i}")))
                .w_frac(0.55)
                .h((frac * DRAW_H).max(1.0))
                .radius(2.0)
                .fill(color.alpha(0.16));
            col()
                .key(ctx.key(format!("chart-area-slot-{i}")))
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .justify_end()
                .items_center()
                .child(strip)
        })
        .collect();

    let points: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let frac = (group.value / top).clamp(0.0, 1.0) as f32;
            let color = bar_color(pal, &group.color);
            let dot = row()
                .key(ctx.key(format!("chart-point-{i}")))
                .w(8.0)
                .h(8.0)
                .radius(4.0)
                .fill(color)
                .border(1.5, pal.table_card_bg)
                .hover_fill(hover_color(pal, color))
                .hover_motion(HOVER_FADE, HOVER_FADE)
                .cursor(rune::Cursor::Pointer)
                .focusable(true)
                .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                .role("img")
                .label(format!("{}: {}", group.label, format_number(group.value)));
            let spacer = (frac * DRAW_H - 4.0).max(0.0);
            col()
                .key(ctx.key(format!("chart-point-slot-{i}")))
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .justify_end()
                .items_center()
                .child(row().w(1.0).h(spacer).fill(Color::TRANSPARENT))
                .child(dot)
        })
        .collect();

    let x_labels: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            row()
                .key(ctx.key(format!("chart-xlabel-{i}")))
                .grow(1.0)
                .min_w(0.0)
                .px(4.0)
                .justify_center()
                .child(
                    text(group.label.clone())
                        .key(ctx.key(format!("chart-xlabel-text-{i}")))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
        })
        .collect();

    col()
        .key(ctx.key("chart-line"))
        .w_full()
        .child(
            row()
                .w_full()
                .h(PLOT_H)
                .child(y_axis)
                .child(
                    col()
                        .key(ctx.key("chart-plot"))
                        .grow(1.0)
                        .min_w(0.0)
                        .h_full()
                        .child(grid)
                        .child(row().key(ctx.key("chart-areas")).w_full().h_full().children(areas))
                        .child(
                            row()
                                .key(ctx.key("chart-points"))
                                .absolute(0.0, 0.0)
                                .w_full()
                                .h_full()
                                .children(points),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .h(X_LABEL_H)
                .child(row().w(AXIS_W))
                .child(row().key(ctx.key("chart-xlabels")).grow(1.0).min_w(0.0).children(x_labels)),
        )
}

/// Donut chart (best effort without arc drawing): a stacked proportional bar and a legend.
fn donut_chart(ctx: &ViewCtx, model: &ChartModel, pal: &'static Pal) -> El {
    let total: f64 = model.groups.iter().map(|group| group.value.max(0.0)).sum();
    if total <= 0.0 {
        return chrome::note(model.kind.icon(), "No chart data", "There are no values to chart yet", pal);
    }

    let segments: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .filter_map(|(i, group)| {
            let frac = (group.value.max(0.0) / total) as f32;
            if frac <= 0.0 {
                return None;
            }
            let color = bar_color(pal, &group.color);
            Some(
                row()
                    .key(ctx.key(format!("chart-donut-seg-{i}")))
                    .h_full()
                    .grow(frac)
                    .fill(color)
                    .hover_fill(hover_color(pal, color))
                    .hover_motion(HOVER_FADE, HOVER_FADE)
                    .cursor(rune::Cursor::Pointer)
                    .focusable(true)
                    .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                    .role("img")
                    .label(format!("{}: {}", group.label, format_number(group.value))),
            )
        })
        .collect();

    let legend: Vec<El> = model
        .groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let color = bar_color(pal, &group.color);
            let pct = (group.value.max(0.0) / total) * 100.0;
            row()
                .key(ctx.key(format!("chart-legend-{i}")))
                .w_full()
                .h(26.0)
                .center_y()
                .gap(8.0)
                .child(row().w(8.0).h(8.0).radius(4.0).fill(color))
                .child(
                    text(group.label.clone())
                        .font(T::CHROME)
                        .color(pal.text)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(text(format_number(group.value)).font(T::CHROME_SMALL).color(pal.text_muted))
                .child(
                    text(format!("{}%", format_number((pct * 10.0).round() / 10.0)))
                        .font(T::CHROME_SMALL)
                        .color(pal.text_faint),
                )
        })
        .collect();

    col()
        .key(ctx.key("chart-donut"))
        .w_full()
        .min_h(PLOT_H)
        .justify_center()
        .gap(16.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(text(format_number(total)).font(NUMBER_STYLE).color(pal.text))
                .child(text("total").font(T::CHROME_SMALL).color(pal.text_faint)),
        )
        .child(
            row()
                .key(ctx.key("chart-donut-bar"))
                .w_full()
                .h(16.0)
                .gap(2.0)
                .radius(4.0)
                .clip_rounded(4.0)
                .children(segments),
        )
        .child(col().w_full().gap(2.0).children(legend))
}

/// Number chart: one large aggregated number, centred in the card.
fn number_chart(ctx: &ViewCtx, state: &super::DbState, model: &ChartModel, pal: &'static Pal) -> El {
    let total: f64 = if model.groups.is_empty() {
        state.rows.len() as f64
    } else {
        model.groups.iter().map(|group| group.value).sum()
    };
    col()
        .key(ctx.key("chart-number"))
        .w_full()
        .min_h(PLOT_H)
        .center()
        .gap(4.0)
        .child(text(format_number(total)).font(NUMBER_STYLE).color(pal.text))
        .child(text(model.measure.clone()).font(T::CHROME_SMALL).color(pal.text_faint))
}

/// The largest plotted value, ignoring negative and non-finite entries.
fn max_value(values: &[f64]) -> f64 {
    values.iter().copied().filter(|value| value.is_finite() && *value > 0.0).fold(0.0, f64::max)
}

/// Round tick values: four intervals with 25% headroom above the largest value, so the
/// tallest bar leaves room for its value label (a max of 5 gets 0, 2, 4, 6, 8 like Notion).
fn nice_ticks(max: f64) -> Vec<f64> {
    if !max.is_finite() || max <= 0.0 {
        return vec![0.0, 1.0];
    }
    let headroom = max * 1.25;
    let raw = max / 4.0;
    let magnitude = 10f64.powf(raw.log10().floor());
    let norm = raw / magnitude;
    let mut step = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    } * magnitude;
    // Whole counts keep whole ticks instead of half or fifth steps.
    if (max - max.round()).abs() < 1e-9 {
        step = step.max(1.0);
    }
    let top = ((headroom / step) - 1e-9).ceil().max(1.0) * step;
    let count = (top / step).round().max(1.0) as usize;
    (0..=count).map(|i| clean(i as f64 * step)).collect()
}

fn clean(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

/// Tick/value label formatting: integers without decimals, fractions without trailing zeros.
fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-9 {
        if rounded.abs() >= 9e15 {
            format!("{rounded:.0}")
        } else {
            format!("{}", rounded.round() as i64)
        }
    } else {
        let text = format!("{rounded:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Geometry of one column bar inside its slot: centred thin bar rising from the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

fn column_bar(slot_x: f32, slot_w: f32, value: f64, top: f64, draw_h: f32) -> BarRect {
    let w = BAR_W.min((slot_w * 0.6).max(4.0));
    let fraction = if top > 0.0 { (value / top).clamp(0.0, 1.0) } else { 0.0 } as f32;
    let h = fraction * draw_h;
    BarRect {
        x: slot_x + (slot_w - w) * 0.5,
        y: draw_h - h,
        w,
        h,
    }
}

/// Horizontal bar fraction of the track width.
fn bar_fraction(value: f64, top: f64) -> f32 {
    if top > 0.0 { (value / top).clamp(0.0, 1.0) as f32 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Location;
    use serde_json::json;

    fn runtime(inline: bool) -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "chart", inline);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    fn key(inline: bool, name: &str) -> String {
        if inline { format!("db-pt:{name}") } else { name.to_owned() }
    }

    fn set_kind(rt: &mut rune::Runtime<AppState>, kind: &str) {
        let value = json!({ "format": { "chart_config": {
            "type": kind,
            "dataConfig": {
                "type": "groups_reducer",
                "groupBy": { "type": "status", "groupBy": "option", "property": "f[]]" },
                "aggregationConfig": { "aggregation": { "aggregator": "count" } }
            },
            "chartFormat": { "axisHideEmptyGroups": false }
        } } });
        rt.update(|s, _| {
            s.records
                .apply_operations(&[notion_model::Operation::update(
                    notion_model::Pointer::new("collection_view", "v-chart", None),
                    value.clone(),
                )])
                .unwrap();
        });
        rt.frame(0.1);
    }

    #[test]
    fn nice_ticks_match_notions_round_axis() {
        assert_eq!(nice_ticks(5.0), vec![0.0, 2.0, 4.0, 6.0, 8.0]);
        assert_eq!(nice_ticks(3.0), vec![0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(nice_ticks(0.0), vec![0.0, 1.0]);
        assert_eq!(nice_ticks(-4.0), vec![0.0, 1.0]);
        let ticks = nice_ticks(10.0);
        assert_eq!(ticks.first(), Some(&0.0));
        assert!(*ticks.last().unwrap() > 10.0);
        assert!(ticks.windows(2).all(|pair| pair[1] > pair[0]));
        let decimals = nice_ticks(0.4);
        assert_eq!(decimals.first(), Some(&0.0));
        assert!(*decimals.last().unwrap() >= 0.4);
    }

    #[test]
    fn max_value_ignores_empty_and_negative_values() {
        assert_eq!(max_value(&[]), 0.0);
        assert_eq!(max_value(&[5.0, 3.0, 2.0]), 5.0);
        assert_eq!(max_value(&[-2.0, f64::NAN, 0.0]), 0.0);
    }

    #[test]
    fn column_bar_is_thin_centred_and_clamped() {
        let rect = column_bar(0.0, 100.0, 5.0, 8.0, 300.0);
        assert_eq!(rect.w, BAR_W);
        assert_eq!(rect.x, 42.0);
        assert!((rect.h - 187.5).abs() < 0.01);
        assert!((rect.y - 112.5).abs() < 0.01);
        // A value above the axis top is clamped instead of overflowing the plot.
        let tall = column_bar(10.0, 20.0, 99.0, 8.0, 300.0);
        assert_eq!(tall.h, 300.0);
        assert_eq!(tall.w, 12.0);
        assert_eq!(tall.x, 14.0);
        assert!((bar_fraction(3.0, 8.0) - 0.375).abs() < 1e-6);
    }

    #[test]
    fn numbers_format_quietly() {
        assert_eq!(format_number(5.0), "5");
        assert_eq!(format_number(2.5), "2.5");
        assert_eq!(format_number(12.340), "12.34");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(f64::NAN), "0");
    }

    #[test]
    fn column_chart_draws_three_bars_with_notion_ticks() {
        for inline in [false, true] {
            let rt = runtime(inline);
            let frame = rt.presented(&key(inline, "chart-frame")).expect("frame");
            let card = rt.presented(&key(inline, "chart-card")).expect("card");
            assert!(frame.0[2] > 400.0 && card.0[2] > 400.0);
            assert!(frame.0[3] >= 340.0 && frame.0[3] <= 420.0, "chart height {} in range", frame.0[3]);

            let bars: Vec<[f32; 4]> = (0..3)
                .map(|i| rt.presented(&key(inline, &format!("chart-bar-{i}"))).expect("bar").0)
                .collect();
            assert!(bars[0][3] > bars[1][3] && bars[1][3] > bars[2][3], "bar heights follow counts");
            // Same baseline, centred inside their slots.
            let bottom = bars[0][1] + bars[0][3];
            for bar in &bars {
                assert!((bar[1] + bar[3] - bottom).abs() < 0.5);
                assert_eq!(bar[2], BAR_W);
            }
            assert!(bars[0][0] < bars[1][0] && bars[1][0] < bars[2][0]);

            // Five y ticks: 0, 2, 4, 6, 8.
            let texts: Vec<String> = rt
                .elements()
                .iter()
                .filter(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with(&key(inline, "chart-tick-text-")))
                })
                .filter_map(|e| e.text.clone())
                .collect();
            assert_eq!(texts.len(), 5, "ticks: {texts:?}");
            assert_eq!(texts, ["0", "2", "4", "6", "8"]);

            let labels: Vec<String> = rt
                .elements()
                .iter()
                .filter(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with(&key(inline, "chart-xlabel-text-")))
                })
                .filter_map(|e| e.text.clone())
                .collect();
            assert_eq!(labels, ["Not started", "In progress", "Done"]);
        }
    }

    #[test]
    fn other_chart_types_render_without_panicking() {
        let mut rt = runtime(false);
        set_kind(&mut rt, "bar");
        assert!(rt.presented("chart-hbar-0").is_some());
        let first = rt.presented("chart-hbar-0").unwrap().0;
        let second = rt.presented("chart-hbar-1").unwrap().0;
        let third = rt.presented("chart-hbar-2").unwrap().0;
        assert!(first[2] > second[2] && second[2] > third[2], "horizontal bar widths follow counts");

        set_kind(&mut rt, "line");
        assert!(rt.presented("chart-point-0").is_some());
        assert!(rt.presented("chart-point-2").is_some());

        set_kind(&mut rt, "donut");
        assert!(rt.presented("chart-donut-seg-0").is_some());
        assert!(rt.presented("chart-legend-0").is_some());

        set_kind(&mut rt, "number");
        let number = rt.presented("chart-number").expect("number chart");
        assert!(number.0[3] >= PLOT_H - 0.5);
        let text = rt
            .elements()
            .iter()
            .find(|e| e.text.as_deref() == Some("10"))
            .and_then(|e| e.text.clone());
        assert!(text.is_some(), "number chart shows the aggregated total");
    }

    #[test]
    fn empty_chart_shows_a_note() {
        let mut rt = runtime(false);
        rt.update(|s, _| {
            let state = s.db.get_mut("db-pt").unwrap();
            state.groups.clear();
            state.grouped = false;
            state.rows.clear();
            state.loading = false;
        });
        rt.frame(0.1);
        assert!(rt.find("chart-bar-0").is_none());
        assert!(rt
            .elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("No chart data"))));
    }

    #[test]
    fn inline_chart_matches_the_page_column() {
        let rt = runtime(true);
        let location = rt.state.tabs.active_tab().unwrap().current().unwrap().location.clone();
        assert_eq!(location, Location::Page("page-pt".into()));
        let frame = rt.presented("db-pt:chart-frame").expect("inline frame");
        assert!(frame.0[2] > 300.0);
    }
}
