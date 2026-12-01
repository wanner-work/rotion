//! Quick Find presented as OpenCode's floating command palette: a quiet
//! search field, 32 pt results, hairlines and a keyboard-hint footer.

use crate::quick_find::{FindHit, QuickFind};
use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::style::HOVER_FADE;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, Icon, Key, KeyEvent, ScrollSpec, Tx, col, row, text};

const WIDTH: f32 = 600.0;

pub fn overlay(s: &AppState, pal: &'static Pal) -> El {
    let scrim = col()
        .key("qf-scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::BLACK.alpha(if pal.dark { 0.46 } else { 0.18 }));
    let dialog = dialog(s, pal).modal_tx(true, |s: &mut AppState, tx| {
        s.quick_find.close();
        tx.instant();
    });
    col()
        .key("quick-find-overlay")
        .w_full()
        .h_full()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(scrim)
        .child(row().key("qf-slot").w_full().pt(68.0).center().child(dialog))
}

fn dialog(s: &AppState, pal: &'static Pal) -> El {
    let field = rune::text_input(&s.quick_find.query, T::CHROME_LARGE)
        .key("quick-find-input")
        .label("Search pages")
        .single_line()
        .align_y(rune::Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(46.0)
        .color(pal.text)
        .placeholder("Search pages…", pal.text_faint)
        .caret(pal.caret, pal.text_selection)
        .on_edit(|s: &mut AppState| &mut s.quick_find.query)
        .on_input_change(|s: &mut AppState, tx| {
            s.quick_find_changed();
            tx.request_poll();
        })
        .on_input_key(quick_find_key);

    let search = row()
        .key("qf-search")
        .w_full()
        .h(48.0)
        .pl(14.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .child(icons::ic(&icons::SEARCH, 16.0, pal.text_faint))
        .child(field)
        .children(s.quick_find.remote.is_pending().then(|| crate::loading::spinner(14.0, pal.text_faint).key("quick-find-loading")));

    let mut list = col().w_full().gap(2.0).padding(6.0);
    if s.quick_find.hits.is_empty() {
        list = list.child(
            row().w_full().h(40.0).px(10.0).center_y().child(
                text(if s.quick_find.remote.is_pending() { "Searching…" } else if s.quick_find.query.text.is_empty() { "No recent pages" } else { "No results" })
                    .font(T::CHROME)
                    .color(pal.text_faint),
            ),
        );
    }
    for (index, hit) in s.quick_find.hits.iter().enumerate() {
        list = list.child(find_row(s, hit, index, index == s.quick_find.selected, pal));
    }

    let footer = row()
        .key("qf-footer")
        .w_full()
        .h(36.0)
        .px(12.0)
        .gap(7.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], pal.border)
        .child(kbd_keys(pal, &[&icons::ARROW_UP, &icons::ARROW_DOWN]))
        .child(text("Navigate").font(T::CHROME_SMALL).color(pal.text_faint))
        .child(row().w(5.0))
        .child(kbd_keys(pal, &[&icons::CORNER_DOWN_LEFT]))
        .child(text(if s.quick_find.new_tab { "Open in new tab" } else { "Open" }).font(T::CHROME_SMALL).color(pal.text_faint))
        .child(row().grow(1.0))
        .child(kbd_keys(pal, &[&icons::COMMAND, &icons::CORNER_DOWN_LEFT]))
        .child(text("New tab").font(T::CHROME_SMALL).color(pal.text_faint));

    widgets::floating(
        pal,
        col()
            .key("quick-find")
            .w(WIDTH)
            .radius(12.0)
            .clip_soft(0.0)
            .child(search)
            .child(row().key("qf-search-rule").w_full().h(1.0).fill(pal.border))
            .child(
                col()
                    .key("qf-list")
                    .w_full()
                    .max_h(330.0)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(list),
            )
            .child(footer),
    )
    .motion(rune::Spring::new(0.22, 0.0))
}

fn find_row(s: &AppState, hit: &FindHit, index: usize, selected: bool, pal: &'static Pal) -> El {
    let page_id = hit.page_id.clone();
    let title = hit.title.clone();
    let breadcrumb = hit.breadcrumb.clone().unwrap_or_default();
    let new_tab = s.quick_find.new_tab;
    row()
        .key(format!("qf-{}", hit.page_id))
        .role("option")
        .label(title.clone())
        .w_full()
        .h(32.0)
        .px(9.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(if selected { pal.active } else { Color::TRANSPARENT })
        .hover_fill(if selected { pal.active } else { pal.hover })
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .focus_selected(selected)
        .on_hover_change(move |s: &mut AppState, hovered, _| {
            if hovered {
                s.quick_find.selected = index;
            }
        })
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Page(page_id.clone()), new_tab, tx);
            s.quick_find.close();
        })
        .child(match &hit.icon {
            Some(icon) => crate::icon_view::page(s, Some(icon), &hit.page_id, pal, 18.0),
            None => icons::ic(&icons::FILE_TEXT, 16.0, pal.text_muted),
        })
        .child(
            hit_title(hit, selected, pal)
                .font(T::CHROME)
                .color(if selected { pal.text } else { pal.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children((!breadcrumb.is_empty()).then(|| {
            text(breadcrumb)
                .font(T::CHROME_SMALL)
                .color(pal.text_faint)
                .truncate()
                .max_w(190.0)
                .w_fit()
        }))
}

fn hit_title(hit: &FindHit, selected: bool, pal: &Pal) -> El {
    if hit.ranges.is_empty() {
        return text(hit.title.clone());
    }
    let spans: Vec<rune::Span> = hit
        .ranges
        .iter()
        .map(|&(start, end)| {
            let mut span = rune::Span::new(start, end);
            span.weight = Some(600.0);
            span.color = Some(if selected { pal.text } else { pal.accent });
            span
        })
        .collect();
    rune::rich(hit.title.clone(), spans)
}

fn kbd_keys(pal: &'static Pal, keys: &[&'static Icon]) -> El {
    row()
        .px(4.0)
        .h(18.0)
        .min_w(20.0)
        .gap(1.0)
        .center()
        .radius(4.0)
        .border(1.0, pal.border)
        .children(keys.iter().map(|key| icons::ic(key, 11.0, pal.text_faint)))
}

pub fn quick_find_key(s: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    match (&event.key, event.mods) {
        (Key::Escape, _) => {
            s.quick_find.close();
            tx.instant();
            true
        }
        (Key::Down, _) => {
            let moved = s.quick_find.move_selection(1);
            if moved { tx.instant(); }
            moved
        }
        (Key::Up, _) => {
            let moved = s.quick_find.move_selection(-1);
            if moved { tx.instant(); }
            moved
        }
        (Key::Enter, mods) => {
            let new_tab = s.quick_find.new_tab || mods.cmd;
            if let Some(hit) = s.quick_find.selected_hit().cloned() {
                s.open_location(QuickFind::open_location(&hit), new_tab, tx);
                s.quick_find.close();
            } else if let Some(hit) = s.quick_find.hits.first().cloned() {
                s.open_location(QuickFind::open_location(&hit), new_tab, tx);
                s.quick_find.close();
            }
            true
        }
        _ => false,
    }
}
