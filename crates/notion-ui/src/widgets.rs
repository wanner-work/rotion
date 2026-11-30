//! Stateless chrome. The host owns focus, menus and their selection; no widget performs I/O.
use crate::{Pal, TextStyles as T};
use rune::{Color, Cursor, El, Key, TextEdit, Tx, col, row, text, text_input};
use std::rc::Rc;

/// Compact target with keyboard focus ring and press feedback. The glyph may be an SVG or text.
pub fn icon_button<S: 'static>(
    p: &Pal,
    label: &str,
    glyph: El,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .size(24.0, 24.0)
        .center()
        .radius(5.0)
        .hover_fill(p.hover)
        .press_fill(p.active)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, p.accent)
        .cursor(Cursor::Pointer)
        .on_press_tx(press)
        .child(glyph)
}

pub fn kbd(p: &Pal, shortcut: &str) -> El {
    row()
        .px(4.0)
        .h(18.0)
        .center()
        .radius(4.0)
        .border(1.0, p.border)
        .child(text(shortcut).font(T::CHROME_SMALL).color(p.text_muted))
}

pub fn pill(p: &Pal, label: &str, name: &str) -> El {
    let colors = p.color_pair(name);
    let bg = if colors.background.a == 0.0 {
        p.hover
    } else {
        colors.background
    };
    row()
        .h(20.0)
        .px(7.0)
        .center_y()
        .w_fit()
        .radius(5.0)
        .fill(bg)
        .child(
            text(label)
                .font(T::CHROME_SMALL)
                .color(colors.text)
                .truncate(),
        )
}

/// A single-line input; bind the state accessor with `.on_edit(...)` at the call site.
pub fn input(p: &Pal, edit: &TextEdit, placeholder: &str) -> El {
    text_input(edit, T::CHROME)
        .single_line()
        .align_y(rune::Align::Center)
        .h(32.0)
        .px(9.0)
        .color(p.text)
        .caret(p.caret, p.text_selection)
        .placeholder(placeholder, p.text_faint)
        .label(placeholder)
        .radius(6.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .focus_border(p.accent)
}

pub fn toast(p: &Pal, message: &str, action: Option<El>) -> El {
    row()
        .role("status")
        .h(36.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .w_fit()
        .fill(p.surface)
        .border(1.0, p.border)
        .radius(8.0)
        .shadow(3.0, 12.0, p.shadow)
        .child(text(message).font(T::CHROME).color(p.text).truncate())
        .children(action)
}

pub fn tab_item<S: 'static>(
    p: &Pal,
    title: &str,
    selected: bool,
    open: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .h(30.0)
        .px(11.0)
        .center_y()
        .radius(6.0)
        .fill(if selected {
            p.surface
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                p.border
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { p.surface } else { p.hover })
        .role("tab")
        .label(title)
        .focusable(true)
        .press_on_return()
        .focus_selected(selected)
        .focus_ring(1.5, 0.0, p.accent)
        .on_press_tx(open)
        .child(
            text(title)
                .font(T::CHROME_MEDIUM)
                .color(if selected { p.text } else { p.text_muted })
                .truncate(),
        )
}

pub struct SidebarRow<'a> {
    pub title: &'a str,
    pub depth: usize,
    pub selected: bool,
    pub icon: El,
    /// Supply a button from `disclosure`; a leaf reserves the same 18 pt.
    pub chevron: Option<El>,
    /// Mounted once, revealed by Rune on group hover or keyboard focus.
    pub actions: Option<El>,
}

pub fn disclosure<S: 'static>(
    p: &Pal,
    expanded: bool,
    toggle: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let label = if expanded { "Collapse" } else { "Expand" };
    let arrow = if expanded { "▾" } else { "▸" };
    icon_button(
        p,
        label,
        text(arrow).font(T::CHROME_SMALL).color(p.text_muted),
        toggle,
    )
    .size(18.0, 22.0)
    .expanded(expanded)
}

