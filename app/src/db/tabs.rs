//! The view tabs above a database (Notion's view switcher): one tab per view that fits,
//! a "N more…" tab with a menu of every view when the strip is full, and the New button
//! beside it.

use crate::state::AppState;
use notion_ui::style::HOVER_FADE;
use notion_ui::{EditorMetrics, Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, row, text};

const TAB_ICON: f32 = 14.0;
const TAB_GAP: f32 = 6.0;
const TAB_PL: f32 = 8.0;
const TAB_PR: f32 = 10.0;
/// Tabs keep their icon and name; very long names truncate at this width like Notion.
const TAB_MAX_W: f32 = 196.0;
const TAB_H: f32 = 24.0;
const STRIP_PAD: f32 = 2.0;
const STRIP_GAP: f32 = 2.0;
const STRIP_H: f32 = TAB_H + 2.0 * STRIP_PAD;
const NEW_ROW_GAP: f32 = 8.0;
const NEW_PX: f32 = 10.0;
const NEW_ICON: f32 = 14.0;
const NEW_GAP: f32 = 6.0;
const MENU_W: f32 = 236.0;
const MENU_GAP: f32 = 4.0;
const MENU_MAX_H: f32 = 460.0;

/// Which view tabs the strip shows and how many views the "N more…" tab hides.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TabFit {
    /// View indices shown as tabs, left to right.
    pub visible: Vec<usize>,
    /// Number of views behind the "N more…" tab (0 when every view fits).
    pub hidden: usize,
}

impl TabFit {
    fn shows_more(&self) -> bool {
        self.hidden > 0
    }
}

/// Pick the tabs that fit in `available`: as many from the start as fit, keeping the active
/// view visible by putting it in the last visible slot when it would be cut off, and
/// reserving room for a "N more…" tab when views remain hidden.
pub(crate) fn fit_tabs(
    widths: &[f32],
    active: usize,
    available: f32,
    more_width: impl Fn(usize) -> f32,
) -> TabFit {
    let total = widths.len();
    if total == 0 {
        return TabFit::default();
    }
    let active = active.min(total - 1);
    let strip_width = |visible: &[usize], hidden: usize| -> f32 {
        let children = visible.len() + usize::from(hidden > 0);
        if children == 0 {
            return 0.0;
        }
        let mut width = 2.0 * STRIP_PAD + STRIP_GAP * (children - 1) as f32;
        width += visible.iter().map(|&index| widths[index]).sum::<f32>();
        if hidden > 0 {
            width += more_width(hidden);
        }
        width
    };
    let all: Vec<usize> = (0..total).collect();
    if strip_width(&all, 0) <= available {
        return TabFit { visible: all, hidden: 0 };
    }
    if total == 1 {
        return TabFit { visible: vec![0], hidden: 0 };
    }
    for slots in (1..total).rev() {
        let mut visible: Vec<usize> = (0..slots).collect();
        if active >= slots {
            visible[slots - 1] = active;
        }
        let hidden = total - slots;
        if strip_width(&visible, hidden) <= available {
            return TabFit { visible, hidden };
        }
    }
    // Too narrow even for one tab and the menu: the active view stays reachable.
    TabFit { visible: vec![active], hidden: total - 1 }
}

fn text_width(value: &str, style: rune::TextStyle) -> f32 {
    rune::text::measure(value, &[], style, None).0
}

fn tab_width(title: &str) -> f32 {
    let text_max = TAB_MAX_W - (TAB_ICON + TAB_GAP + TAB_PL + TAB_PR);
    let natural = text_width(title, T::CHROME_MEDIUM).ceil().min(text_max);
    TAB_ICON + TAB_GAP + TAB_PL + TAB_PR + natural
}

fn more_tab_width(hidden: usize) -> f32 {
    let label = format!("{hidden} more…");
    TAB_PL + TAB_PR + text_width(&label, T::CHROME_MEDIUM).ceil()
}

/// Switch a database to the view at `index`: the one code path for tabs and the menu.
pub(crate) fn select_view(s: &mut AppState, block_id: &str, view_id: &str, index: usize, tx: &mut rune::Tx) {
    if let Some(state) = s.db.get_mut(block_id) {
        state.view_index = index;
        state.view_menu = false;
        state.rows.clear();
        state.reset_paging();
    }
    s.remember_db_view(block_id, view_id);
    s.start_db_query(block_id, view_id);
    tx.instant();
}

