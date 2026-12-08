//! Find on page (⌘F): a find bar over the page's top right corner, as in a browser. The
//! editor finds and paints the matches (closed toggles included); the bar holds the query.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, row, text};

const INPUT: &str = "page-find-input";

#[derive(Default)]
pub struct PageFind {
    /// The page the bar is open on; `None` while it is closed.
    pub page: Option<String>,
    /// Kept after closing: ⌘F brings the last query back, selected.
    pub query: TextEdit,
    pub case_sensitive: bool,
}

/// The page of the active tab, when it is a page (databases have no find bar).
fn active_page(s: &AppState) -> Option<String> {
    match &s.tabs.active_tab()?.current()?.location {
        Location::Page(id) => Some(id.clone()),
        Location::Db(_) => None,
    }
}

/// Whether the bar shows on the active tab.
pub fn is_open(s: &AppState) -> bool {
    s.page_find.page.is_some() && s.page_find.page == active_page(s)
}

/// ⌘F: opens the bar (or focuses it) with the query selected; text selected in one block
/// becomes the query.
pub fn open(s: &mut AppState, tx: &mut Tx) {
    crate::activity::log("Opened find in page (⌘F)");
    let Some(page) = active_page(s) else { return };
    // Only one page shows matches: a bar left open in another tab goes away.
    for tab in s.tabs.tabs.iter_mut() {
        if tab.editor.page_id() != page && tab.editor.find_active() {
            tab.editor.end_find(&s.records, false);
        }
    }
    let selected = s.tabs.active_tab().and_then(|tab| tab.editor.selected_text(&s.records));
    let was_open = is_open(s);
    if let Some(selected) = selected.filter(|_| !was_open) {
        s.page_find.query.replace_text(selected);
    }
    s.page_find.page = Some(page);
    let len = s.page_find.query.text.len();
    s.page_find.query.set_selection(0, len);
    search(s, tx);
    tx.focus_when_shown(INPUT, false);
    tx.instant();
}

/// The query or its case setting changed: finds again and shows the current match.
pub fn search(s: &mut AppState, tx: &mut Tx) {
    let query = s.page_find.query.text.clone();
    let case_sensitive = s.page_find.case_sensitive;
    let Some(tab) = s.tabs.active_tab_mut() else { return };
    tab.editor.find(&s.records, &query, case_sensitive);
    reveal(s, tx);
}

/// ⌘G / ⇧⌘G, ↩ / ⇧↩: the next or previous match (opens the bar with the last query when
/// it is closed).
pub fn step(s: &mut AppState, forward: bool, tx: &mut Tx) {
    if !is_open(s) {
        open(s, tx);
        return;
    }
    let Some(tab) = s.tabs.active_tab_mut() else { return };
    tab.editor.find_step(&s.records, forward);
    reveal(s, tx);
    tx.instant();
}

/// Scrolls to the current match, opening the toggles it is hidden in.
fn reveal(s: &mut AppState, tx: &mut Tx) {
    let Some(tab) = s.tabs.active_tab_mut() else { return };
    let open = tab.editor.find_reveal(&s.records, &s.toggles_open, tx);
    for id in open {
        s.set_toggle(&id, true);
    }
}

/// Closes the bar; with `select` the current match becomes the page's selection and the
/// page takes the keyboard back (Escape), as in a browser.
pub fn close(s: &mut AppState, select: bool, tx: &mut Tx) {
    s.page_find.page = None;
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.end_find(&s.records, select);
        tx.focus(tab.editor.focus_key(), false);
    }
    tx.instant();
}

fn input_key(s: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    match (&event.key, event.mods) {
        (Key::Escape, _) => close(s, true, tx),
        (Key::Enter, mods) => step(s, !mods.shift, tx),
        (Key::Down, _) => step(s, true, tx),
        (Key::Up, _) => step(s, false, tx),
        _ if event.is_command('g') => step(s, !event.mods.shift, tx),
        _ => return false,
    }
    true
}

/// The find bar, while it is open on the active page.
pub fn bar(s: &AppState, pal: &'static Pal) -> Option<El> {
    if !is_open(s) {
        return None;
    }
    let status = s.tabs.active_tab()?.editor.find_status(&s.records);
    let has_query = !s.page_find.query.text.is_empty();
    let none = has_query && status.total == 0;
    let count = match status.current {
        _ if !has_query => String::new(),
        _ if none => "No results".to_owned(),
        Some(i) => format!("{} of {}", i + 1, status.total),
        None => format!("{}", status.total),
    };
    let field = rune::text_input(&s.page_find.query, T::CHROME)
        .key(INPUT)
        .label("Find in page")
        .single_line()
        .align_y(rune::Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(30.0)
        .color(pal.text)
        .placeholder("Find in page", pal.text_faint)
        .caret(pal.caret, pal.text_selection)
        .on_edit(|s: &mut AppState| &mut s.page_find.query)
        .on_input_change(|s: &mut AppState, tx| {
            search(s, tx);
            tx.instant();
        })
        .on_input_key(input_key);
    let button = |label: &str, icon: &'static rune::Icon, enabled: bool, press: fn(&mut AppState, &mut Tx)| {
        widgets::icon_button(pal, label, icons::ic(icon, 15.0, if enabled { pal.text_muted } else { pal.text_faint.alpha(0.5) }), move |s: &mut AppState, tx| {
            press(s, tx);
            if s.page_find.page.is_some() {
                tx.focus(INPUT, false);
            }
        })
        .size(26.0, 26.0)
    };
    let case = s.page_find.case_sensitive;
    let case_button = row()
        .key("page-find-case")
        .size(26.0, 26.0)
        .center()
        .radius(6.0)
        .fill(if case { pal.active } else { Color::TRANSPARENT })
        .hover_fill(if case { pal.active } else { pal.hover })
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .role("checkbox")
        .label("Match case")
        .help("Match case")
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(|s: &mut AppState, tx| {
            s.page_find.case_sensitive = !s.page_find.case_sensitive;
            search(s, tx);
            tx.focus(INPUT, false);
            tx.instant();
        })
        .child(text("Aa").font(T::CHROME_MEDIUM).color(if case { pal.text } else { pal.text_faint }));
    let found = status.total > 0;
    Some(
        widgets::floating(
            pal,
            row()
                .key("page-find")
                .w(372.0)
                .h(40.0)
                .pl(12.0)
                .pr(6.0)
                .gap(2.0)
                .center_y()
                .radius(10.0),
        )
        .child(icons::ic(&icons::SEARCH, 14.0, pal.text_faint))
        .child(row().w(6.0))
        .child(field)
        .child(
            text(count)
                .key("page-find-count")
                .font(T::CHROME_SMALL)
                .color(if none { pal.danger } else { pal.text_faint })
                .w_fit()
                .px(6.0),
        )
        .child(case_button)
        .child(row().w(1.0).h(18.0).mx(3.0).fill(pal.border))
        .child(button("Previous match  ⇧↩", &icons::CHEVRON_UP, found, |s, tx| step(s, false, tx)).key("page-find-previous"))
        .child(button("Next match  ↩", &icons::CHEVRON_DOWN, found, |s, tx| step(s, true, tx)).key("page-find-next"))
        .child(button("Close  esc", &icons::X, true, |s, tx| close(s, false, tx)).key("page-find-close")),
    )
}