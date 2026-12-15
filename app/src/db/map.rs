//! Map view: rows placed by their place property (query2.map_by).

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The map view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("map-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("map-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::MAP, "Map view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
