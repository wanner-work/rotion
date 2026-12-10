//! The unified 36 pt titlebar: native traffic-light inset, compact navigation
//! controls and quiet pill tabs on the window's base layer.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Anim, Beat, Color, Cursor, Cx, Easing, El, Sequence, row, text};

pub const TITLEBAR_H: f32 = 36.0;
/// The traffic lights' distance from the window's top edge.
/// The titlebar's 6 pt top padding + 30 pt row centres on 21 pt = 14 + 14 / 2, the lights' centre.
pub const CHROME_INSET: f32 = 14.0;
/// The traffic lights' (and so the sidebar icons') distance from the window's left edge;
/// larger than the top inset for more horizontal air, as in opencode.
pub const LIGHTS_X: f32 = 18.0;
const TAB_H: f32 = 30.0;
/// The tab close button's distance to the tab's top, bottom and right edge.
const CLOSE_INSET: f32 = 4.0;
/// OpenCode's tab close slot (`tab-close`): a 20 pt square, 4 pt in from the tab's end.
const CLOSE_SLOT: f32 = 20.0;
/// OpenCode's tab pill corners (`rounded-[6px]`).
const TAB_RADIUS: f32 = 6.0;
const TAB_MIN_W: f32 = 120.0;
const TAB_W: f32 = 200.0;
const TAB_GAP: f32 = 6.0;
const NEW_TAB_GAP: f32 = TAB_GAP;
const NEW_TAB_W: f32 = 28.0;
/// Pinned tabs show only their icon.
const PINNED_W: f32 = 36.0;

/// The sidebar toggle's glyph shows the sidebar's state: a window outline with a divider
/// one third in, its left panel filled while the sidebar is shown. The panel fills and
/// empties from the left edge on the sidebar's own spring, so it moves with the sidebar.
fn sidebar_glyph(shown: bool, pal: &'static Pal) -> El {
    const SIZE: f32 = 14.0;
    const STROKE: f32 = 1.5;
    const RADIUS: f32 = 3.0;
    const PANEL: f32 = 3.5;
    let color = pal.text_muted;
    let panel = row()
        .key("sidebar-toggle-panel")
        .w(if shown { PANEL } else { 0.0 })
        .h_full()
        .fill(color)
        .corners([RADIUS - STROKE, 0.0, 0.0, RADIUS - STROKE])
        .motion(crate::SIDEBAR_SPRING);
    row()
        .size(SIZE, SIZE)
        .padding(STROKE)
        .radius(RADIUS)
        .border(STROKE, color)
        .child(row().w(PANEL).h_full().child(panel))
        .child(row().w(STROKE).h_full().fill(color))
}

