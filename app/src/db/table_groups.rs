//! Grouped table: the table_groups reducer's groups, one table section per group with a
//! collapsible header line (chevron, label pill, row count) above its own table.

use super::chrome::{self, CELL_PX, ViewCtx};
use super::view::{
    direct_rows, frame_width, header_row, load_more_row, table_card, table_frame,
    table_new_page_row,
};
use super::DbGroup;
use crate::state::AppState;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{El, col, row, text};
use serde_json::Value;

/// The grouped table view body (frame included per group).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let format = ctx.format(s);
    let group_property = format["collection_group_by"]["property"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some(state) = ctx.state(s) else {
        return fallback(ctx, "No rows yet", "Use New to add the first entry");
    };
    let columns = super::resize::columns(s, ctx.block_id, ctx.view_id);
    let visible: Vec<&DbGroup> = state.groups.iter().filter(|group| group.visible).collect();
    if visible.is_empty() {
        if state.loading {
            let content = chrome::frame(ctx.key("tg-frame"), pal)
                .padding(chrome::CARD_INSET)
                .child(chrome::card(ctx.key("tg-card"), pal).w_full().child(chrome::loading(pal)));
            return chrome::body(ctx, content, false);
        }
        return fallback(ctx, "No rows yet", "Use New to add the first entry");
    }

    let specs = aggregation_specs(s, ctx.view_id);
    let sections: Vec<El> = visible
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let gkp = format!("{}tg-{index}-", ctx.kp);
            let (label, color) = super::group_label(&s.records, ctx.block_id, &group_property, &group.value);
            let row_ids: Vec<String> = group
                .rows
                .iter()
                .filter(|id| s.records.get("block", id).is_none_or(|r| r.value["alive"].as_bool() != Some(false)))
                .cloned()
                .collect();
            let collapsed = state.collapsed.iter().any(|key| key == &group.key);
            let header = group_header(
                &gkp,
                &label,
                &color,
                row_ids.len(),
                collapsed,
                ctx.block_id,
                &group.key,
                pal,
            );
            let mut section = col()
                .key(format!("{gkp}section"))
                .w_full()
                .gap(8.0)
                .child(header);
            if !collapsed {
                let mut card = table_card(&gkp, pal)
                    .child(direct_rows(s, &gkp, ctx.block_id, &row_ids, pal))
                    .children(
                        group
                            .has_more
                            .then(|| load_more_row(ctx.block_id, &gkp, state.loading_more, pal)),
                    )
                    .child(table_new_page_row(&gkp, ctx.block_id, ctx.view_id, pal));
                if let Some(footer) = aggregation_footer(&gkp, &columns, &specs, group, pal) {
                    card = card.child(footer);
                }
                let header_row = header_row(s, &gkp, ctx.block_id, ctx.view_id, &columns, pal);
                section = section.child(table_frame(
                    &gkp,
                    frame_width(&columns),
                    header_row,
                    card,
                    pal,
                ));
            }
            section
        })
        .collect();

    let content = col()
        .key(ctx.key("tg-groups"))
        .w_full()
        .gap(24.0)
        .children(sections);
    chrome::body(ctx, content, true)
}

fn fallback(ctx: &ViewCtx, title: &str, detail: &str) -> El {
    let pal = ctx.pal;
    let content = chrome::frame(ctx.key("tg-frame"), pal)
        .padding(chrome::CARD_INSET)
        .child(
            chrome::card(ctx.key("tg-card"), pal)
                .w_full()
                .child(chrome::note(&icons::TABLE, title, detail, pal)),
        );
    chrome::body(ctx, content, false)
}

/// The collapsible group header: chevron, coloured label pill and muted row count.
fn group_header(
    kp: &str,
    label: &str,
    color: &str,
    count: usize,
    collapsed: bool,
    block_id: &str,
    group_key: &str,
    pal: &'static Pal,
) -> El {
    let block = block_id.to_owned();
    let key = group_key.to_owned();
    row()
        .key(format!("{kp}group-header"))
        .label(label.to_owned())
        .w_full()
        .h(28.0)
        .px(4.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            if let Some(state) = s.db.get_mut(&block) {
                if let Some(position) = state.collapsed.iter().position(|collapsed| collapsed == &key) {
                    state.collapsed.remove(position);
                } else {
                    state.collapsed.push(key.clone());
                }
            }
            tx.instant();
        })
        .child(icons::ic(
            if collapsed { &icons::CHEVRON_RIGHT } else { &icons::CHEVRON_DOWN },
            14.0,
            pal.text_muted,
        ))
        .child(widgets::pill(pal, label, color))
        .child(
            text(count.to_string())
                .font(T::CHROME_SMALL)
                .color(pal.text_muted),
        )
}

/// The view's configured aggregations: (property id, aggregator) from `query2.aggregations`.
fn aggregation_specs(s: &AppState, view_id: &str) -> Vec<(String, String)> {
    s.records
        .get("collection_view", view_id)
        .and_then(|view| view.value["query2"]["aggregations"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|spec| {
            let property = spec["property"].as_str()?.to_owned();
            let aggregator = spec["aggregator"].as_str().unwrap_or_default().to_owned();
            Some((property, aggregator))
        })
        .collect()
}

/// The footer line of a group's table: the aggregation of each column that has one
/// (e.g. "Sum 19" under Estimate), aligned with the column widths.
fn aggregation_footer(
    kp: &str,
    columns: &[super::Column],
    specs: &[(String, String)],
    group: &DbGroup,
    pal: &'static Pal,
) -> Option<El> {
    let mut has_any = false;
    let cells: Vec<El> = columns
        .iter()
        .map(|column| {
            let mut cell = row()
                .key(format!("{kp}db-agg-{}", column.id))
                .w(column.width)
                .h_full()
                .px(CELL_PX)
                .center_y();
            if let Some((_, aggregator)) = specs.iter().find(|(property, _)| property == &column.id)
                && let Some(label) = aggregation_text(aggregator, column, &group.aggregations[column.id.as_str()])
            {
                has_any = true;
                cell = cell.child(
                    text(label)
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate(),
                );
            }
            cell
        })
        .collect();
    has_any.then(|| {
        row()
            .key(format!("{kp}db-aggregations"))
            .w_full()
            .h(32.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], pal.table_row_divider)
            .children(cells)
    })
}

