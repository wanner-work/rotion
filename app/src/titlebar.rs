//! The unified 36 pt titlebar: native traffic-light inset, compact navigation
//! controls and quiet pill tabs on the window's base layer.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cursor, Cx, El, row, text};

pub const TITLEBAR_H: f32 = 36.0;
const TAB_H: f32 = 30.0;
const TAB_MIN_W: f32 = 120.0;
const TAB_MAX_W: f32 = 220.0;
const TAB_W: f32 = 200.0;
const TAB_GAP: f32 = 6.0;
const NEW_TAB_GAP: f32 = TAB_GAP;
// Horizontal padding, the 16 pt icon and the icon-to-title gap. Active tabs reserve
// another gap and 18 pt for their inline close button; inactive tabs overlay it on hover.
const TAB_CHROME_W: f32 = 20.0 + 16.0 + 6.0;
const ACTIVE_CLOSE_W: f32 = 6.0 + 18.0;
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

    let count = s.tabs.tabs.len();
    let available = cx
        .layout_size("tab-strip")
        .map(|[w, _]| (w - NEW_TAB_GAP - NEW_TAB_W).max(0.0))
        .unwrap_or(f32::INFINITY);
    let mut preferred = Vec::with_capacity(count);
    let mut measurements = Vec::with_capacity(count);
    for index in 0..count {
        let active = index == s.tabs.active;
        let title = tab_title(s, index);
        let key = format!("tab-title-measure-{index}");
        let title_w = cx.layout_size(&key).map(|[w, _]| w).unwrap_or(0.0);
        let close_w = if active { ACTIVE_CLOSE_W } else { 0.0 };
        // Every tab has the same width, independent of its title and of being active,
        // so switching tabs never resizes anything; tabs only shrink together for space.
        let _ = (title_w, close_w);
        preferred.push(TAB_W);
        measurements.push(
            text(title)
                .key(key)
                .font(if active { T::CHROME_MEDIUM } else { T::CHROME })
                .color(pal.text)
                .absolute(0.0, -100.0)
                .opacity(0.0)
                .a11y_hidden(),
        );
    }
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
        .child(new_tab);

    // With the sidebar shown, the left zone (traffic lights + toggle + search) is as
    // wide as the sidebar column, so the first tab starts exactly at the page panel's
    // left edge. With the sidebar hidden, tabs follow the icons directly.
    let gutter = notion_ui::style::SHELL_GUTTER;
    let panel_left = gutter + crate::sidebar::SIDEBAR_W + gutter;
    // Icons sit right-aligned in the zone, next to the tabs.
    let mut zone = row()
        .key("titlebar-zone")
        .h(TAB_H)
        .pl(leading)
        .pr(8.0)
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
        .children(measurements)
}

#[allow(clippy::too_many_arguments)]
fn tab(
    _s: &AppState,
    index: usize,
    title: String,
    icon: El,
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
        .on_press_tx(move |s: &mut AppState, tx| {
            s.tabs.close(index);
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
    tab.child(row().size(16.0, 16.0).center().child(icon))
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

fn tab_icon(s: &AppState, index: usize, pal: &'static Pal) -> El {
    let Some(entry) = s.tabs.tabs.get(index).and_then(|tab| tab.current()) else {
        return icons::ic(&icons::FILE_TEXT, 14.0, pal.text_faint);
    };
    if let Some(icon) = page_icon(s, &entry.location) {
        return crate::icon_view::page(s, Some(&icon), entry.location.page_id(), pal, 16.0);
    }
    let glyph = if entry.location.is_db() {
        &icons::TABLE
    } else {
        &icons::FILE_TEXT
    };
    icons::ic(glyph, 14.0, pal.text_muted)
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
            "Untitled".into()
        }
    } else {
        title
    }
}
