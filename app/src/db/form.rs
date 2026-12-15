//! Form view (form_editor): the form's questions, one per property.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_ui::icons;
use rune::El;

/// The form view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let _ = s;
    chrome::body(
        ctx,
        chrome::frame(ctx.key("form-frame"), ctx.pal).padding(chrome::CARD_INSET).child(
            chrome::card(ctx.key("form-card"), ctx.pal)
                .w_full()
                .child(chrome::note(&icons::CLIPBOARD_PEN, "Form view", "Not available yet", ctx.pal)),
        ),
        false,
    )
}
