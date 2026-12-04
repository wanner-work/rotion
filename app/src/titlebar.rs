//! The unified 36 pt titlebar: native traffic-light inset, compact navigation
//! controls and quiet pill tabs on the window's base layer.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cursor, Cx, El, row, text};

pub const TITLEBAR_H: f32 = 36.0;
/// The traffic lights' distance from the window's top edge.
/// The titlebar's 6 pt top padding + 30 pt row centres on 21 pt = 14 + 14 / 2, the lights' centre.
pub const CHROME_INSET: f32 = 14.0;
/// The traffic lights' (and so the sidebar icons') distance from the window's left edge;
/// larger than the top inset for more horizontal air, as in opencode.
pub const LIGHTS_X: f32 = 18.0;
const TAB_H: f32 = 30.0;
const TAB_MIN_W: f32 = 120.0;
const TAB_W: f32 = 200.0;
const TAB_GAP: f32 = 6.0;
const NEW_TAB_GAP: f32 = TAB_GAP;
const NEW_TAB_W: f32 = 28.0;
/// Pinned tabs show only their icon.
const PINNED_W: f32 = 36.0;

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
    // Pinned tabs keep their fixed icon width and come first.
    let pinned = if all_closed { 0 } else { s.tabs.pinned_count() };
    let pinned_total = pinned as f32 * (PINNED_W + TAB_GAP);
    let preferred = vec![TAB_W; count - pinned];
    let (unpinned_widths, scrolling) = tab_widths(&preferred, (available - pinned_total).max(0.0));
    let widths: Vec<f32> = std::iter::repeat_n(PINNED_W, pinned).chain(unpinned_widths).collect();
    let drop_at = drop_slot(s);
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
        let drop = if drop_at == Some(index) {
            Some(false)
        } else if drop_at == Some(count) && index + 1 == count {
            Some(true)
        } else {
            None
        };
        list = list.child(tab(
            s,
            index,
            title,
            icon,
            active,
            separator,
            widths[index],
            drop,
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
    // toggle (36 pt wide) is centred on the sidebar's right icon column (the workspace
    // switcher's chevron, the rows' "…" button): gutter + sidebar pad + the switcher's 7 pt
    // right padding + half the 14 pt chevron before the panel.
    let switcher_chevron_center = gutter + crate::sidebar::SIDEBAR_PAD + 7.0 + 14.0 / 2.0;
    let zone_pr = if s.sidebar_hidden { 8.0 } else { switcher_chevron_center - 36.0 / 2.0 };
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
    s: &AppState,
    index: usize,
    title: String,
    icon: Option<El>,
    active: bool,
    separator: bool,
    width: f32,
    // A drop indicator while a tab is dragged: `Some(false)` before this tab, `Some(true)` after.
    drop: Option<bool>,
    pal: &'static Pal,
) -> El {
    let pinned = s.tabs.tabs.get(index).is_some_and(|tab| tab.pinned);
    let dragged = s.tab_drag.as_ref().is_some_and(|drag| drag.source == index && drag.moved);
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
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| close_tab(s, index, tx))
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
        .px(if pinned { 0.0 } else { 10.0 })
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
        .cursor(if s.tab_drag.as_ref().is_some_and(|drag| drag.moved) { Cursor::Grabbing } else { Cursor::Pointer })
        .opacity(if dragged { 0.4 } else { 1.0 })
        .drag_threshold(5.0)
        .on_drag(move |s: &mut AppState, event, tx| drag_tab(s, index, event, tx))
        .on_secondary_press(move |s: &mut AppState, _press: rune::PointerPress, tx| {
            s.row_menu = None;
            s.workspace_menu = false;
            s.tab_menu = Some(index);
            tx.instant();
        })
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
    if let Some(after) = drop {
        let x = if after { width + TAB_GAP / 2.0 - 1.0 } else { -TAB_GAP / 2.0 - 1.0 };
        tab = tab.child(
            row()
                .key(format!("tab-drop-{index}"))
                .absolute(x, (TAB_H - 18.0) / 2.0)
                .size(2.0, 18.0)
                .radius(1.0)
                .fill(pal.accent)
                .inert()
                .a11y_hidden(),
        );
    }
    if pinned {
        // Icon only: the page's icon (or a neutral page/database glyph), the title as tooltip.
        let icon = icon.unwrap_or_else(|| {
            let database = s.tabs.tabs[index].current().is_some_and(|entry| entry.location.is_db());
            let glyph = if database { &icons::DATABASE } else { &icons::FILE_TEXT };
            icons::ic(glyph, 15.0, if active { pal.text } else { pal.text_muted })
        });
        return tab
            .help(title)
            .child(row().grow(1.0).h(TAB_H).center().child(row().size(16.0, 16.0).center().child(icon)));
    }
    tab.children(icon.map(|icon| row().size(16.0, 16.0).center().child(icon)))
        .child(tab_title_label(&title, active, pal))
        .child(close)
}

