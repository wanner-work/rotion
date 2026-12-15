//! Timeline view: rows as bars on a day axis by timeline_by, optional table on the left.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The timeline view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("timeline-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("timeline-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::CHART_GANTT, "Timeline view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
