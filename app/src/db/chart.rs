//! Chart view: chart_config (column/bar/line/donut) over grouped_chart_results.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The chart view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("chart-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("chart-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::CHART_COLUMN, "Chart view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