/// The space the tab strip has left of the New button: the content width of the database
/// (read from the laid-out root so the page panel, margins and inline column all count)
/// minus the New button and its gap when it is shown.
fn available_width(s: &AppState, kp: &str, has_new: bool) -> f32 {
    let root_key = format!("{kp}db-root");
    let side = if kp.is_empty() { EditorMetrics::SIDE_PADDING } else { 0.0 };
    // Before the database root is laid out, an inline database takes its page's text
    // column width (the full editor width on a full-width page); a full-page database
    // takes the standard 708 pt column.
    let fallback_content = if kp.is_empty() {
        EditorMetrics::CONTENT_MAX_WIDTH
    } else {
        let viewport = s.tabs.active_tab().map_or(0.0, |tab| tab.editor.viewport_width());
        s.current_page()
            .map(|page| notion_editor::page_content_width(&s.records, page, viewport))
            .unwrap_or(EditorMetrics::CONTENT_MAX_WIDTH)
    };
    let content = rune::memo::layout_with(&root_key, |rect| rect[2])
        .map(|root_w| (root_w - 2.0 * side).max(0.0))
        .unwrap_or(fallback_content);
    if !has_new {
        return content;
    }
    let new_key = format!("{kp}db-new");
    let fallback_new = 2.0 * NEW_PX
        + NEW_ICON
        + NEW_GAP
        + text_width("New", T::CHROME_MEDIUM).ceil()
        + 1.0;
    let new_w = rune::memo::layout_with(&new_key, |rect| rect[2]).unwrap_or(fallback_new);
    (content - NEW_ROW_GAP - new_w).max(0.0)
}

/// The tab strip for the database `block_id`; `kp` prefixes every element key.
pub fn strip(s: &AppState, block_id: &str, kp: &str, pal: &'static Pal) -> El {
    let state = s.db.get(block_id).cloned().unwrap_or_default();
    let views = super::view_ids(&s.records, block_id);
    let titles: Vec<String> = views.iter().map(|view| super::view_name(&s.records, view)).collect();
    let kinds: Vec<super::ViewKind> = views.iter().map(|view| super::view_kind(&s.records, view)).collect();
    let widths: Vec<f32> = titles.iter().map(|title| tab_width(title)).collect();
    let active_kind = kinds.get(state.view_index).copied().unwrap_or(super::ViewKind::Table);
    let has_new = !s.read_only() && active_kind != super::ViewKind::Dashboard;
    let available = available_width(s, kp, has_new);
    let fit = fit_tabs(&widths, state.view_index, available, more_tab_width);
    let active_index = state.view_index.min(views.len().saturating_sub(1));

    let mut tabs = row()
        .key(format!("{kp}db-tab-strip"))
        // Hug the tabs like before; the wrapper column would stretch it to the New button.
        .w_fit()
        .gap(STRIP_GAP)
        .padding(STRIP_PAD)
        .radius(8.0)
        .fill(pal.hover);
    for &index in &fit.visible {
        let view = views[index].clone();
        let title = titles[index].clone();
        let kind = kinds[index];
        let active = index == active_index;
        let block = block_id.to_owned();
        let text_max = TAB_MAX_W - (TAB_ICON + TAB_GAP + TAB_PL + TAB_PR);
        tabs = tabs.child(
            row()
                .key(format!("{kp}db-view-{index}"))
                .h(TAB_H)
                .pl(TAB_PL)
                .pr(TAB_PR)
                .gap(TAB_GAP)
                .center_y()
                .max_w(TAB_MAX_W)
                .radius(6.0)
                .fill(if active { pal.surface } else { Color::TRANSPARENT })
                .hover_fill(if active { pal.surface } else { pal.hover })
                .hover_motion(HOVER_FADE, HOVER_FADE)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| {
                    select_view(s, &block, &view, index, tx);
                })
                .child(icons::ic(
                    kind.icon(),
                    TAB_ICON,
                    if active { pal.text } else { pal.text_muted },
                ))
                .child(
                    text(title)
                        .font(T::CHROME_MEDIUM)
                        .color(if active { pal.text } else { pal.text_muted })
                        .max_w(text_max)
                        .truncate(),
                ),
        );
    }

    // Where the "N more…" tab sits (its left edge) for placing the menu under it.
    let more_x = STRIP_PAD
        + fit.visible.iter().map(|&index| widths[index] + STRIP_GAP).sum::<f32>();
    let menu_open = state.view_menu;
    if fit.shows_more() {
        let block = block_id.to_owned();
        tabs = tabs.child(
            row()
                .key(format!("{kp}db-view-more"))
                .role("button")
                .label(format!("{} more views", fit.hidden))
                .h(TAB_H)
                .pl(TAB_PL)
                .pr(TAB_PR)
                .center_y()
                .radius(6.0)
                .fill(if menu_open { pal.surface } else { Color::TRANSPARENT })
                .hover_fill(if menu_open { pal.surface } else { pal.hover })
                .hover_motion(HOVER_FADE, HOVER_FADE)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| {
                    if let Some(state) = s.db.get_mut(&block) {
                        state.view_menu = !state.view_menu;
                    }
                    tx.instant();
                })
                .child(
                    text(format!("{} more…", fit.hidden))
                        .font(T::CHROME_MEDIUM)
                        .color(pal.text_muted)
                        .truncate(),
                ),
        );
    }

    let mut wrapper = rune::col()
        .key(format!("{kp}db-tabs"))
        .w_full()
        .child(tabs);

    if menu_open {
        let menu_w = MENU_W.min(available).max(160.0);
        let menu_x = more_x.min((available - menu_w).max(0.0)).max(0.0);
        let block_close = block_id.to_owned();
        let block_key = block_id.to_owned();
        let mut menu = widgets::popover(pal)
            .key(format!("{kp}db-view-menu"))
            .w(menu_w)
            .max_h(MENU_MAX_H)
            .role("menu")
            .label("All views")
            .focusable(true)
            .no_focus_ring()
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .on_key(move |s: &mut AppState, event, tx| {
                if event.key == rune::Key::Escape {
                    if let Some(state) = s.db.get_mut(&block_key) {
                        state.view_menu = false;
                    }
                    tx.instant();
                    true
                } else {
                    false
                }
            })
            .modal_tx(true, move |s: &mut AppState, tx| {
                if let Some(state) = s.db.get_mut(&block_close) {
                    state.view_menu = false;
                }
                tx.instant();
            });
        for (index, view) in views.iter().enumerate() {
            let view = view.clone();
            let title = titles[index].clone();
            let kind = kinds[index];
            let active = index == active_index;
            let block = block_id.to_owned();
            menu = menu.child(
                row()
                    .key(format!("{kp}db-view-menu-{index}"))
                    .role("menuitem")
                    .label(title.clone())
                    .w_full()
                    .h(32.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(6.0)
                    .hover_fill(pal.hover)
                    .hover_motion(HOVER_FADE, HOVER_FADE)
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
                    .cursor(rune::Cursor::Pointer)
                    .on_press_tx(move |s: &mut AppState, tx| {
                        select_view(s, &block, &view, index, tx);
                    })
                    .child(icons::ic(
                        kind.icon(),
                        15.0,
                        if active { pal.text } else { pal.text_muted },
                    ))
                    .child(
                        text(title)
                            .font(T::CHROME)
                            .color(pal.text)
                            .truncate()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    )
                    .children(active.then(|| icons::ic(&icons::CHECK, 14.0, pal.text_muted))),
            );
        }
        wrapper = wrapper.child(
            menu.absolute(menu_x, STRIP_H + MENU_GAP)
                .raise(),
        );
    }
    wrapper
}

