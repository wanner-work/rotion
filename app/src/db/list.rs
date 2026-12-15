//! List view: one line per row, title left, list_properties right.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The list view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("list-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("list-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::LIST, "List view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
