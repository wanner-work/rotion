//! The sidebar (spec 5.1): workspace switcher at the top, the real Notion
//! sections (Favorites, Teamspaces, Private), lazy children with chevrons,
//! hover prefetch and hover plus, context menu archive with undo.

use crate::sidebar_tree::{self, SectionKind, SidebarRow};
use crate::state::{AppState, RowMenu};
use crate::tabs::Location;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cx, El, col, row, text};

/// Height of the section header rows.
const SECTION_H: f32 = 26.0;

pub const SIDEBAR_W: f32 = 260.0;

pub fn sidebar_view(s: &AppState, _cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let view = s
        .active_space_view_id()
        .and_then(|id| s.records.space_view(id));
    let sections = [SectionKind::Favorites, SectionKind::Teamspaces, SectionKind::Private];
    let mut list = col().w_full().gap(6.0);
    for kind in sections {
        let rows = sidebar_tree::section_rows(&s.records, kind, view.as_ref(), &s.sidebar);
        if rows.is_empty() && kind != SectionKind::Private {
            continue;
        }
        list = list.child(section_header(s, pal, kind, rows.is_empty()));
        for (index, row) in rows.iter().enumerate() {
            let selected = s.current_page() == Some(row.page_id.as_str());
            let version = s.records.get("block", &row.page_id).map(|r| r.version).unwrap_or(0);
            let row = row.clone();
            let expanded = s.sidebar.is_expanded(&row.page_id);
            let dark = pal.dark;
            list = list.child(rune::memo(
                format!("sb-{}-{index}", row.key),
                (version, selected, expanded, dark, row.children_known, row.has_children, row.depth, row.title.clone()),
                move || sidebar_row_el(s, &row, selected, pal),
            ));
        }
    }

    col()
        .key("sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .fill(pal.sidebar_bg)
        .border_sides([0.0, 0.0, 1.0, 0.0], pal.border)
        .child(workspace_switcher(s, pal))
        .child(
            col()
                .key("sidebar-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .py(6.0)
                .px(8.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(list.grow(1.0)),
        )
        .child(sidebar_footer(s, pal))
}

/// The workspace switcher row at the very top.
fn workspace_switcher(s: &AppState, pal: &'static Pal) -> El {
    let name = s
        .spaces
        .iter()
        .find(|space| Some(&space.id) == s.active_space.as_ref())
        .map(|space| space.name.clone())
        .unwrap_or_else(|| "Notion".to_owned());
    let icon = s
        .spaces
        .iter()
        .find(|space| Some(&space.id) == s.active_space.as_ref())
        .and_then(|space| space.icon.clone());
    row()
        .key("workspace-switcher")
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(9.0)
        .center_y()
        .hover_fill(pal.hover)
        .radius(6.0)
        .role("button")
        .label("Switch workspace")
        .on_press_tx(|s: &mut AppState, tx| {
            s.workspace_menu = !s.workspace_menu;
            s.row_menu = None;
            tx.instant();
        })
        .child(
            row()
                .size(22.0, 22.0)
                .center()
                .radius(6.0)
                .fill(pal.surface)
                .border(1.0, pal.border)
                .child(match icon {
                    Some(icon) => text(icon).font(T::CHROME).color(pal.text),
                    None => icons::ic(&icons::HOUSE, 14.0, pal.text_muted),
                }),
        )
        .child(
            text(name)
                .font(T::CHROME_MEDIUM)
                .color(pal.text)
                .truncate()
                .grow(1.0),
        )
        .child(icons::ic(&icons::CHEVRON_DOWN, 14.0, pal.text_faint))
}

fn section_header(_s: &AppState, pal: &'static Pal, kind: SectionKind, empty: bool) -> El {
    let label = if empty { format!("{} (empty)", kind.label()) } else { kind.label().to_owned() };
    let mut header = row()
        .key(format!("section-{label:?}"))
        .w_full()
        .h(SECTION_H)
        .px(8.0)
        .center_y()
        .child(
            text(label)
                .font(T::CHROME_SMALL)
                .color(pal.text_faint)
                .truncate()
                .grow(1.0),
        );
    if kind == SectionKind::Private {
        header = header.child(
            row()
                .key("sidebar-private-new")
                .size(20.0, 20.0)
                .center()
                .radius(5.0)
                .hover_fill(pal.hover)
                .role("button")
                .label("New private page")
                .on_press_tx(|s: &mut AppState, tx| {
                    if let Some(id) = s.create_private_page(tx) {
                        s.open_location(Location::Page(id), false, tx);
                    }
                })
                .child(icons::ic(&icons::PLUS, 14.0, pal.text_muted)),
        );
    }
    header
}

/// One sidebar row via the notion-ui widget, with the app's handlers.
fn sidebar_row_el(s: &AppState, item: &SidebarRow, selected: bool, pal: &'static Pal) -> El {
    let page_id = item.page_id.clone();
    let prefetch = item.page_id.clone();
    let expand_id = item.page_id.clone();
    let plus_id = item.page_id.clone();
    let menu_id = item.page_id.clone();
    let menu_key = item.key.clone();
    let is_team = item.is_team;
    let expandable = item.is_team || item.has_children || !item.children_known;
    let expanded = s.sidebar.is_expanded(&item.page_id);

    let icon = match &item.icon {
        Some(icon) => text(icon.clone()).font(T::CHROME).color(pal.text_muted),
        None => icons::ic(&icons::FILE_TEXT, 16.0, pal.text_muted),
    };

    let chevron = expandable.then(|| {
        widgets::disclosure(pal, expanded, move |s: &mut AppState, tx| {
            s.toggle_sidebar_row(&expand_id, tx);
        })
    });

    let actions = (!is_team).then(|| {
        let plus_id = plus_id.clone();
        let menu_id = menu_id.clone();
        let menu_key = menu_key.clone();
        row()
            .gap(2.0)
            .child(
                widgets::icon_button(pal, "New subpage", icons::ic(&icons::PLUS, 13.0, pal.text_muted), move |s: &mut AppState, tx| {
                    if let Some(new_id) = s.create_subpage(&plus_id, tx) {
                        s.open_location(Location::Page(new_id), false, tx);
                    }
                })
                .size(18.0, 22.0),
            )
            .child(
                widgets::icon_button(pal, "More", icons::ic(&icons::MORE_HORIZONTAL, 14.0, pal.text_muted), move |s: &mut AppState, tx| {
                    s.row_menu = Some(RowMenu { page_id: menu_id.clone(), row_key: menu_key.clone() });
                    s.workspace_menu = false;
                    tx.instant();
                })
                .size(18.0, 22.0),
            )
    });

    let open_row = widgets::sidebar_row(
        pal,
        widgets::SidebarRow {
            title: &item.title,
            depth: item.depth,
            selected,
            icon,
            chevron,
            actions,
        },
        move |s: &mut AppState, tx| {
            if is_team {
                s.toggle_sidebar_row(&page_id, tx);
            } else {
                // Cmd-click opens in a new tab (mods tracked via
                // App::on_modifiers).
                let new_tab = s.cmd_held;
                s.open_location(Location::Page(page_id.clone()), new_tab, tx);
            }
        },
    );

    open_row
        .on_hover_change(move |s: &mut AppState, hovered, _tx| {
            if hovered && !is_team {
                s.prefetch_page(&prefetch);
            }
        })
        .on_secondary_press(move |s: &mut AppState, _press: rune::PointerPress, tx| {
            if !is_team {
                s.row_menu = Some(RowMenu { page_id: menu_id.clone(), row_key: menu_key.clone() });
                s.workspace_menu = false;
                tx.instant();
            }
        })
}

/// Footer banners: session expiry, offline indicator, read-only notice.
fn sidebar_footer(s: &AppState, pal: &'static Pal) -> El {
    let mut footer = col().w_full().px(10.0).pb(10.0).gap(6.0);
    if s.wq.is_read_only() {
        footer = footer.child(banner(
            pal,
            &icons::LOCK,
            "Read-only: the Notion API changed. Edits are disabled.",
            pal.danger,
        ));
    }
    if s.wq.is_offline() || s.wq.needs_login() {
        let label = if s.wq.needs_login() {
            "Logged out — log in again".to_owned()
        } else {
            format!("Offline — {} changes pending", s.wq.pending)
        };
        let icon = if s.wq.needs_login() { &icons::LOCK } else { &icons::WIFI_OFF };
        footer = footer.child(banner(pal, icon, &label, pal.text_muted));
    } else if s.wq.pending > 0 {
        footer = footer.child(banner(
            pal,
            &icons::CLOUD_OFF,
            &format!("{} changes pending", s.wq.pending),
            pal.text_muted,
        ));
    }
    if s.session_expiring() {
        footer = footer.child(
            row()
                .key("relogin-banner")
                .w_full()
                .h_fit()
                .px(8.0)
                .py(6.0)
                .gap(6.0)
                .center_y()
                .radius(6.0)
                .fill(pal.hover)
                .child(icons::ic(&icons::LOCK, 13.0, pal.text_muted))
                .child(
                    text("Session expires soon")
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted)
                        .truncate()
                        .grow(1.0),
                )
                .child(
                    text("Log in")
                        .font(T::CHROME_SMALL)
                        .color(pal.accent)
                        .on_press_tx(|s: &mut AppState, tx| {
                            s.start_login();
                            tx.instant();
                        }),
                ),
        );
    }
    footer
}

fn banner(pal: &'static Pal, icon: &'static rune::Icon, label: &str, color: Color) -> El {
    row()
        .w_full()
        .h_fit()
        .px(8.0)
        .py(6.0)
        .gap(6.0)
        .items_start()
        .radius(6.0)
        .fill(pal.hover)
        .child(icons::ic(icon, 13.0, color))
        .child(text(label).font(T::CHROME_SMALL).color(color).wrap().grow(1.0))
}

/// The workspace menu contents (anchored at the root view).
pub fn workspace_menu(s: &AppState, pal: &'static Pal) -> El {
    let mut menu = widgets::popover(pal).key("workspace-menu");
    for space in &s.spaces {
        let space_id = space.id.clone();
        let active = Some(&space.id) == s.active_space.as_ref();
        menu = menu.child(
            row()
                .key(format!("space-{}", space.id))
                .role("menuitem")
                .w(220.0)
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(5.0)
                .fill(if active { pal.active } else { Color::TRANSPARENT })
                .hover_fill(pal.hover)
                .on_press_tx(move |s: &mut AppState, tx| {
                    crate::flows::switch_space(s, &space_id, tx);
                })
                .child(match &space.icon {
                    Some(icon) => text(icon.clone()).font(T::CHROME).color(pal.text_muted),
                    None => icons::ic(&icons::HOUSE, 14.0, pal.text_muted),
                })
                .child(
                    text(space.name.clone())
                        .font(T::CHROME)
                        .color(if active { pal.text } else { pal.text_muted })
                        .truncate()
                        .grow(1.0),
                )
                .children(active.then(|| icons::ic(&icons::CHECK, 14.0, pal.accent))),
        );
    }
    menu
        .child(
            row()
                .key("menu-separator")
                .w_full()
                .h(1.0)
                .my(4.0)
                .fill(pal.border),
        )
        .child(
            row()
                .key("menu-logout")
                .role("menuitem")
                .w(220.0)
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(pal.hover)
                .on_press_tx(|s: &mut AppState, tx| {
                    s.logout(tx);
                })
                .child(icons::ic(&icons::LOG_OUT, 14.0, pal.danger))
                .child(
                    text("Log out")
                        .font(T::CHROME)
                        .color(pal.danger)
                        .truncate()
                        .grow(1.0),
                ),
        )
}

/// The row context menu contents (anchored at the root view).
pub fn row_menu(_s: &AppState, menu: &RowMenu, pal: &'static Pal) -> El {
    let page_id = menu.page_id.clone();
    let new_tab_id = menu.page_id.clone();
    widgets::popover(pal)
        .key("row-menu")
        .child(
            row()
                .role("menuitem")
                .w(200.0)
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(pal.hover)
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.open_location(Location::Page(new_tab_id.clone()), true, tx);
                })
                .child(icons::ic(&icons::ARROW_UP_RIGHT, 14.0, pal.text_muted))
                .child(
                    text("Open in new tab")
                        .font(T::CHROME)
                        .color(pal.text_muted)
                        .truncate()
                        .grow(1.0),
                ),
        )
        .child(
            row()
                .role("menuitem")
                .w(200.0)
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(pal.hover)
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.archive_page(&page_id, tx);
                })
                .child(icons::ic(&icons::ARCHIVE, 14.0, pal.danger))
                .child(
                    text("Archive")
                        .font(T::CHROME)
                        .color(pal.danger)
                        .truncate()
                        .grow(1.0),
                ),
        )
}