#[cfg(test)]
mod tests {
    use super::*;

    fn more_width(hidden: usize) -> f32 {
        40.0 + hidden as f32 * 2.0
    }

    #[test]
    fn all_views_show_when_they_fit() {
        let widths = [80.0, 60.0, 70.0];
        let fit = fit_tabs(&widths, 1, 500.0, more_width);
        assert_eq!(fit, TabFit { visible: vec![0, 1, 2], hidden: 0 });
    }

    #[test]
    fn overflow_shows_prefix_and_more_without_active() {
        let widths = [80.0; 6];
        // 6 tabs need 4 + 6*80 + 5*2 = 494; 3 tabs + more(3)=46 need 4+240+2*2+46=294.
        let fit = fit_tabs(&widths, 1, 300.0, more_width);
        assert_eq!(fit, TabFit { visible: vec![0, 1, 2], hidden: 3 });
    }

    #[test]
    fn hidden_active_replaces_last_visible_tab() {
        let widths = [80.0; 6];
        let fit = fit_tabs(&widths, 5, 300.0, more_width);
        assert_eq!(fit, TabFit { visible: vec![0, 1, 5], hidden: 3 });
        assert!(fit.visible.contains(&5));
    }

    #[test]
    fn hidden_count_changes_more_label_width() {
        let widths = [100.0; 5];
        // Two tabs + more(3) (label 46) fits in 220? 4 + 200 + 4 + 46 = 254 -> no.
        // One tab + more(4) (48): 4 + 100 + 2 + 48 = 154.
        let fit = fit_tabs(&widths, 0, 220.0, more_width);
        assert_eq!(fit.hidden, 4);
        assert_eq!(fit.visible, vec![0]);
    }

    #[test]
    fn active_alone_stays_visible_when_nothing_else_fits() {
        let widths = [100.0; 4];
        let fit = fit_tabs(&widths, 3, 50.0, more_width);
        assert_eq!(fit.visible, vec![3]);
        assert_eq!(fit.hidden, 3);
        let single = fit_tabs(&[900.0], 0, 100.0, more_width);
        assert_eq!(single, TabFit { visible: vec![0], hidden: 0 });
        assert_eq!(fit_tabs(&[], 0, 100.0, more_width), TabFit::default());
    }

