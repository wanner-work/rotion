//! Calendar view: month grid by calendar_by, rows as event bars.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The calendar view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("calendar-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("calendar-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::CALENDAR, "Calendar view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
