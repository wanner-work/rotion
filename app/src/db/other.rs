//! Views Rotion cannot show (dashboards; their widgets need Notion's Business plan and
//! queries of their own): a quiet card in the database frame.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The placeholder body.
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("other-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("other-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::LAYOUT_DASHBOARD, "Dashboards open in Notion", "Rotion shows this database's other views", ctx.pal)),
        ),
        false,
    )
}
