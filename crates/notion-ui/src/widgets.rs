//! Stateless chrome. The host owns focus, menus and their selection; no widget performs I/O.
use crate::{Pal, TextStyles as T, icons};
use crate::style::HOVER_FADE;
use rune::{Anim, Color, Curve, Cursor, Easing, El, Key, Shadow, Spring, TextEdit, Tx, col, row, text, text_input};
use std::rc::Rc;

/// Compact target with keyboard focus ring and press feedback. The glyph may be an SVG or text.
pub fn icon_button<S: 'static>(
    p: &Pal,
    label: &str,
    glyph: El,
    press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .size(28.0, 28.0)
        .center()
        .radius(6.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(p.hover)
        .press_fill(p.active)
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, p.accent.alpha(0.42))
        .cursor(Cursor::Pointer)
        .cursor(rune::Cursor::Pointer).on_press_tx(press)
        .child(glyph)
}

/// A macOS-style switch (28×16 pt) for a boolean setting: accent track when on, a
/// white knob that eases across in 0.15 s. Pure display: attach the press handler to the
/// row around it and use `tx.animated()` so the knob slides instead of jumping.
pub const SWITCH_EASE: Anim = Anim::new(Curve::tween(0.15, Easing::EASE));
pub fn switch(p: &Pal, on: bool) -> El {
    row()
        .size(28.0, 16.0)
        .padding(2.0)
        .radius(8.0)
        .fill(if on { p.accent } else { p.border_strong })
        .motion(Spring::new(0.16, 0.0))
        .child(
            row()
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(Color::WHITE)
                .box_shadow(Shadow {
                    y: 1.0,
                    blur: 2.0,
                    spread: 0.0,
                    color: Color::BLACK.alpha(if p.dark { 0.35 } else { 0.18 }),
                    ..Shadow::default()
                })
                .offset(if on { 12.0 } else { 0.0 }, 0.0)
                .offset_motion(SWITCH_EASE),
        )
}

pub fn kbd(p: &Pal, shortcut: &str) -> El {
    row()
        .px(4.0)
        .h(18.0)
        .min_w(20.0)
        .center()
        .radius(4.0)
        .border(1.0, p.border)
        .child(text(shortcut).font(T::CHROME_SMALL).color(p.text_faint))
}

/// OpenCode's floating elevation: two soft drops around a hairline-edged surface.
pub fn floating(p: &Pal, body: El) -> El {
    body.fill(p.surface)
        .border(1.0, p.border)
        .box_shadow(Shadow { y: 8.0, blur: 16.0, color: p.shadow, ..Shadow::default() })
        .box_shadow(Shadow { y: 4.0, blur: 8.0, color: p.shadow.alpha(p.shadow.a * 0.65), ..Shadow::default() })
}

/// Notion's checkbox glyph: a filled blue square with a white check when checked, a quiet
/// outlined square when not. Used by database cells, cards, property lists and to-dos.
pub fn checkbox(p: &Pal, checked: bool, size: f32) -> El {
    let radius = (size * 0.19).round();
    if checked {
        row()
            .size(size, size)
            .radius(radius)
            .fill(p.accent)
            .center()
            .child(icons::ic(&icons::CHECK, (size * 0.75).round(), Color::WHITE))
    } else {
        row()
            .size(size, size)
            .radius(radius)
            .border(1.25, p.text_muted.alpha(0.7))
    }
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
        .h(36.0)
        .px(11.0)
        .color(p.text)
        .caret(p.caret, p.text_selection)
        .placeholder(placeholder, p.text_faint)
        .label(placeholder)
        .radius(8.0)
        .fill(p.bg)
        .border(1.0, p.border_strong)
        .focus_border(p.accent.alpha(0.68))
        .focus_ring(2.0, 1.0, p.accent.alpha(0.16))
}

pub fn toast(p: &Pal, message: &str, action: Option<El>) -> El {
    floating(
        p,
        row()
            .role("status")
            .h(40.0)
            .px(12.0)
            .gap(10.0)
            .center_y()
            .w_fit()
            .radius(10.0),
    )
    .child(icons::ic(&icons::INFO, 16.0, p.text_muted))
    .child(text(message).font(T::CHROME).color(p.text).truncate().grow(1.0).shrink().min_w(0.0))
    .children(action)
}

