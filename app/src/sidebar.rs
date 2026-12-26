//! Dense, base-layer sidebar with a workspace switcher, quick navigation,
//! Notion sections and unobtrusive session status.

use crate::sidebar_tree::{self, SectionKind, SidebarRow};
use crate::state::{AppState, RowMenu};
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cx, El, col, row, text};

const SECTION_H: f32 = 24.0;
pub const SIDEBAR_W: f32 = 240.0;
/// OpenCode's sidebar end inset. The titlebar toggle also keys its centring off this value.
pub const SIDEBAR_PAD: f32 = 3.0;
/// OpenCode's sidebar start inset. With the shell gutter it leaves the 226 pt row pill width.
const SIDEBAR_PAD_L: f32 = 11.0;

pub fn sidebar_view(s: &AppState, _cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let scroll = s.sidebar.dnd.scroll.clone();
    let view = s
        .active_space_view_id()
        .and_then(|id| s.records.space_view(id));
    let sections = [
        SectionKind::Favorites,
        SectionKind::Teamspaces,
        SectionKind::Private,
    ];
    let mut list = col().w_full().gap(10.0);
    for kind in sections {
        let rows = sidebar_tree::section_rows(&s.records, kind, view.as_ref(), &s.sidebar);
        if rows.is_empty() && kind != SectionKind::Private {
            continue;
        }
        let mut header = section_header(pal, kind);
        if s.sidebar.dnd.drag.as_ref().and_then(|d| d.target.as_ref()).is_some_and(|t| t.row.is_none() && t.kind == kind) {
            header = header.fill(pal.accent.alpha(0.15)).radius(4.0);
        }
        let section = col().w_full().gap(8.0).child(header);
        let mut rows_col = col().w_full().gap(1.0);
        for item in &rows {
            let selected = s
                .tabs
                .active_tab()
                .and_then(|tab| tab.current())
                .is_some_and(|entry| entry.location.page_id() == item.page_id);
            let mut item = item.clone();
            item.key = crate::sidebar_dnd::row_key(kind, &item);
            rows_col = rows_col.child(crate::sidebar_dnd::decorate(sidebar_row_el(s, &item, selected, kind, pal), s, &item, pal));
        }
        list = list.child(section.child(rows_col));
    }

    let contents = col()
        .w(SIDEBAR_W)
        .h_full()
        .opacity(if s.sidebar_hidden { 0.0 } else { 1.0 })
        .opacity_motion(HOVER_FADE)
        .child(
            col()
                .w_full()
                .pl(SIDEBAR_PAD_L)
                .pr(SIDEBAR_PAD)
                .child(quick_find_row(pal)),
        )
        .child(
            col()
                .key("sidebar-scroll")
                .focusable(true)
                .no_focus_ring()
                .on_key(|s: &mut AppState, event, tx| {
                    if event.key == rune::Key::Escape && s.sidebar.dnd.drag.is_some() {
                        s.sidebar.dnd.drag = None;
                        tx.instant();
                        return true;
                    }
                    if event.is_command('z') && s.sidebar.dnd.undo.is_some() {
                        let ops = s.sidebar.dnd.undo.take().unwrap();
                        s.undo_archive(ops, tx);
                        return true;
                    }
                    false
                })
                .on_layout_tx(|s: &mut AppState, rect, _tx| s.sidebar.dnd.viewport = rect)
                .on_scroll_offset(move |pos| scroll.set(pos.offset[1]))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pt(16.0)
                .pb(6.0)
                .pl(SIDEBAR_PAD_L)
                .pr(SIDEBAR_PAD)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                // Fade the top/bottom edge only while rows are hidden behind it.
                .scroll_edge_fade(24.0)
                .child(list),
        )
        .child(sidebar_footer(s, pal))
        // Workspace switcher at the bottom of the sidebar; search is the first row.
        .child(col().w_full().pl(SIDEBAR_PAD_L).pr(SIDEBAR_PAD).pb(8.0).child(workspace_switcher(s, pal)));

    col()
        .key("sidebar")
        .w(if s.sidebar_hidden { 0.0 } else { SIDEBAR_W })
        .h_full()
        .clip_soft(0.0)
        .motion(crate::SIDEBAR_SPRING)
        .child(contents)
}