pub fn titlebar_view(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let lights = cx.titlebar_inset();
    let leading = (lights + 12.0).max(14.0);
    let toggle = widgets::icon_button(
        pal,
        if s.sidebar_hidden {
            "Show sidebar (⌘S)"
        } else {
            "Hide sidebar (⌘S)"
        },
        sidebar_glyph(!s.sidebar_hidden, pal),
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
    let mut widths: Vec<f32> = std::iter::repeat_n(PINNED_W, pinned).chain(unpinned_widths).collect();
    // A tab dragged away (torn out, or over another window's strip) leaves at once: the others
    // close the gap while the drag goes on, as in a browser.
    let away = s.tab_drag.as_ref().filter(|drag| drag.away && drag.source < count).map(|drag| drag.source);
    if let Some(away) = away {
        let rest = count - pinned - usize::from(away >= pinned);
        let (rest_widths, _) = tab_widths(&vec![TAB_W; rest], (available - pinned_total).max(0.0));
        let mut rest_widths = rest_widths.into_iter();
        for (index, width) in widths.iter_mut().enumerate().skip(pinned) {
            if index != away {
                *width = rest_widths.next().unwrap_or(*width);
            }
        }
        widths[away] = 0.0;
    }
    // Where each tab sits in the list (for the drags of this and the other windows).
    let mut lefts = Vec::with_capacity(count);
    let mut x = 0.0;
    for (index, width) in widths.iter().enumerate() {
        lefts.push(x);
        if Some(index) != away {
            x += width + TAB_GAP;
        }
    }
    let list_x = cx.layout_size("titlebar-zone").map(|[w, _]| w).unwrap_or(0.0);
    *s.tab_geo.borrow_mut() = TabGeo { list_x, lefts: lefts.clone(), widths: widths.clone(), pinned };
    let shifts = tab_shifts(s, &lefts, &widths);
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
        let dragging = s.tab_drag.as_ref().filter(|drag| drag.source == index && drag.moved && !drag.away);
        // Keyed by the tab, not its place: a reordered tab slides from where it was.
        let id = s.tabs.tabs[index].id;
        let mut slot = row()
            .key(format!("tab-slot-{id}"))
            .h(TAB_H)
            .center_y()
            .motion(TAB_SPRING)
            .child(tab(s, index, title, icon, active, widths[index], pal));
        if let Some(drag) = dragging {
            // Stuck to the pointer, above its neighbours.
            // Opaque, so the tabs it passes don't show through.
            slot = slot.offset(drag.offset, 0.0).offset_motion(rune::Anim::INSTANT).raise().fill(pal.sidebar_bg).radius(8.0);
        } else if Some(index) == away {
            slot = slot.w(0.0).ml(-TAB_GAP).opacity(0.0);
        } else if shifts[index] != 0.0 {
            slot = slot.offset(shifts[index], 0.0);
        }
        list = list.child(slot);
    }
    // A tab dragged in another window hovers this strip: it shows here, under the pointer.
    if let Some(incoming) = &s.incoming {
        list = list.child(
            row()
                .key("tab-incoming")
                .absolute(incoming.x, 0.0)
                .motion(rune::Spring::NONE)
                .raise()
                .inert()
                .fill(pal.sidebar_bg)
                .radius(8.0)
                .child(ghost_tab(s, &incoming.location, incoming.width, pal)),
        );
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
    if s.role.is_second() {
        // The reduced window: its tabs with "+", history, and at the far end the way back
        // into the main window.
        let zone = row().key("titlebar-zone").h(TAB_H).pl(leading).center_y();
        return row()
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
            .child(history_nav(s, pal))
            .child(row().key("main-window-divider").w(1.0).h(16.0).ml(8.0).mr(6.0).fill(pal.border))
            .child(main_window_button(pal));
    }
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

/// The second window's way back: the main window's own outline (a window with its sidebar)
/// and its name. A click moves this window's tabs back into the main window and closes it.
fn main_window_button(pal: &'static Pal) -> El {
    row()
        .key("main-window")
        .h(28.0)
        .pl(8.0)
        .pr(10.0)
        .gap(7.0)
        .center_y()
        .radius(7.0)
        .hover_fill(pal.hover)
        .press_fill(pal.active)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .role("button")
        .label("Back to main window")
        .help("Move these tabs back to the main window and close this one")
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.42))
        .cursor(Cursor::Pointer)
        .no_window_drag()
        .on_press_tx(crate::windows::back_to_main)
        .child(sidebar_glyph(true, pal))
        .child(text("Main window").font(T::CHROME).color(pal.text_muted))
}

const UPDATE_H: f32 = 26.0;
const UPDATE_RADIUS: f32 = 7.0;
/// The shine's band width and its travel across the button (clipped by it).
const SHINE_W: f32 = 56.0;
const SHINE_TRAVEL: f32 = 140.0;
/// A light sweeps across the button, then rests: noticeable, never busy.
static UPDATE_SHINE: [Beat; 3] = [
    Beat::new(0.0).translate(-SHINE_W, 0.0),
    Beat::new(0.9).translate(SHINE_TRAVEL, 0.0).easing(Easing::EASE_IN_OUT),
    Beat::new(4.2).translate(SHINE_TRAVEL, 0.0),
];
/// The arrow hops up in its badge once per period, in step with the shine.
static UPDATE_HOP: [Beat; 5] = [
    Beat::new(0.0),
    Beat::new(0.18).translate(0.0, -2.5).easing(Easing::EASE_OUT),
    Beat::new(0.42).translate(0.0, 0.5).easing(Easing::EASE_IN_OUT),
    Beat::new(0.6).easing(Easing::EASE_OUT),
    Beat::new(4.2),
];

