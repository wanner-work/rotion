//! Grouped table: table_groups reducer, one table section per group.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The grouped table view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("table-groups-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("table-groups-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::TABLE, "Grouped table view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