pub fn tab_item<S: 'static>(
    p: &Pal,
    title: &str,
    selected: bool,
    open: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    row()
        .w_fit()
        .min_w(120.0)
        .max_w(220.0)
        .shrink()
        .h(30.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .fill(if selected { p.active } else { Color::TRANSPARENT })
        .hover_fill(if selected { p.active } else { p.hover })
        .hover_motion(HOVER_FADE, HOVER_FADE)
        .role("tab")
        .label(title)
        .focusable(true)
        .press_on_return()
        .focus_selected(selected)
        .focus_ring(1.0, 1.0, p.accent.alpha(0.42))
        .cursor(rune::Cursor::Pointer).on_press_tx(open)
        .child(icons::ic(&icons::FILE_TEXT, 14.0, if selected { p.text_muted } else { p.text_faint }))
        .child(
            text(title)
                .font(T::CHROME_MEDIUM)
                .color(if selected { p.text } else { p.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

pub struct SidebarRow<'a> {
    pub title: &'a str,
    /// Show a placeholder until the row record has arrived.
    pub title_loading: bool,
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
    let arrow = if expanded { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT };
    icon_button(p, label, icons::ic(arrow, 13.0, p.text_muted), toggle)
        .size(18.0, 22.0)
        .group_opacity(if expanded { 1.0 } else { 0.0 }, 1.0)
        .opacity_motion(HOVER_FADE)
        .expanded(expanded)
}

pub fn sidebar_row<S: 'static>(
    p: &Pal,
    item: SidebarRow<'_>,
    open: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    sidebar_row_with_title_surface(p, item, open, |surface| surface)
}

/// Customize the title's input surface without stealing presses from the
/// disclosure or action buttons (e.g. sidebar pointer drag handlers).
pub fn sidebar_row_with_title_surface<S: 'static>(
    p: &Pal,
    item: SidebarRow<'_>,
    open: impl Fn(&mut S, &mut Tx) + 'static,
    surface: impl FnOnce(El) -> El,
) -> El {
    row()
        .h(crate::style::SIDEBAR_ROW_H)
        .w_full()
        .pl(2.0 + item.depth as f32 * 14.0)
        .pr(4.0)
        .center_y()
        .gap(2.0)
        .radius(6.0)
        .hover_group()
        .fill(if item.selected {
            p.active
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if item.selected { p.active } else { p.hover })
        .hover_motion(HOVER_FADE, HOVER_FADE)
        // Notion style: no separate chevron column. The disclosure arrow replaces the
        // page icon while the row is hovered (only when the row has children). Section
        // labels are inset to this icon column (see app sidebar `section_header`).
        .child({
            let slot = row().size(22.0, 24.0).center();
            match item.chevron {
                Some(chevron) => slot
                    .child(row().size(22.0, 24.0).center().group_opacity(1.0, 0.0).child(item.icon))
                    .child(row().absolute(0.0, 0.0).size(22.0, 24.0).center().group_opacity(0.0, 1.0).child(chevron)),
                None => slot.child(item.icon),
            }
        })
        .child(surface(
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
                .focus_ring(1.0, 1.0, p.accent.alpha(0.42))
                .cursor(rune::Cursor::Pointer).on_press_tx(open)
                .child(
                    if item.title_loading {
                        rune::el().key("title-skeleton").size(90.0, 9.0).radius(4.0).fill(p.active)
                            .looping(rune::LoopSpec::opacity(1.45, 0.0, 0.48, 1.0))
                    } else {
                        text(item.title)
                            .font(T::CHROME)
                            .color(if item.selected { p.text } else { p.text_muted })
                            .truncate().shrink().min_w(0.0)
                    },
                ),
        ))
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
    floating(
        p,
        col()
            .padding(6.0)
            .radius(crate::style::POPOVER_RADIUS),
    )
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
                .radius(6.0)
                .fill(if active { p.active } else { Color::TRANSPARENT })
                .hover_fill(p.hover)
                .hover_motion(HOVER_FADE, HOVER_FADE)
                .press_fill(p.active)
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s, tx| choose(s, MenuAction::Choose(index), tx))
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
