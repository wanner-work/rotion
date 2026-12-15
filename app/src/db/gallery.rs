//! Gallery view: grid of cards with covers (gallery_cover) and gallery_properties.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The gallery view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("gallery-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("gallery-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::LAYOUT_GRID, "Gallery view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