fn workspace_switcher(s: &AppState, pal: &'static Pal) -> El {
    let space = s
        .spaces
        .iter()
        .find(|space| Some(&space.id) == s.active_space.as_ref());
    let name = space
        .map(|space| space.name.clone())
        .unwrap_or_else(|| "Notion".to_owned());
    let icon = space.and_then(|space| space.icon.clone());
    row()
        .key("workspace-switcher")
        .w_full()
        .h(28.0)
        .pl(8.0)
        .pr(7.0)
        .gap(8.0)
        .center_y()
        .hover_group()
        .fill(if s.workspace_menu {
            pal.active
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(pal.hover)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .radius(6.0)
        .role("button")
        .label("Switch workspace")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| {
            s.workspace_menu = !s.workspace_menu;
            s.row_menu = None;
            tx.instant();
        })
        .child(crate::icon_view::workspace(
            s,
            icon.as_deref(),
            &name,
            space.map(|v| v.id.as_str()).unwrap_or_default(),
            pal,
            16.0,
        ))
        .child(
            text(name)
                .font(T::CHROME)
                .color(if s.workspace_menu { pal.text } else { pal.text_muted })
                .group_color(pal.text)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(icons::ic(&icons::CHEVRONS_UP_DOWN, 14.0, pal.text_faint))
}

fn quick_find_row(pal: &'static Pal) -> El {
    // A plain sidebar row (opencode style): no field chrome, so the magnifier and
    // "Search" share the page rows' icon and title axes.
    row()
        .key("sidebar-search")
        .w_full()
        .h(notion_ui::style::SIDEBAR_ROW_H)
        .pl(8.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover_group()
        .hover_fill(pal.hover)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label("Quick find")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(|s: &mut AppState, tx| {
            crate::menu_quick_find(s, tx);
        })
        .child(row().size(16.0, 16.0).center().child(icons::ic(&icons::SEARCH, 16.0, pal.text_faint).group_color(pal.text)))
        .child(
            text("Search")
                .font(T::CHROME)
                .color(pal.text_faint)
                .group_color(pal.text)
                .grow(1.0),
        )
        .child(
            widgets::kbd(pal, "⌘K")
                .group_opacity(0.0, 1.0)
                .opacity_motion(HOVER_FADE),
        )
}

fn section_header(pal: &'static Pal, kind: SectionKind) -> El {
    let mut header = row()
        .key(format!("section-{:?}", kind.label()))
        .w_full()
        .h(SECTION_H)
        // The label aligns with the row icons' start edge.
        .pl(8.0)
        .pr(4.0)
        .center_y()
        .child(
            text(kind.label())
                .font(T::CHROME_MEDIUM)
                .color(pal.text_muted)
                .group_color(pal.text)
                .truncate()
                .grow(1.0),
        );
    if kind == SectionKind::Private {
        header = header.child(
            widgets::icon_button(
                pal,
                "New private page",
                icons::ic(&icons::PLUS, 14.0, pal.text_muted),
                |s: &mut AppState, tx| {
                    if let Some(id) = s.create_private_page(tx) {
                        s.open_location(Location::Page(id), false, tx);
                        if let Some(tab) = s.tabs.active_tab_mut() { tab.editor.focus_title(); }
                    }
                },
            )
            .key("sidebar-private-new")
            .size(20.0, 20.0)
            .group_opacity(0.0, 1.0)
            .opacity_motion(HOVER_FADE),
        );
    }
    header.hover_group()
}

fn sidebar_row_el(s: &AppState, item: &SidebarRow, selected: bool, kind: SectionKind, pal: &'static Pal) -> El {
    let page_id = item.page_id.clone();
    let prefetch = item.page_id.clone();
    let expand_id = item.page_id.clone();
    let plus_id = item.page_id.clone();
    let menu_id = item.page_id.clone();
    let menu_key = item.key.clone();
    let is_team = item.is_team;
    let expandable = item.is_team || item.has_children || !item.children_known;
    let expanded = s.sidebar.is_expanded(&item.page_id);
    let icon_color = if selected { pal.text } else { pal.text_faint };
    let icon = match &item.icon {
        Some(icon) => crate::icon_view::record(
            s,
            Some(icon),
            if is_team { "team" } else { "block" },
            &item.page_id,
            pal,
            16.0,
        ),
        None => icons::ic(
            if item.is_team {
                &icons::USERS
            } else {
                &icons::FILE_TEXT
            },
            16.0,
            icon_color,
        ),
    };
    let chevron = expandable.then(|| {
        if expanded && s.sync.loading_page(&item.page_id) {
            row()
                .size(18.0, 22.0)
                .center()
                .child(crate::loading::spinner(12.0, pal.text_faint).key("sidebar-loading"))
        } else {
            widgets::disclosure(pal, expanded, move |s: &mut AppState, tx| {
                s.toggle_sidebar_row(&expand_id, tx)
            })
        }
    });
    let table = if is_team { "team" } else { "block" };
    let missing = s.records.get(table, &item.page_id).is_none();
    let title_loading = missing && s.sync.loading_sidebar_record(table, &item.page_id);
    let actions = (!is_team).then(|| {
        let plus_id = plus_id.clone();
        let menu_id = menu_id.clone();
        let menu_key = menu_key.clone();
        row()
            .gap(1.0)
            .child(
                widgets::icon_button(
                    pal,
                    "New subpage",
                    icons::ic(&icons::PLUS, 14.0, pal.text_muted),
                    move |s: &mut AppState, tx| {
                        if let Some(new_id) = s.create_subpage(&plus_id, tx) {
                            s.open_location(Location::Page(new_id), false, tx);
                            if let Some(tab) = s.tabs.active_tab_mut() { tab.editor.focus_title(); }
                        }
                    },
                )
                .size(20.0, 20.0),
            )
            .child(
                widgets::icon_button(
                    pal,
                    "More",
                    icons::ic(&icons::MORE_HORIZONTAL, 14.0, pal.text_muted),
                    move |s: &mut AppState, tx| {
                        s.row_menu = Some(RowMenu {
                            page_id: menu_id.clone(),
                            row_key: menu_key.clone(),
                        });
                        s.workspace_menu = false;
                        tx.instant();
                    },
                )
                .size(20.0, 20.0),
            )
    });
    widgets::sidebar_row_with_title_surface(
        pal,
        widgets::SidebarRow {
            title: &item.title,
            title_loading,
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
                let new_tab = s.cmd_held;
                s.open_location(Location::Page(page_id.clone()), new_tab, tx);
            }
        },
        |surface| crate::sidebar_dnd::drag_surface(surface, s, item, kind),
    )
    .key(item.key.clone())
    .on_middle_press({
        let page_id = item.page_id.clone();
        move |s: &mut AppState, tx| {
            if !is_team {
                s.open_location_background(Location::Page(page_id.clone()), tx);
            }
        }
    })
    .on_hover_change(move |s: &mut AppState, hovered, _tx| {
        if hovered && !is_team {
            s.prefetch_page(&prefetch);
        }
    })
    .on_secondary_press(move |s: &mut AppState, _press: rune::PointerPress, tx| {
        if !is_team {
            s.row_menu = Some(RowMenu {
                page_id: menu_id.clone(),
                row_key: menu_key.clone(),
            });
            s.workspace_menu = false;
            tx.instant();
        }
    })
}

fn sidebar_footer(s: &AppState, pal: &'static Pal) -> El {
    let mut footer = col().w_full().pl(SIDEBAR_PAD_L).pr(SIDEBAR_PAD).pb(8.0).gap(4.0);
    if s.wq.is_read_only() {
        footer = footer.child(
            col()
                .key("write-paused-banner")
                .w_full()
                .px(6.0)
                .gap(6.0)
                .child(
                    text("Writes paused")
                        .font(T::CHROME_SMALL)
                        .color(pal.text_muted),
                )
                .child(
                    row()
                        .gap(12.0)
                        .child(
                            text("Retry")
                                .font(T::CHROME_SMALL)
                                .color(pal.text)
                                .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| {
                                    if let Some(client) = &s.sync.client {
                                        client.set_read_only(false);
                                    }
                                    s.wq.state = crate::sync::WqState::Online;
                                    s.wq.unknown_streak = 0;
                                    if let Some(pump) = s.sync.pump() {
                                        pump.resend_pending();
                                    }
                                    tx.instant();
                                }),
                        )
                        .child(
                            text("Discard changes")
                                .font(T::CHROME_SMALL)
                                .color(pal.text)
                                .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| {
                                    if let Some(pump) = s.sync.pump() {
                                        pump.discard_pending();
                                    }
                                    tx.instant();
                                }),
                        ),
                ),
        );
    }
    if s.session_expiring() {
        footer = footer.child(
            row()
                .key("relogin-banner")
                .w_full()
                .h(32.0)
                .px(8.0)
                .gap(7.0)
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
                        .color(pal.text)
                        .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| {
                            s.start_login();
                            tx.instant();
                        }),
                ),
        );
    }
    footer
}

