//! Collection row context menu.
use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{El, row, text};

pub fn menu(s: &AppState, pal: &'static Pal) -> El {
    let menu = s.db_menu.as_ref().unwrap();
    let mut el =
        widgets::popover(pal)
            .key("db-row-menu")
            .w(235.0)
            .on_key(|s: &mut AppState, key, tx| {
                let Some(menu) = s.db_menu.clone() else {
                    return false;
                };
                if key.is_command('d') {
                    let view = super::view_ids(&s.records, &menu.block)
                        .get(s.db.get(&menu.block).map(|d| d.view_index).unwrap_or(0))
                        .cloned()
                        .unwrap_or_default();
                    s.db_menu = None;
                    s.duplicate_db_page(&menu.block, &view, &menu.page, tx);
                    tx.instant();
                    return true;
                }
                if matches!(key.key, rune::Key::Backspace | rune::Key::Delete) {
                    s.db_menu = None;
                    s.archive_page(&menu.page, tx);
                    return true;
                }
                false
            });
    for (label, shortcut, icon, action) in [
        ("Open in new tab", "", &icons::ARROW_UP_RIGHT, 0),
        ("Copy link", "", &icons::LINK, 2),
        ("Duplicate", "⌘D", &icons::COPY, 3),
        ("Move to Trash", "Del", &icons::TRASH_2, 4),
    ] {
        let page = menu.page.clone();
        let block = menu.block.clone();
        el = el.child(
            row()
                .key(format!("db-menu-{action}"))
                .role("menuitem")
                .label(label)
                .w_full()
                .h(32.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .hover_fill(pal.hover)
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.db_menu = None;
                    let view = super::view_ids(&s.records, &block)
                        .get(s.db.get(&block).map(|d| d.view_index).unwrap_or(0))
                        .cloned()
                        .unwrap_or_default();
                    match action {
                        0 => s.open_location(Location::Page(page.clone()), true, tx),
                        2 => tx.copy(format!(
                            "https://app.notion.com/p/{}",
                            page.replace('-', "")
                        )),
                        3 => s.duplicate_db_page(&block, &view, &page, tx),
                        _ => {
                            s.archive_page(&page, tx);
                        }
                    }
                    tx.instant();
                })
                .child(icons::ic(
                    icon,
                    15.0,
                    if action == 4 {
                        pal.danger
                    } else {
                        pal.text_muted
                    },
                ))
                .child(text(label).grow(1.0).font(T::CHROME).color(if action == 4 {
                    pal.danger
                } else {
                    pal.text
                }))
                .child(text(shortcut).font(T::CHROME_SMALL).color(pal.text_faint)),
        );
    }
    el
}