/// A solid button at the titlebar's right edge once a newer release is known, inverting with the
/// theme (white on dark, near-black on light): a soft neutral glow, a hairline rim, an arrow badge that hops and a light that sweeps
/// across it every few seconds. Just "Update"; the tooltip names the version and says what a click does
/// (restart into the staged build, or open the release page when this bundle can't replace itself).
fn update_button(s: &AppState, pal: &'static Pal) -> Option<El> {
    use crate::updater::Status;
    let (version, help, glyph) = match &s.updater.status {
        Status::Ready { version } => (version.clone(), format!("Rotion {version} is ready. Click to restart and update."), &icons::ARROW_UP),
        Status::Blocked { version, why } => (version.clone(), format!("Rotion {version} is available. {why}"), &icons::ARROW_UP_RIGHT),
        _ => return None,
    };
    // The login screen's primary button, solid: no gradient.
    let brand = crate::session::Brand::new(pal.dark);
    let (fill, ink) = (brand.accent, brand.on_accent);
    // The sweep, hover light and glow in the button's own contrast: a grey shine and a soft
    // shadow on the white (dark theme) button, a white shine and grey shadow on the black one.
    let (sheen, sheen_a, lift_a) = if pal.dark { (Color::BLACK, 0.10, 0.0) } else { (Color::WHITE, 0.26, 0.10) };
    let right = std::f32::consts::FRAC_PI_2;
    let badge = row()
        .key("update-badge")
        .size(16.0, 18.0)
        .center()
        .child(
            row()
                .key("update-arrow")
                .sequence(Sequence::new(&UPDATE_HOP).repeating())
                .child(icons::ic(glyph, 14.0, ink)),
        );
    let shine = row()
        .key("update-shine")
        .absolute(0.0, 0.0)
        .size(SHINE_W, UPDATE_H)
        .linear_gradient(right, [
            (0.0, sheen.alpha(0.0)),
            (0.5, sheen.alpha(sheen_a)),
            (1.0, sheen.alpha(0.0)),
        ])
        .sequence(Sequence::new(&UPDATE_SHINE).repeating())
        .inert()
        .a11y_hidden();
    // Hovering lifts the whole button a little brighter.
    let lift = row()
        .key("update-lift")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::WHITE.alpha(lift_a))
        .group_opacity(0.0, 1.0)
        .opacity_motion(HOVER_FADE)
        .inert()
        .a11y_hidden();
    Some(
        row()
            .key("update-button")
            .h(UPDATE_H)
            .pl(8.0)
            .pr(10.0)
            .ml(8.0)
            .gap(5.0)
            .center_y()
            .radius(UPDATE_RADIUS)
            .fill(fill)
            .hover_fill(brand.accent_hover)
            .hover_motion(HOVER_FADE, HOVER_FADE)
            .border_gradient(
                1.0,
                if pal.dark { Color::WHITE.alpha(0.0) } else { Color::WHITE.alpha(0.16) },
                if pal.dark { Color::BLACK.alpha(0.10) } else { Color::WHITE.alpha(0.0) },
            )
            .shadow(3.0, 12.0, if pal.dark { Color::WHITE.alpha(0.12) } else { Color::BLACK.alpha(0.18) })
            .shadow(1.0, 2.0, Color::BLACK.alpha(if pal.dark { 0.30 } else { 0.12 }))
            .hover_group()
            .press_scale(0.95)
            .role("button")
            .label(format!("Update to {version}"))
            .help(help)
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 2.0, pal.accent.alpha(0.45))
            .cursor(Cursor::Pointer)
            .no_window_drag()
            .on_press_tx(|s: &mut AppState, tx| match s.updater.status.clone() {
                crate::updater::Status::Ready { .. } => crate::updater::restart_to_update(s, tx),
                crate::updater::Status::Blocked { version, .. } => crate::updater::open_release_page(&version),
                _ => {}
            })
            // Shine and hover light in their own clipped layer, so the glow outside stays.
            .child(
                row()
                    .key("update-fx")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .clip_rounded(UPDATE_RADIUS)
                    .inert()
                    .a11y_hidden()
                    .child(lift)
                    .child(shine),
            )
            .child(badge)
            .child(text("Update").font(T::CHROME_MEDIUM).color(ink)),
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
    width: f32,
    pal: &'static Pal,
) -> El {
    let pinned = s.tabs.tabs.get(index).is_some_and(|tab| tab.pinned);
    let dragged = s.tab_drag.as_ref().is_some_and(|drag| drag.source == index && drag.moved);
    // Keyed by the tab, not its place: after a reorder each element keeps its own tab, so no
    // fill or close button fades over from the tab that held the slot before.
    let id = s.tabs.tabs[index].id;
    // As OpenCode's: a ghost button that shows only under the pointer, active tab too, at once
    // as the web's `:hover` does; hover and press wash it like any ghost button.
    let close = row()
        .key(format!("tab-close-{id}"))
        .size(CLOSE_SLOT, CLOSE_SLOT)
        .pin(None, Some((TAB_H - CLOSE_SLOT) / 2.0), Some(CLOSE_INSET), None)
        .center()
        .radius(4.0)
        .hover_fill(pal.hover)
        .press_fill(pal.active)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .group_opacity(0.0, 1.0)
        .role("button")
        .label("Close tab")
        .help("Close tab (⌘W)")
        .focusable(true)
        .press_on_return()
        .no_focus_ring()
        .cursor(Cursor::Pointer)
        .no_window_drag()
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| close_tab(s, index, tx))
        .child(icons::ic(&icons::X, 14.0, pal.text_faint));

    let mut tab = row()
        .key(tab_key(id))
        .w(width)
        .role("tab")
        .label(title.clone())
        .h(TAB_H)
        .pl(if pinned { 0.0 } else { 10.0 })
        // The close button sits as far from the right edge as from the top and bottom.
        .pr(if pinned { 0.0 } else { CLOSE_INSET })
        .gap(6.0)
        .center_y()
        .radius(TAB_RADIUS)
        .hover_group()
        // OpenCode's pill: the pressed overlay when active, the hover wash under the pointer
        // (instant, as the web's `:hover`), no border.
        .fill(if active { pal.active } else { Color::TRANSPARENT })
        .hover_fill(if active { pal.active } else { pal.hover })
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focusable(true)
        .press_on_return()
        .focus_selected(active)
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .cursor(if s.tab_drag.as_ref().is_some_and(|drag| drag.moved) { Cursor::Grabbing } else { Cursor::Pointer })
        .drag_threshold(5.0)
        .on_drag(move |s: &mut AppState, event, tx| drag_tab(s, index, event, tx))
        .on_secondary_press(move |s: &mut AppState, _press: rune::PointerPress, tx| {
            s.row_menu = None;
            s.workspace_menu = false;
            s.tab_menu = Some(index);
            tx.instant();
        })
        .on_middle_press(move |s: &mut AppState, tx| close_tab(s, index, tx))
        .on_press_tx(move |s: &mut AppState, tx| {
            if s.tabs.active != index {
                crate::activity::log(format!("Switched to tab {}", index + 1));
                s.tabs.activate(index);
                s.restore_active_scroll(tx);
                s.open_current_page(tx);
                s.persist_tabs();
                tx.instant();
            }
        });
    if dragged {
        // Lifted off the strip while it follows the pointer.
        tab = tab.fill(if active { pal.active } else { pal.hover }).shadow(2.0, 10.0, Color::BLACK.alpha(if pal.dark { 0.4 } else { 0.12 }));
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

/// The tab element's key (by tab id, not index).
pub fn tab_key(id: u64) -> String {
    format!("tab-{id}")
}

/// Closes tab `index` (close button, context menu, ⌘W) and shows the newly active one.
pub fn close_tab(s: &mut AppState, index: usize, tx: &mut rune::Tx) {
    crate::activity::log("Closed tab");
    s.tab_menu = None;
    s.tab_drag = None;
    s.tabs.close(index);
    // The second window closes with its last tab.
    if s.role.is_second() && s.tabs.tabs.iter().all(|tab| tab.current().is_none()) {
        tx.close_window();
        tx.instant();
        return;
    }
    s.restore_active_scroll(tx);
    s.open_current_page(tx);
    s.persist_tabs();
    tx.instant();
}

/// ⌘⇧T: reopens the most recently closed tab and shows it.
pub fn reopen_closed_tab(s: &mut AppState, tx: &mut rune::Tx) {
    crate::activity::log("Reopened closed tab");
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

/// A tab dragged along the strip: it follows the pointer, the others make room, and it lands
/// at `target` (its index once moved) on release.
#[derive(Clone, Debug)]
pub struct TabDrag {
    pub source: usize,
    pub target: Option<usize>,
    /// Past the drag threshold (a plain click never moves the tab).
    pub moved: bool,
    /// The pointer at the press, in window points, and its distance from the tab's left edge:
    /// a window carried along keeps the pointer on the same spot.
    pub grab: [f32; 2],
    pub grab_in_tab: f32,
    /// How far the tab is drawn from its place (it sticks to the pointer).
    pub offset: f32,
    /// Torn out, or over another window's strip: it has left this strip.
    pub away: bool,
    /// Detached into a window, over another window's strip, ... (see windows.rs).
    pub win: crate::windows::WindowDrag,
}

/// The tab strip's last layout, for the drags: the list's left edge in the window, each tab's
/// left edge in the list and width, and how many tabs are pinned.
#[derive(Clone, Debug, Default)]
pub struct TabGeo {
    pub list_x: f32,
    pub lefts: Vec<f32>,
    pub widths: Vec<f32>,
    pub pinned: usize,
}

/// A tab from another window hovering this strip: where it is drawn and where it would land.
#[derive(Clone, Debug)]
pub struct Incoming {
    pub location: Location,
    /// Its left edge in the list.
    pub x: f32,
    pub width: f32,
    pub slot: usize,
}

/// The springs tabs make room and settle on.
const TAB_SPRING: rune::Spring = rune::Spring::new(0.22, 0.0);

/// How far each tab is pushed aside: by the dragged tab passing it, or by a tab from another
/// window hovering the strip.
fn tab_shifts(s: &AppState, lefts: &[f32], widths: &[f32]) -> Vec<f32> {
    let mut shifts = vec![0.0; lefts.len()];
    if let Some(drag) = s.tab_drag.as_ref().filter(|drag| drag.moved && !drag.away)
        && let Some(target) = drag.target
        && drag.source < lefts.len()
    {
        let room = widths[drag.source] + TAB_GAP;
        for (index, shift) in shifts.iter_mut().enumerate() {
            if drag.source < index && index <= target {
                *shift = -room;
            } else if target <= index && index < drag.source {
                *shift = room;
            }
        }
    }
    if let Some(incoming) = &s.incoming {
        for shift in shifts.iter_mut().skip(incoming.slot) {
            *shift += incoming.width + TAB_GAP;
        }
    }
    shifts
}

fn drag_tab(s: &mut AppState, index: usize, event: &mut rune::Drag, tx: &mut rune::Tx) {
    if event.cancelled() {
        crate::windows::drag_cancelled(s);
        s.tab_drag = None;
        return;
    }
    match event.phase {
        rune::Phase::Down => {
            s.tab_menu = None;
            s.tab_drag = Some(TabDrag {
                source: index,
                target: None,
                moved: false,
                grab: event.window_point(),
                grab_in_tab: event.start_x,
                offset: 0.0,
                away: false,
                win: Default::default(),
            });
            // As in a browser, the pressed tab is selected at once.
            if s.tabs.active != index {
                crate::activity::log(format!("Switched to tab {}", index + 1));
                s.tabs.activate(index);
                s.restore_active_scroll(tx);
                s.open_current_page(tx);
                s.persist_tabs();
                // Switching tabs never animates.
                tx.instant();
            }
        }
        rune::Phase::Move => {
            if let Some(drag) = &mut s.tab_drag {
                drag.moved = true;
            }
            // Out of the strip, onto another window's: the windows handle it.
            if !crate::windows::drag_moved(s, event, tx) {
                follow_pointer(s, event.dx);
            }
            // The others slide aside on their spring; the dragged tab follows the pointer.
            tx.animated();
        }
        rune::Phase::Up => {
            if !s.tab_drag.as_ref().is_some_and(|drag| drag.moved) {
                s.tab_drag = None;
            } else if !crate::windows::drag_released(s, event, tx) {
                let drag = s.tab_drag.take();
                if let Some(drag) = drag
                    && let Some(target) = drag.target
                {
                    // `move_tab` takes the slot before which it lands.
                    let to = if target > drag.source { target + 1 } else { target };
                    if s.tabs.move_tab(drag.source, to) {
                        s.persist_tabs();
                    }
                }
                // The dropped tab slides into its place.
                tx.animated();
            }
        }
    }
}

/// The dragged tab follows the pointer along its group (pinned tabs among the pinned ones);
/// its index once dropped is where its middle has passed the others' middles.
fn follow_pointer(s: &mut AppState, dx: f32) {
    let geo = s.tab_geo.borrow().clone();
    let Some(mut drag) = s.tab_drag.clone() else { return };
    let source = drag.source;
    if source >= geo.lefts.len() {
        return;
    }
    let group = s.tabs.group_range(source);
    let group = group.start..group.end.min(geo.lefts.len());
    let (left, width) = (geo.lefts[source], geo.widths[source]);
    let min = geo.lefts.get(group.start).copied().unwrap_or(left) - left;
    let max = group.end.checked_sub(1).map(|last| geo.lefts[last] + geo.widths[last]).unwrap_or(left + width) - (left + width);
    drag.offset = dx.clamp(min.min(0.0), max.max(0.0));
    let middle = left + drag.offset + width / 2.0;
    // Passing a neighbour's middle swaps with it (at the group's ends the middles meet).
    let before = group
        .clone()
        .filter(|&index| {
            let other = geo.lefts[index] + geo.widths[index] / 2.0;
            (index < source && other < middle) || (index > source && other <= middle)
        })
        .count();
    drag.target = Some(group.start + before);
    s.tab_drag = Some(drag);
}

/// A tab drawn for another window's dragged tab (no handlers: the drag belongs to that window).
fn ghost_tab(s: &AppState, location: &Location, width: f32, pal: &'static Pal) -> El {
    let icon = page_icon(s, location).map(|icon| crate::icon_view::page(s, Some(&icon), location.page_id(), pal, 16.0));
    row()
        .w(width)
        .h(TAB_H)
        .pl(10.0)
        .pr(CLOSE_INSET)
        .gap(6.0)
        .center_y()
        .radius(TAB_RADIUS)
        .fill(pal.active)
        .shadow(2.0, 10.0, Color::BLACK.alpha(if pal.dark { 0.4 } else { 0.12 }))
        .children(icon.map(|icon| row().size(16.0, 16.0).center().child(icon)))
        .child(tab_title_label(&location_title(s, location), true, pal))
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
                crate::activity::log(if pinned { "Unpinned tab" } else { "Pinned tab" });
                s.tabs.set_pinned(index, !pinned);
                s.persist_tabs();
                tx.instant();
            })
        }))
        .children((has_page && (!s.role.is_second() || s.tabs.tabs.iter().filter(|tab| tab.current().is_some()).count() > 1)).then(|| {
            menu_row(pal, "menuitem", icons::ic(&icons::ARROW_UP_RIGHT, 15.0, pal.text_muted), "Move to new window", false, false)
                .key("menu-move-tab-new")
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| crate::windows::move_tab_to_new(s, index, tx))
        }))
        .children((has_page && s.role.is_second()).then(|| {
            menu_row(pal, "menuitem", icons::ic(&icons::ARROW_LEFT, 15.0, pal.text_muted), "Move to main window", false, false)
                .key("menu-move-tab-main")
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| crate::windows::move_tab(s, index, tx))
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
    // OpenCode's `text-[13px] font-medium` in every state: base ink when active, faint otherwise.
    let font = T::CHROME_MEDIUM;
    let color = if active { pal.text } else { pal.text_faint };
    if active {
        // Clear of the close slot, which the pointer may show over it, fading at its end.
        return row()
            .key("title")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .mr(CLOSE_SLOT)
            .clip_fade_linear(0.0, 0.0, 16.0, 0.0)
            .child(text(title).font(font).color(color).truncate_fade_width(0.0));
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
        .pin(Some(0.0), Some(0.0), Some(CLOSE_SLOT), Some(0.0))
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
    match s.tabs.tabs.get(index).and_then(|tab| tab.current()) {
        Some(entry) => location_title(s, &entry.location),
        None => "New tab".into(),
    }
}

/// The title a tab showing `location` carries.
pub fn location_title(s: &AppState, location: &Location) -> String {
    let entry = crate::tabs::Entry { database_origin: None, location: location.clone(), scroll_y: 0.0 };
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
