//! The unified 36 pt titlebar: native traffic-light inset, compact navigation
//! controls and quiet pill tabs on the window's base layer.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cursor, Cx, El, row, text};

pub const TITLEBAR_H: f32 = 36.0;
/// One inset for the window's top-left corner: the traffic lights sit this far from the left
/// and top edges, the sidebar content (search field, rows) starts this far from the left edge,
/// ends this far before the page panel, and starts this far below the traffic lights.
/// The titlebar's 6 pt top padding + 30 pt row centres on 21 pt = 14 + 14 / 2, the lights' centre.
pub const CHROME_INSET: f32 = 14.0;
const TAB_H: f32 = 30.0;
const TAB_MIN_W: f32 = 120.0;
const TAB_W: f32 = 200.0;
const TAB_GAP: f32 = 6.0;
const NEW_TAB_GAP: f32 = TAB_GAP;
const NEW_TAB_W: f32 = 28.0;

pub fn titlebar_view(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let lights = cx.titlebar_inset();
    let leading = (lights + 12.0).max(14.0);
    let toggle = widgets::icon_button(
        pal,
        if s.sidebar_hidden {
            "Show sidebar (⌘\\)"
        } else {
            "Hide sidebar (⌘\\)"
        },
        icons::ic(&icons::PANEL_LEFT, 16.0, pal.text_muted),
        |s: &mut AppState, tx| crate::menu_toggle_sidebar(s, tx),
    )
    .key("sidebar-toggle")
    .size(36.0, 28.0)
    .no_window_drag();
    let search = widgets::icon_button(
        pal,
        "Quick find (⌘K)",
        icons::ic(&icons::SEARCH, 16.0, pal.text_muted),
        |s: &mut AppState, tx| crate::menu_quick_find(s, tx),
    )
    .key("quick-find-button")
    .size(36.0, 28.0)
    .no_window_drag();
    let nav = row()
        .key("titlebar-nav")
        .gap(2.0)
        .center_y()
        // The search icon only appears while the sidebar (with its search field) is hidden.
        .children(s.sidebar_hidden.then_some(search))
        .child(toggle);

    // With every tab closed, the remaining blank tab is not shown; the strip only
    // keeps its "+" button.
    let all_closed = s.tabs.tabs.len() == 1 && s.tabs.tabs[0].current().is_none();
    let count = if all_closed { 0 } else { s.tabs.tabs.len() };
    let available = cx
        .layout_size("tab-strip")
        .map(|[w, _]| (w - NEW_TAB_GAP - NEW_TAB_W).max(0.0))
        .unwrap_or(f32::INFINITY);
    // Every tab has the same width, independent of its title and of being active,
    // so switching tabs never resizes anything; tabs only shrink together for space.
    let preferred = vec![TAB_W; count];
    let (widths, scrolling) = tab_widths(&preferred, available);
    let mut list = row()
        .key("tab-list")
        .role("tablist")
        .label("Tabs")
        .h(TAB_H)
        .gap(TAB_GAP)
        .center_y();
    for index in 0..count {
        let active = index == s.tabs.active;
        let title = tab_title(s, index);
        let icon = tab_icon(s, index, pal);
        let previous_active = index.checked_sub(1) == Some(s.tabs.active);
        let separator = index > 0 && !active && !previous_active;
        list = list.child(tab(
            s,
            index,
            title,
            icon,
            active,
            separator,
            widths[index],
            pal,
        ));
    }

    let mut viewport = row()
        .key("tab-viewport")
        .h(TAB_H)
        .shrink()
        .min_w(0.0)
        .center_y()
        .no_window_drag();
    if scrolling {
        viewport = viewport.scroll_x().scroll_edge_fade(16.0);
    }
    viewport = viewport.child(list);

    let new_tab = widgets::icon_button(
        pal,
        "New tab (⌘T)",
        icons::ic(&icons::PLUS, 16.0, pal.text_muted),
        |s: &mut AppState, tx| crate::menu_new_tab(s, tx),
    )
    .key("new-tab")
    .no_window_drag();

    let strip = row()
        .key("tab-strip")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(TAB_H)
        .gap(NEW_TAB_GAP)
        .center_y()
        .child(viewport)
        // With every tab closed the strip is empty, without the "+" either.
        .children((!all_closed).then_some(new_tab));

    // With the sidebar shown, the left zone (traffic lights + toggle + search) is as
    // wide as the sidebar column, so the first tab starts exactly at the page panel's
    // left edge. With the sidebar hidden, tabs follow the icons directly.
    let gutter = notion_ui::style::SHELL_GUTTER;
    let panel_left = gutter + crate::sidebar::SIDEBAR_W + gutter;
    // Icons sit right-aligned in the zone, next to the tabs. With the sidebar shown, the
    // toggle's drawn panel glyph (rect at 3/24 minus half its 1.75 stroke, in a 16 pt box) ends
    // exactly on the search field's right edge, CHROME_INSET before the page panel.
    let glyph_inset = 16.0 * (3.0 - 1.75 / 2.0) / 24.0;
    let toggle_pad = (36.0 - 16.0) / 2.0;
    let zone_pr = if s.sidebar_hidden { 8.0 } else { CHROME_INSET - glyph_inset - toggle_pad };
    let mut zone = row()
        .key("titlebar-zone")
        .h(TAB_H)
        .pl(leading)
        .pr(zone_pr)
        .center_y()
        .motion(rune::Spring::new(0.24, 0.0))
        .child(row().grow(1.0))
        .child(nav);
    if !s.sidebar_hidden {
        zone = zone.w(panel_left).min_w(panel_left);
    }
    row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .pr(10.0)
        .pt(TITLEBAR_H - TAB_H)
        .center_y()
        .fill(pal.sidebar_bg)
        .window_drag()
        .child(zone)
        .child(strip)
        .children(update_button(s, pal))
        .child(history_nav(s, pal))
}