pub fn workspace_menu(s: &AppState, pal: &'static Pal) -> El {
    let mut menu = widgets::popover(pal).key("workspace-menu").w(236.0);
    menu = menu.child(
        row().h(24.0).px(8.0).center_y().child(
            text("Workspaces")
                .font(T::CHROME_SMALL)
                .color(pal.text_faint),
        ),
    );
    for space in &s.spaces {
        let space_id = space.id.clone();
        let active = Some(&space.id) == s.active_space.as_ref();
        menu = menu.child(
            menu_row(
                pal,
                "menuitem",
                crate::icon_view::workspace(
                    s,
                    space.icon.as_deref(),
                    &space.name,
                    &space.id,
                    pal,
                    18.0,
                ),
                &space.name,
                active,
                false,
            )
            .key(format!("space-{}", space.id))
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                crate::flows::switch_space(s, &space_id, tx);
            }),
        );
    }
    menu = menu.child(menu_separator(pal));
    menu = menu.child(
        menu_row(
            pal,
            "menuitem",
            icons::ic(&icons::SETTINGS, 15.0, pal.text_muted),
            "Workspace settings",
            false,
            false,
        )
        .key("menu-settings")
        .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| {
            s.workspace_menu = false;
            let _ = tx.open_url("https://www.notion.so/profile");
        }),
    );
    menu.child(menu_separator(pal)).child(
        menu_row(
            pal,
            "menuitem",
            icons::ic(&icons::LOG_OUT, 15.0, pal.danger),
            "Log out",
            false,
            true,
        )
        .key("menu-logout")
        .cursor(rune::Cursor::Pointer).on_press_tx(|s: &mut AppState, tx| s.logout(tx)),
    )
}