/// "Sum 19" for a property aggregation result and its aggregator.
fn aggregation_text(aggregator: &str, column: &super::Column, result: &Value) -> Option<String> {
    let value = match &result["value"] {
        Value::Null => return None,
        Value::Number(number) => {
            let number = number.as_f64()?;
            let formatted_statistic = matches!(
                aggregator,
                "sum" | "average" | "average_with_empty" | "median" | "min" | "max" | "range"
            );
            if formatted_statistic && column.kind == super::ColumnKind::Number {
                super::format::format_number_value(number, &column.number_format)
            } else {
                format_number(number)
            }
        }
        Value::String(text) => text.clone(),
        Value::Bool(flag) => if *flag { "Yes" } else { "No" }.to_owned(),
        other => other.to_string(),
    };
    Some(format!("{} {value}", aggregator_label(aggregator)))
}

/// Notion's short label for an aggregator type.
fn aggregator_label(aggregator: &str) -> &str {
    match aggregator {
        "sum" => "Sum",
        "average" | "average_with_empty" => "Average",
        "median" => "Median",
        "min" => "Min",
        "max" => "Max",
        "range" => "Range",
        "count" | "count_values" => "Count",
        "count_all" => "Count all",
        "count_empty" => "Empty",
        "count_not_empty" => "Filled",
        "count_unique" => "Unique",
        "percent_empty" => "Empty",
        "percent_not_empty" => "Filled",
        "checked" | "percent_checked" => "Checked",
        "unchecked" | "percent_unchecked" => "Unchecked",
        other => other,
    }
}

/// A computed number without trailing zeros (19, 19.5, 4.25).
fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    if value.fract().abs() < 1e-9 {
        format!("{value:.0}")
    } else {
        let rounded = (value * 100.0).round() / 100.0;
        let mut text = format!("{rounded:.2}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use crate::state::AppState;
    use rune::{Env, Runtime};
    use serde_json::json;

    fn runtime(view: &str, inline: bool) -> Runtime<AppState> {
        let mut s = AppState::default();
        crate::db::views_scene::install(&mut s, view, inline);
        let mut rt = Runtime::new(s, crate::shell::root_view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn grouped_table_renders_each_visible_group_with_its_own_table_and_aggregation() {
        let rt = runtime("table-grouped", false);
        for index in 0..3 {
            let frame = rt.presented(&format!("tg-{index}-db-frame")).expect("group frame").0;
            let header = rt.presented(&format!("tg-{index}-db-header")).expect("group header").0;
            let card = rt.presented(&format!("tg-{index}-db-card")).expect("group card").0;
            let agg = rt.presented(&format!("tg-{index}-db-aggregations")).expect("aggregation footer").0;
            let group_header = rt.presented(&format!("tg-{index}-group-header")).expect("group header line").0;
            assert!(group_header[1] < frame[1], "group header line sits above its table");
            assert!(frame[1] <= header[1] && header[1] + header[3] <= card[1], "header sits in the frame above the card");
            assert!(card[1] < agg[1], "aggregation footer is below the rows");
        }
        let sums: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|element| element.text)
            .filter(|text| text.starts_with("Sum "))
            .collect();
        assert_eq!(sums.len(), 3, "one Sum footer per group: {sums:?}");
        assert!(sums.contains(&"Sum 19".to_owned()));
        assert!(sums.contains(&"Sum 10".to_owned()));
        assert!(sums.contains(&"Sum 3".to_owned()));
    }

    #[test]
    fn aggregations_use_the_column_number_format() {
        let mut column = super::super::Column {
            id: "est~".into(),
            name: "Estimate".into(),
            kind: super::super::ColumnKind::Number,
            width: 120.0,
            options: Vec::new(),
            number_format: "swiss_franc".into(),
        };
        assert_eq!(
            super::aggregation_text("sum", &column, &json!({"value": 45000})),
            Some("Sum CHF 45,000.00".to_owned())
        );
        column.number_format = "percent".into();
        assert_eq!(
            super::aggregation_text("average", &column, &json!({"value": 0.998})),
            Some("Average 99.8%".to_owned())
        );
        assert_eq!(
            super::aggregation_text("count", &column, &json!({"value": 6})),
            Some("Count 6".to_owned())
        );
    }

    #[test]
    fn collapsing_a_group_hides_its_table_until_clicked_again() {
        let mut rt = runtime("table-grouped", false);
        let (x, y) = rt.find("tg-0-group-header").expect("group header");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.db["db-pt"].collapsed, vec!["status:by_option-Not started".to_owned()]);
        assert!(rt.find("tg-0-db-frame").is_none(), "collapsed group hides its table");
        assert!(rt.find("tg-1-db-frame").is_some(), "other groups stay open");
        let (x, y) = rt.find("tg-0-group-header").expect("collapsed group header");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert!(rt.state.db["db-pt"].collapsed.is_empty());
        assert!(rt.find("tg-0-db-frame").is_some());
    }

    #[test]
    fn grouped_table_works_inline_with_prefixed_keys() {
        let rt = runtime("table-grouped", true);
        assert!(rt.find("db-pt:tg-0-db-frame").is_some());
        assert!(rt.find("db-pt:tg-2-group-header").is_some());
    }
}