/// Closes tab `index` (close button, context menu, ⌘W) and shows the newly active one.
pub fn close_tab(s: &mut AppState, index: usize, tx: &mut rune::Tx) {
    s.tab_menu = None;
    s.tab_drag = None;
    s.tabs.close(index);
    s.restore_active_scroll(tx);
    s.open_current_page(tx);
    s.persist_tabs();
    tx.instant();
}

/// A tab dragged along the strip; it lands before slot `target` on release.
#[derive(Clone, Debug)]
pub struct TabDrag {
    pub source: usize,
    pub target: Option<usize>,
    /// Past the drag threshold (a plain click never dims the tab).
    pub moved: bool,
}

/// The slot the drop indicator shows, only when dropping there would move the tab.
fn drop_slot(s: &AppState) -> Option<usize> {
    let drag = s.tab_drag.as_ref()?;
    let target = drag.target?;
    (drag.moved && target != drag.source && target != drag.source + 1).then_some(target)
}

                s.persist_tabs();
fn drag_tab(s: &mut AppState, index: usize, event: &mut rune::Drag, tx: &mut rune::Tx) {
    if event.cancelled() {
        s.tab_drag = None;
        tx.instant();
        return;
    }
    match event.phase {
        rune::Phase::Down => {
            s.tab_menu = None;
            s.tab_drag = Some(TabDrag { source: index, target: None, moved: false });
        }
        rune::Phase::Move => {
            if let Some(drag) = &mut s.tab_drag {
                drag.moved = true;
            }
            pick_slot(event.window_point(), false, tx);
            tx.instant();
        }
        rune::Phase::Up => {
            if s.tab_drag.as_ref().is_some_and(|drag| drag.moved) {
                pick_slot(event.window_point(), true, tx);
            } else {
                s.tab_drag = None;
            }
        }
    }
}

/// Finds the slot under the pointer: before the hovered tab on its left half, after it on
/// its right half, kept within the dragged tab's group (pinned or not).
fn pick_slot(point: [f32; 2], release: bool, tx: &mut rune::Tx) {
    tx.elements_at_in("tab-list", point[0], point[1], move |s: &mut AppState, picked, tx| {
        let Some(mut drag) = s.tab_drag.clone() else { return };
        let hit = (0..s.tabs.tabs.len()).find_map(|index| {
            let key = format!("tab-{index}");
            picked.iter().find(|p| p.key() == Some(key.as_str())).map(|p| (index, p.rect()))
        });
        if let Some((index, rect)) = hit {
            let slot = if point[0] < rect[0] + rect[2] / 2.0 { index } else { index + 1 };
            let group = s.tabs.group_range(drag.source);
            drag.target = Some(slot.clamp(group.start, group.end));
        }
        if release {
            s.tab_drag = None;
            if let Some(target) = drag.target
                && s.tabs.move_tab(drag.source, target)
            {
                s.persist_tabs();
            }
        } else {
            s.tab_drag = Some(drag);
        }
        tx.instant();
    });
/// ⌘⇧T: reopens the most recently closed tab and shows it.
pub fn reopen_closed_tab(s: &mut AppState, tx: &mut rune::Tx) {
    s.tab_menu = None;
    s.tab_drag = None;
    if !s.tabs.reopen_closed() {
        return;
    }
    s.restore_active_scroll(tx);
    s.open_current_page(tx);
    s.persist_tabs();
    tx.instant();
}

}

/// A tab's context menu: pin or unpin, close.
pub fn tab_menu(s: &AppState, index: usize, pal: &'static Pal) -> El {
    use crate::sidebar::{menu_row, menu_separator};
    let tab = &s.tabs.tabs[index];
    let pinned = tab.pinned;
    let has_page = tab.current().is_some();
    widgets::popover(pal)
        .key("tab-menu")
        .w(208.0)
        .children(has_page.then(|| {
            menu_row(
                pal,
                "menuitem",
                icons::ic(if pinned { &icons::PIN_OFF } else { &icons::PIN }, 15.0, pal.text_muted),
                if pinned { "Unpin tab" } else { "Pin tab" },
                false,
                false,
            )
            .key("menu-pin-tab")
            .cursor(Cursor::Pointer)
            .on_press_tx(move |s: &mut AppState, tx| {
                s.tab_menu = None;
                s.tabs.set_pinned(index, !pinned);
                s.persist_tabs();
                tx.instant();
            })
        }))
        .children(has_page.then(|| menu_separator(pal)))
        .child(
            menu_row(pal, "menuitem", icons::ic(&icons::X, 15.0, pal.text_muted), "Close tab", false, false)
                .key("menu-close-tab")
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| close_tab(s, index, tx)),
        )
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