pub fn row_menu(s: &AppState, menu: &RowMenu, pal: &'static Pal) -> El {
    let page_id = menu.page_id.clone();
    let new_tab_id = menu.page_id.clone();
    let favorite_id = menu.page_id.clone();
    let notion_id = menu.page_id.clone();
    let favorite = s.is_favorite(&menu.page_id);
    // The page header's menu searches the open page (⌘F); sidebar rows' menus don't.
    let find = menu.row_key == "page-more"
        && matches!(s.tabs.active_tab().and_then(|t| t.current()).map(|e| &e.location), Some(Location::Page(id)) if *id == menu.page_id);
    // Appearance & layout applies to the open page, read-only pages keep the plain menu.
    let appearance = find && !s.read_only();
    let full_width = notion_model::actions::page_is_full_width(&s.records, &menu.page_id);
    let floating_toc = notion_model::actions::page_floating_toc(&s.records, &menu.page_id);
    let full_width_id = menu.page_id.clone();
    let floating_toc_id = menu.page_id.clone();
    widgets::popover(pal)
        .key("row-menu")
        .w(208.0)
        .children(find.then(|| {
            menu_row(pal, "menuitem", icons::ic(&icons::SEARCH, 15.0, pal.text_muted), "Find in page", false, false)
                .child(text("⌘F").font(T::CHROME_SMALL).color(pal.text_faint))
                .key("menu-find-in-page")
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(|s: &mut AppState, tx| {
                    s.row_menu = None;
                    crate::page_find::open(s, tx);
                })
        }))
        .children(find.then(|| menu_separator(pal)))
        .children((s.active_space_view_id().is_some() && !s.read_only()).then(|| {
            menu_row(
                pal,
                "menuitem",
                favorite_icon(favorite, 15.0, pal),
                if favorite { "Remove from Favorites" } else { "Add to Favorites" },
                false,
                false,
            )
            .key("menu-favorite")
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                s.row_menu = None;
                s.toggle_favorite(&favorite_id, tx);
            })
        }))
        .children((s.active_space_view_id().is_some() && !s.read_only()).then(|| menu_separator(pal)))
        .children(appearance.then(|| {
            let width_id = full_width_id.clone();
            let toc_id = floating_toc_id.clone();
            col()
                .w_full()
                .gap(2.0)
                .child(
                    row()
                        .w_full()
                        .h(24.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("Appearance & layout")
                                .font(T::CHROME_SMALL)
                                .color(pal.text_faint)
                                .truncate()
                                .grow(1.0),
                        ),
                )
                .child(menu_switch_row(
                    pal,
                    "menu-full-width",
                    icons::ic(&icons::MOVE_HORIZONTAL, 15.0, pal.text_muted),
                    "Full width",
                    full_width,
                    move |s: &mut AppState, tx| {
                        set_page_full_width_app(s, &width_id, !full_width, tx);
                    },
                ))
                .child(menu_switch_row(
                    pal,
                    "menu-table-of-contents",
                    icons::ic(&icons::LIST, 15.0, pal.text_muted),
                    "Table of contents",
                    floating_toc,
                    move |s: &mut AppState, tx| {
                        set_page_floating_toc_app(s, &toc_id, !floating_toc, tx);
                    },
                ))
        }))
        .children(appearance.then(|| menu_separator(pal)))
        .child(
            menu_row(
                pal,
                "menuitem",
                icons::ic(&icons::ARROW_UP_RIGHT, 15.0, pal.text_muted),
                "Open in new tab",
                false,
                false,
            )
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                s.row_menu = None;
                s.open_location(Location::Page(new_tab_id.clone()), true, tx);
            }),
        )
        .child(
            menu_row(
                pal,
                "menuitem",
                icons::ic(&icons::EXTERNAL_LINK, 15.0, pal.text_muted),
                "Open in Notion",
                false,
                false,
            )
            .key("menu-open-in-notion")
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                s.row_menu = None;
                s.open_in_notion(&notion_id, tx);
                tx.instant();
            }),
        )
        .child(menu_separator(pal))
        .child(
            menu_row(
                pal,
                "menuitem",
                icons::ic(&icons::ARCHIVE, 15.0, pal.danger),
                "Archive",
                false,
                true,
            )
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                s.row_menu = None;
                s.archive_page(&page_id, tx);
            }),
        )
}