pub fn sidebar_row<S: 'static>(
    p: &Pal,
    item: SidebarRow<'_>,
    open: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .h(30.0)
        .w_full()
        .pl(4.0 + item.depth as f32 * 14.0)
        .pr(4.0)
        .center_y()
        .gap(3.0)
        .radius(6.0)
        .hover_group()
        .fill(if item.selected {
            p.active
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if item.selected { p.active } else { p.hover })
        .child(item.chevron.unwrap_or_else(|| row().w(18.0)))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .center_y()
                .gap(7.0)
                .role("button")
                .label(item.title)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, 0.0, p.accent)
                .on_press_tx(open)
                .child(item.icon)
                .child(
                    text(item.title)
                        .font(T::CHROME)
                        .color(if item.selected { p.text } else { p.text_muted })
                        .truncate(),
                ),
        )
        .children(item.actions.map(|actions| actions.group_opacity(0.0, 1.0)))
}

/// Menu data uses stable ids so reordered search results keep the correct pointer target.
pub struct MenuItem<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub icon: Option<El>,
    pub hint: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Highlight(usize),
    Choose(usize),
    Dismiss,
}

/// Share between an anchored menu and an editor/search field that keeps keyboard focus.
pub fn menu_key(key: &Key, highlighted: usize, len: usize) -> Option<MenuAction> {
    if *key == Key::Escape {
        return Some(MenuAction::Dismiss);
    }
    let last = len.checked_sub(1)?;
    let at = highlighted.min(last);
    match key {
        Key::Down => Some(MenuAction::Highlight(if at == last { 0 } else { at + 1 })),
        Key::Up => Some(MenuAction::Highlight(if at == 0 { last } else { at - 1 })),
        Key::Home => Some(MenuAction::Highlight(0)),
        Key::End => Some(MenuAction::Highlight(last)),
        Key::Enter | Key::Tab => Some(MenuAction::Choose(at)),
        _ => None,
    }
}

pub fn popover(p: &Pal) -> El {
    col()
        .padding(5.0)
        .radius(9.0)
        .fill(p.surface)
        .border(1.0, p.border)
        .shadow(5.0, 20.0, p.shadow)
}

/// Menu contents; place inside `popover`. The caller supplies the active index and handles
/// actions. When the menu owns focus it handles keys directly; otherwise forward `menu_key`
/// from the document or search field. The caller may add a scroll viewport and result limit.
pub fn menu_list<S: 'static>(
    p: &Pal,
    items: Vec<MenuItem<'_>>,
    highlighted: usize,
    act: impl Fn(&mut S, MenuAction, &mut Tx) + 'static,
) -> El {
    let len = items.len();
    let act = Rc::new(act);
    let keys = act.clone();
    let mut menu = col().role("menu").focusable(true).no_focus_ring().on_key(
        move |state: &mut S, event, tx| {
            if let Some(action) = menu_key(&event.key, highlighted, len) {
                keys(state, action, tx);
                true
            } else {
                false
            }
        },
    );
    if len == 0 {
        return menu.child(
            text("No results")
                .padding(8.0)
                .font(T::CHROME)
                .color(p.text_muted),
        );
    }
    for (index, item) in items.into_iter().enumerate() {
        let choose = act.clone();
        let active = index == highlighted.min(len - 1);
        menu = menu.child(
            row()
                .key(item.id)
                .role("menuitem")
                .label(item.title)
                .h(32.0)
                .px(8.0)
                .center_y()
                .gap(8.0)
                .radius(5.0)
                .fill(if active { p.active } else { Color::TRANSPARENT })
                .hover_fill(p.hover)
                .press_fill(p.active)
                .on_press_tx(move |s, tx| choose(s, MenuAction::Choose(index), tx))
                .children(item.icon)
                .child(
                    text(item.title)
                        .font(T::CHROME)
                        .color(p.text)
                        .truncate()
                        .grow(1.0),
                )
                .children(
                    item.hint
                        .map(|hint| text(hint).font(T::CHROME_SMALL).color(p.text_muted)),
                ),
        );
    }
    menu
}