    fn runtime() -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        crate::db::views_scene::install(&mut s, "board", false);
        let mut rt = rune::Runtime::new(
            s,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    fn tap(rt: &mut rune::Runtime<AppState>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("visible control {key}"));
        rt.pointer_move(x, y);
        rt.frame(0.1);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
    }

    #[test]
    fn more_menu_lists_all_views_and_switches_them() {
        let mut rt = runtime();
        assert_eq!(rt.state.db["db-pt"].view_index, 0);
        assert!(rt.find("db-view-more").is_some(), "fixture has more views than fit");
        let tab_count = (0..13).filter(|i| rt.find(&format!("db-view-{i}")).is_some()).count();
        assert!(tab_count < 13, "some tabs are hidden: {tab_count}");
        assert!(rt.find("db-view-13").is_none());
        // Tabs never overlap the New button.
        let new_left = rt.presented("db-new").unwrap().0[0];
        for i in 0..13 {
            if let Some((rect, _)) = rt.presented(&format!("db-view-{i}")) {
                assert!(rect[0] + rect[2] <= new_left, "tab {i} stays left of New");
            }
        }
        tap(&mut rt, "db-view-more");
        assert!(rt.state.db["db-pt"].view_menu);
        assert!(rt.find("db-view-menu").is_some());
        for i in 0..13 {
            assert!(rt.find(&format!("db-view-menu-{i}")).is_some(), "menu lists view {i}");
        }
        tap(&mut rt, "db-view-menu-12");
        assert_eq!(rt.state.db["db-pt"].view_index, 12);
        assert!(!rt.state.db["db-pt"].view_menu);
        assert!(rt.find("db-view-menu").is_none());
        // Switching goes through the same path as a tab click: the old rows are cleared for
        // the server answer; once it lands the new view is shown with its tab visible.
        assert!(rt.state.db["db-pt"].rows.is_empty());
        assert!(rt.state.db["db-pt"].groups.is_empty());
        rt.update(|s, tx| {
            s.db.get_mut("db-pt").unwrap().loading = false;
            tx.instant();
        });
        rt.frame(0.1);
        assert!(rt.find("db-view-12").is_some(), "active view is visible after switching");
        let views = crate::db::view_ids(&rt.state.records, "db-pt");
        assert_eq!(views[12], "v-table-grouped");
    }

    #[test]
    fn more_menu_closes_on_escape_and_outside_click() {
        let mut rt = runtime();
        tap(&mut rt, "db-view-more");
        assert!(rt.state.db["db-pt"].view_menu);
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        rt.frame(0.1);
        assert!(!rt.state.db["db-pt"].view_menu);
        assert!(rt.find("db-view-menu").is_none());

        tap(&mut rt, "db-view-more");
        assert!(rt.state.db["db-pt"].view_menu);
        rt.pointer_down(20.0, 500.0);
        rt.pointer_up(20.0, 500.0);
        rt.frame(0.1);
        assert!(!rt.state.db["db-pt"].view_menu);
    }

    #[test]
    fn active_hidden_view_replaces_last_tab() {
        let mut rt = runtime();
        rt.update(|s, _| s.db.get_mut("db-pt").unwrap().view_index = 12);
        rt.frame(0.1);
        assert!(rt.find("db-view-12").is_some(), "active view always shown");
        assert!(rt.find("db-view-more").is_some());
        let new_left = rt.presented("db-new").unwrap().0[0];
        for i in 0..13 {
            if let Some((rect, _)) = rt.presented(&format!("db-view-{i}")) {
                assert!(rect[0] + rect[2] <= new_left, "tab {i} stays left of New");
            }
        }
    }

    #[test]
    fn selected_view_is_remembered_per_block_in_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = runtime();
        rt.update(|s, _| s.store = Some(notion_store::Store::open(dir.path()).unwrap()));
        tap(&mut rt, "db-view-more");
        assert_eq!(rt.state.db_views.get("db-pt"), None);
        tap(&mut rt, "db-view-menu-12");
        assert_eq!(rt.state.db_views.get("db-pt").map(String::as_str), Some("v-table-grouped"));
        let store = rt.state.store.as_ref().unwrap().handle().clone();
        store.flush().unwrap();
        let json = store.kv_get("db_views").unwrap().unwrap();
        let saved: std::collections::BTreeMap<String, String> = serde_json::from_str(&json).unwrap();
        assert_eq!(saved.get("db-pt").map(String::as_str), Some("v-table-grouped"));
        // Reopening the page without cached database state restores the remembered view.
        rt.update(|s, _| s.db.clear());
        assert_eq!(rt.state.preferred_db_view("db-pt"), Some((12, "v-table-grouped".to_owned())));
    }
}