/// A compact menu row with a switch on the right (the page menu's layout toggles).
/// Clicking toggles in place and leaves the menu open so the switch animates.
fn menu_switch_row<S: 'static>(
    pal: &'static Pal,
    key: &'static str,
    icon: El,
    label: &str,
    on: bool,
    press: impl Fn(&mut S, &mut rune::Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("menuitem")
        .label(label)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(pal.hover)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(press)
        .child(icon)
        .child(
            text(label)
                .font(T::CHROME)
                .color(pal.text_muted)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(widgets::switch(pal, on))
}

fn set_page_full_width_app(s: &mut AppState, page_id: &str, full_width: bool, tx: &mut rune::Tx) {
    let ctx = s.edit_context();
    let action = match notion_model::actions::set_page_full_width(&s.records, &ctx, page_id, full_width) {
        Ok(action) => action,
        Err(err) => {
            s.error("Pages", format!("Could not change page width: {err}"), tx);
            return;
        }
    };
    if let Err(err) = s.apply_action(&action, tx) {
        s.error("Pages", format!("Could not change page width: {err}"), tx);
        return;
    }
    tx.motion_curve(widgets::SWITCH_EASE);
}

fn set_page_floating_toc_app(s: &mut AppState, page_id: &str, shown: bool, tx: &mut rune::Tx) {
    let ctx = s.edit_context();
    let action = match notion_model::actions::set_page_floating_toc(&s.records, &ctx, page_id, shown) {
        Ok(action) => action,
        Err(err) => {
            s.error("Pages", format!("Could not change table of contents: {err}"), tx);
            return;
        }
    };
    if let Err(err) = s.apply_action(&action, tx) {
        s.error("Pages", format!("Could not change table of contents: {err}"), tx);
        return;
    }
    tx.motion_curve(widgets::SWITCH_EASE);
}

/// Notion's favorite star: an outline when off, filled yellow when on.
pub fn favorite_icon(favorite: bool, size: f32, pal: &'static Pal) -> El {
    if favorite {
        // Notion's favorited star: the same warm gold in light and dark.
        rune::icon(&STAR_FILLED, size)
            .color(rune::color::hex("#F5C142").unwrap_or(pal.accent))
            .icon_stroke_scale(icons::stroke_scale(size, STAR_FILLED.view, icons::SOURCE_STROKE))
    } else {
        icons::ic(&icons::STAR, size, pal.text_muted)
    }
}

/// Lucide's star, filled (one-off variant of `icons::STAR`).
static STAR_FILLED: rune::Icon = rune::Icon {
    name: "lucide-star-filled",
    view: 24.0,
    body: r#"<g fill="currentColor" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z" /></g>"#,
};

pub(crate) fn menu_row(
    pal: &'static Pal,
    role: &'static str,
    icon: El,
    label: &str,
    active: bool,
    danger: bool,
) -> El {
    row()
        .role(role)
        .label(label)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(if active {
            pal.active
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(pal.hover)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .child(icon)
        .child(
            text(label)
                .font(T::CHROME)
                .color(if danger {
                    pal.danger
                } else if active {
                    pal.text
                } else {
                    pal.text_muted
                })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(active.then(|| icons::ic(&icons::CHECK, 14.0, pal.text_muted)))
}

pub(crate) fn menu_separator(pal: &'static Pal) -> El {
    row().w_full().h(1.0).my(4.0).fill(pal.border)
}
