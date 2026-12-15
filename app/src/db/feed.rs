//! Feed view: one large card per row, author line, title, properties.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The feed view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("feed-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("feed-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::NEWSPAPER, "Feed view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
