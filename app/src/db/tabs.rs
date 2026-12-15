//! The view tabs above a database (Notion's view switcher): one tab per view with the
//! view type's icon and name; clicking one shows that view and queries it.

use crate::state::AppState;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Color, El, row, text};

/// The tab strip for the database `block_id`; `kp` prefixes every element key.
pub fn strip(s: &AppState, block_id: &str, kp: &str, pal: &'static Pal) -> El {
    let state = s.db.get(block_id).cloned().unwrap_or_default();
    let views = super::view_ids(&s.records, block_id);
    let block_owned = block_id.to_owned();
    let mut tabs = row()
        .gap(2.0)
        .padding(2.0)
        .radius(8.0)
        .fill(pal.hover);
    for (index, view) in views.iter().enumerate() {
        let view = view.clone();
        let title = super::view_name(&s.records, &view);
        let tab_kind = super::view_kind(&s.records, &view);
        let active = index == state.view_index;
        let tabs_block = block_owned.clone();
        tabs = tabs.child(
            row()
                .key(format!("{kp}db-view-{index}"))
                .h(24.0)
                .pl(8.0)
                .pr(10.0)
                .gap(6.0)
                .center_y()
                .radius(6.0)
                .fill(if active { pal.surface } else { Color::TRANSPARENT })
                .hover_fill(if active { pal.surface } else { pal.hover })
                .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                    if let Some(state) = s.db.get_mut(&tabs_block) {
                        state.view_index = index;
                    }
                    if let Some(state) = s.db.get_mut(&tabs_block) {
                        state.rows.clear();
                        state.reset_paging();
                    }
                    s.start_db_query(&tabs_block, &view);
                    tx.instant();
                })
                .child(icons::ic(tab_kind.icon(), 14.0, if active { pal.text } else { pal.text_muted }))
                .child(
                    text(title)
                        .font(T::CHROME_MEDIUM)
                        .color(if active { pal.text } else { pal.text_muted })
                        .truncate(),
                ),
        );
    }
    tabs
}
