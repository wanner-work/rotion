//! The unified 36 pt titlebar: native traffic-light inset, compact navigation
//! controls and quiet pill tabs on the window's base layer.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cx, Cursor, El, row, text};

pub const TITLEBAR_H: f32 = 36.0;
const TAB_H: f32 = 28.0;

pub fn titlebar_view(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let lights = cx.titlebar_inset();
    let leading = (lights + 8.0).max(14.0);
    let toggle = widgets::icon_button(
        pal,
        if s.sidebar_hidden { "Show sidebar (⌘\\)" } else { "Hide sidebar (⌘\\)" },
        icons::ic(&icons::PANEL_LEFT, 16.0, pal.text_muted),
        |s: &mut AppState, tx| crate::menu_toggle_sidebar(s, tx),
    )
    .key("sidebar-toggle")
    .fill(if s.sidebar_hidden { Color::TRANSPARENT } else { pal.hover })
    .no_window_drag();
    let search = widgets::icon_button(
        pal,
        "Quick find (⌘P)",
        icons::ic(&icons::SEARCH, 16.0, pal.text_muted),
        |s: &mut AppState, tx| {
            s.row_menu = None;
            s.workspace_menu = false;
            s.quick_find.open(false);
        },
    )
    .key("quick-find-button")
    .no_window_drag();

    let count = s.tabs.tabs.len();
    let tab_w = if count > 6 { 112.0 } else if count > 3 { 136.0 } else { 164.0 };
    let mut strip = row().key("tab-strip").grow(1.0).min_w(0.0).h(TAB_H).center_y();
    for index in 0..count {
        let active = index == s.tabs.active;
        let title = tab_title(s, index);
        let icon = tab_icon(s, index, pal);
        strip = strip.child(tab(s, index, title, icon, active, tab_w, pal));
        let next_active = index + 1 == s.tabs.active;
        if index + 1 < count && !active && !next_active {
            strip = strip.child(
                row()
                    .key(format!("tab-separator-{index}"))
                    .size(1.0, 14.0)
                    .mx(3.0)
                    .fill(pal.border),
            );
        }
    }

    let new_tab = widgets::icon_button(
        pal,
        "New tab (⌘T)",
        icons::ic(&icons::PLUS, 16.0, pal.text_muted),
        |s: &mut AppState, tx| {
            s.tabs.new_tab();
            s.quick_find.open(true);
            s.persist_tabs();
            tx.instant();
        },
    )
    .key("new-tab")
    .ml(6.0)
    .no_window_drag();

    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .pl(leading)
        .pr(10.0)
        .pt(8.0)
        .gap(4.0)
        .center_y()
        .fill(pal.sidebar_bg)
        .window_drag()
        .child(toggle)
        .child(search)
        .child(row().w(8.0))
        .child(strip.no_window_drag())
        .child(new_tab)
}

fn tab(
    _s: &AppState,
    index: usize,
    title: String,
    icon: El,
    active: bool,
    width: f32,
    pal: &'static Pal,
) -> El {
    let close = row()
        .key(format!("tab-close-{index}"))
        .size(18.0, 18.0)
        .center()
        .radius(4.0)
        .hover_fill(pal.active)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .group_opacity(if active { 1.0 } else { 0.0 }, 1.0)
        .opacity_motion(HOVER_FADE)
        .role("button")
        .label("Close tab")
        .help("Close tab (⌘W)")
        .focusable(true)
        .press_on_return()
        .no_focus_ring()
        .cursor(Cursor::Pointer)
        .no_window_drag()
        .on_press_tx(move |s: &mut AppState, tx| {
            s.tabs.close(index);
            s.open_current_page(tx);
            s.persist_tabs();
            tx.instant();
        })
        .child(icons::ic(&icons::X, 12.0, pal.text_faint));

    row()
        .key(format!("tab-{index}"))
        .role("tab")
        .label(title.clone())
        .w(width)
        .h(TAB_H)
        .pl(9.0)
        .pr(5.0)
        .gap(7.0)
        .center_y()
        .radius(8.0)
        .hover_group()
        .fill(if active { pal.active } else { Color::TRANSPARENT })
        .hover_fill(if active { pal.active } else { pal.hover })
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .focusable(true)
        .press_on_return()
        .focus_selected(active)
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(Cursor::Pointer)
        .on_press_tx(move |s: &mut AppState, tx| {
            if s.tabs.active != index {
                s.tabs.save_active_scroll();
                s.tabs.active = index;
                s.open_current_page(tx);
                tx.instant();
            }
        })
        .child(icon)
        .child(
            text(title)
                .font(if active { T::CHROME_MEDIUM } else { T::CHROME })
                .color(if active { pal.text } else { pal.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(close)
}

fn tab_icon(s: &AppState, index: usize, pal: &'static Pal) -> El {
    let Some(entry) = s.tabs.tabs.get(index).and_then(|tab| tab.current()) else {
        return icons::ic(&icons::FILE_TEXT, 14.0, pal.text_faint);
    };
    if let Some(icon) = page_icon(s, &entry.location) {
        return text(icon).font(T::CHROME).w(16.0).center();
    }
    let glyph = if entry.location.is_db() { &icons::TABLE } else { &icons::FILE_TEXT };
    icons::ic(glyph, 14.0, pal.text_muted)
}

pub fn page_icon(s: &AppState, location: &Location) -> Option<String> {
    s.records
        .get("block", location.page_id())
        .and_then(|record| record.value["format"]["page_icon"].as_str())
        .map(str::to_owned)
}

pub fn tab_title(s: &AppState, index: usize) -> String {
    let Some(tab) = s.tabs.tabs.get(index) else { return "New tab".into() };
    let Some(entry) = tab.current() else { return "New tab".into() };
    let title = s
        .records
        .get("block", entry.location.page_id())
        .map(|record| {
            record.value["properties"]["title"]
                .as_array()
                .map(|segments| {
                    segments
                        .iter()
                        .filter_map(|segment| segment[0].as_str())
                        .collect::<String>()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    if title.is_empty() {
        if entry.location.is_db() { "Database".into() } else { "Untitled".into() }
    } else {
        title
    }
}