/// "Restart to update" once an update is staged; "Update available" (opens the release page) when
/// this bundle can't replace itself.
fn update_button(s: &AppState, pal: &'static Pal) -> Option<El> {
    use crate::updater::Status;
    let (label, help, primary) = match &s.updater.status {
        Status::Ready { version } => ("Restart to update".to_owned(), format!("Rotion {version} is ready to install"), true),
        Status::Blocked { version, why } => (format!("Update {version} available"), why.clone(), false),
        _ => return None,
    };
    let (fill, hover, color) = if primary {
        (pal.button, pal.button.alpha(0.86), pal.button_text)
    } else {
        (pal.hover, pal.active, pal.text_muted)
    };
    Some(
        row()
            .key("update-button")
            .h(24.0)
            .px(10.0)
            .ml(6.0)
            .center_y()
            .radius(6.0)
            .fill(fill)
            .hover_fill(hover)
            .hover_motion(HOVER_FADE, HOVER_FADE)
            .role("button")
            .label(label.clone())
            .help(help)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.0, 1.0, pal.accent.alpha(0.42))
            .cursor(Cursor::Pointer)
            .no_window_drag()
            .on_press_tx(|s: &mut AppState, tx| match s.updater.status.clone() {
                crate::updater::Status::Ready { .. } => crate::updater::restart_to_update(s, tx),
                crate::updater::Status::Blocked { version, .. } => crate::updater::open_release_page(&version),
                _ => {}
            })
            .child(text(label).font(T::CHROME_MEDIUM).color(color)),
    )
}

/// Back / forward in the active tab's own history, at the window's right edge.
fn history_nav(s: &AppState, pal: &'static Pal) -> El {
    let (back, forward) = s
        .tabs
        .active_tab()
        .map(|tab| (tab.cursor > 0, tab.cursor + 1 < tab.entries.len()))
        .unwrap_or((false, false));
    let button = |key: &str, label: &str, glyph, enabled: bool, forward: bool| {
        let color = if enabled { pal.text_muted } else { pal.text_faint.alpha(0.5) };
        let mut b = widgets::icon_button(
            pal,
            label,
            icons::ic(glyph, 16.0, color),
            move |s: &mut AppState, tx| {
                s.go_history(forward, tx);
            },
        )
        .key(key.to_owned())
        .no_window_drag();
        if !enabled {
            b = b
                .disabled(true)
                .hover_fill(Color::TRANSPARENT)
                .press_fill(Color::TRANSPARENT)
                .cursor(Cursor::Default);
        }
        b
    };
    row()
        .key("history-nav")
        .h(TAB_H)
        .pl(8.0)
        .gap(2.0)
        .center_y()
        .child(button("history-back", "Back (⌘[)", &icons::ARROW_LEFT, back, false))
        .child(button("history-forward", "Forward (⌘])", &icons::ARROW_RIGHT, forward, true))
}

