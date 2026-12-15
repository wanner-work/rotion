//! Board view: columns per group (board_columns reducer), cards with the view's board_properties.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The board view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("board-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("board-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::SQUARE_KANBAN, "Board view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