#[allow(clippy::too_many_arguments)]
fn tab(
    _s: &AppState,
    index: usize,
    title: String,
    icon: Option<El>,
    active: bool,
    separator: bool,
    width: f32,
    pal: &'static Pal,
) -> El {
    let mut close = row()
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
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.tabs.close(index);
            s.restore_active_scroll(tx);
            s.open_current_page(tx);
            s.persist_tabs();
            tx.instant();
        })
        .child(icons::ic(&icons::X, 12.0, pal.text_faint));
    if !active {
        close = close
            .pin(None, Some((TAB_H - 18.0) / 2.0), Some(6.0), None)
            .fill(pal.hover);
    }

    let mut tab = row()
        .key(format!("tab-{index}"))
        .w(width)
        .role("tab")
        .label(title.clone())
        .h(TAB_H)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .hover_group()
        .fill(if active {
            pal.active
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if active { pal.active } else { pal.hover })
        // The active tab carries the page panel's hairline border; inactive tabs keep a
        // transparent one so nothing shifts when switching.
        .border(1.0, if active { pal.border } else { Color::TRANSPARENT })
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .focusable(true)
        .press_on_return()
        .focus_selected(active)
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(Cursor::Pointer)
        .on_press_tx(move |s: &mut AppState, tx| {
            if s.tabs.active != index {
                s.tabs.activate(index);
                s.restore_active_scroll(tx);
                s.open_current_page(tx);
                tx.instant();
            }
        });
    if separator {
        tab = tab.child(
            row()
                .key(format!("tab-separator-{index}"))
                .absolute(-TAB_GAP / 2.0 - 0.5, (TAB_H - 14.0) / 2.0)
                .size(1.0, 14.0)
                .fill(pal.border)
                .group_opacity(1.0, 0.0)
                .a11y_hidden(),
        );
    }
    tab.children(icon.map(|icon| row().size(16.0, 16.0).center().child(icon)))
        .child(tab_title_label(&title, active, pal))
        .child(close)
}

fn tab_title_label(title: &str, active: bool, pal: &'static Pal) -> El {
    let font = if active { T::CHROME_MEDIUM } else { T::CHROME };
    let color = if active { pal.text } else { pal.text_muted };
    if active {
        return text(title)
            .font(font)
            .color(color)
            .truncate()
            .grow(1.0)
            .shrink()
            .min_w(0.0);
    }
    let label = text(title)
        .font(font)
        .color(color)
        .grow(1.0)
        .shrink()
        .a11y_hidden();
    let rest = label.clone().truncate().group_opacity(1.0, 0.0);
    let hovered = row()
        .key("hovered-title")
        .pin(Some(0.0), Some(0.0), Some(24.0), Some(0.0))
        .clip_fade_linear(0.0, 0.0, 16.0, 0.0)
        .group_opacity(0.0, 1.0)
        .child(label.truncate_fade_width(0.0));
    row()
        .key("title")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(rest)
        .child(hovered)
}

/// Content widths while they fit, proportional shrinkage above the minimum, then scrolling.
fn tab_widths(preferred: &[f32], available: f32) -> (Vec<f32>, bool) {
    if preferred.is_empty() {
        return (Vec::new(), false);
    }
    let gaps = (preferred.len() - 1) as f32 * TAB_GAP;
    let min_total = preferred.len() as f32 * TAB_MIN_W + gaps;
    if available + 0.5 < min_total {
        return (vec![TAB_MIN_W; preferred.len()], true);
    }
    let preferred_total = preferred.iter().sum::<f32>() + gaps;
    if preferred_total <= available {
        return (preferred.to_vec(), false);
    }
    let preferred_extra = preferred_total - min_total;
    let scale = ((available - min_total) / preferred_extra).clamp(0.0, 1.0);
    (
        preferred
            .iter()
            .map(|width| TAB_MIN_W + (width - TAB_MIN_W) * scale)
            .collect(),
        false,
    )
}

/// The tab's page icon, only when one was chosen (no default glyph).
fn tab_icon(s: &AppState, index: usize, pal: &'static Pal) -> Option<El> {
    let entry = s.tabs.tabs.get(index).and_then(|tab| tab.current())?;
    let icon = page_icon(s, &entry.location)?;
    Some(crate::icon_view::page(s, Some(&icon), entry.location.page_id(), pal, 16.0))
}

pub fn page_icon(s: &AppState, location: &Location) -> Option<String> {
    s.records
        .get("block", location.page_id())
        .and_then(|record| record.value["format"]["page_icon"].as_str())
        .map(str::to_owned)
}

pub fn tab_title(s: &AppState, index: usize) -> String {
    let Some(tab) = s.tabs.tabs.get(index) else {
        return "New tab".into();
    };
    let Some(entry) = tab.current() else {
        return "New tab".into();
    };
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
    let title = if title.is_empty() { s.records.display_title(entry.location.page_id()) } else { title };
    if title.is_empty() {
        if entry.location.is_db() {
            "Database".into()
        } else {
            "New page".into()
        }
    } else {
        title
    }
}
