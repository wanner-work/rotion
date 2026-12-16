//! The page icon above the title, the hover "Add icon" control and Notion's icon picker
//! (Emoji and Link tabs, filter, Random, Remove).
use super::*;
use crate::icon::{self, IconPicker, IconTab};
use notion_ui::icons;

/// Notion's page icon: 78 pt, the emoji drawn at the full box height.
pub(super) const TITLE_ICON: f32 = 78.0;
/// The icon in a page link row.
const LINK_ICON: f32 = 20.0;
/// Space between the page icon and the title (Notion: about 58 pt including leading).
const ICON_TITLE_GAP: f32 = 35.0;
const PICKER_W: f32 = 408.0;
const PICKER_H: f32 = 356.0;
const CELL: f32 = 32.0;
const COLUMNS: usize = 12;

/// The image icon a row draws and its size, when it has one (for the row's version).
pub(super) fn image_size(r: &Row) -> Option<(&str, f32)> {
    let icon = r.icon.as_deref().filter(|i| icon::is_image(i))?;
    match r.kind.as_str() {
        "page_title" => Some((icon, TITLE_ICON)),
        "page" | "link_to_page" | "alias" => Some((icon, LINK_ICON)),
        _ => None,
    }
}

fn emoji_text(icon: &str, size: f32) -> El {
    text(icon.to_owned()).font(rune::TextStyle::new(size, 400.0).lh(size * 1.1))
}

/// A page link's icon: the emoji, the host's image, or the page glyph.
pub(super) fn link_icon(
    r: &Row,
    p: &Pal,
    image: &dyn Fn(&str, &str, f32) -> Option<El>,
) -> El {
    let owner = r.page_target.as_deref().unwrap_or(&r.id);
    icon_for(r.icon.as_deref(), owner, LINK_ICON, p, image)
}

/// A page icon for a specific owner block (a page link, a breadcrumb ancestor).
pub(super) fn icon_for(
    icon: Option<&str>,
    owner: &str,
    size: f32,
    p: &Pal,
    image: &dyn Fn(&str, &str, f32) -> Option<El>,
) -> El {
    match icon.filter(|i| !i.is_empty()) {
        Some(i) if icon::is_emoji(i) => text(i.to_owned()).font(T::BODY),
        Some(i) => image(i, owner, size).unwrap_or_else(|| icons::ic(&icons::FILE_TEXT, size, p.text_muted)),
        None => icons::ic(&icons::FILE_TEXT, size, p.text_muted),
    }
}

/// The header above the page title: the icon (click: picker) or, on hover, "Add icon" and
/// "Add cover". The caller appends the title text.
pub(super) fn title_header<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    image: &dyn Fn(&str, &str, f32) -> Option<El>,
    root: &str,
) -> El {
    // With a cover: no icon leaves ~40 pt above the title; the 78 pt icon overlaps the cover's
    // bottom edge by 41 pt (icon top = cover bottom - 41).
    let top = if r.cover { 40.0 } else { M::TITLE_TOP_PADDING };
    let icon = r.icon.as_deref().filter(|i| !i.is_empty());
    let mut header = col().w_full().pb(24.0).hover_group();
    let Some(current) = icon else {
        // No icon: the controls row sits in the space above the title, shown on hover.
        header = header.pt((top - 32.0).max(0.0));
        if read_only {
            return header.child(el().h(32.0));
        }
        let id = r.id.clone();
        let add = control(p, &icons::SMILE, "Add icon").key("page-add-icon").on_press_tx(move |s: &mut S, tx| {
            icon::add_random(lens(s), &id, tx.clock());
            tx.instant();
        });
        let mut controls = row().key("page-controls").h(28.0).mb(4.0).gap(2.0).center_y().child(add);
        if !r.cover {
            let cover_id = r.id.clone();
            let add_cover = control(p, &icons::IMAGE, "Add cover").key("page-add-cover").on_press_tx(move |s: &mut S, tx| {
                super::cover_view::add_random(lens(s), &cover_id, tx.clock());
                tx.instant();
            });
            controls = controls.child(add_cover);
        }
        if !r.hint_controls {
            controls = controls.group_opacity(0.0, 1.0);
        }
        return header.child(controls);
    };
    let content = if icon::is_emoji(current) {
        emoji_text(current, TITLE_ICON)
    } else {
        image(current, &r.id, TITLE_ICON).unwrap_or_else(|| el().size(TITLE_ICON, TITLE_ICON).radius(6.0).fill(p.hover))
    };
    let mut button = row().key("page-icon").size(TITLE_ICON, TITLE_ICON).center().radius(4.0).child(content);
    if !read_only {
        let id = r.id.clone();
        let root = root.to_owned();
        let current = current.to_owned();
        button = button
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label("Change icon")
            .on_press_tx(move |s: &mut S, tx| toggle_picker(lens(s).editor, &id, Some(&current), &root, tx));
    }
    // With a cover the whole header moves up so the icon overlaps the cover's bottom edge.
    if r.cover {
        header = header.mt(-41.0).pt(0.0);
    } else {
        header = header.pt(icon_top(r));
    }
    header = header.child(button).child(el().h(ICON_TITLE_GAP));
    if !r.cover && !read_only {
        let cover_id = r.id.clone();
        let mut add_cover = row()
            .key("page-controls")
            .pin(None, Some(0.0), Some(0.0), None)
            .h(28.0)
            .center_y()
            .child(control(p, &icons::IMAGE, "Add cover").key("page-add-cover").on_press_tx(move |s: &mut S, tx| {
                super::cover_view::add_random(lens(s), &cover_id, tx.clock());
                tx.instant();
            }));
        if !r.hint_controls {
            add_cover = add_cover.group_opacity(0.0, 1.0);
        }
        header = header.child(add_cover);
    }
    header
}

/// A click on an icon: open the picker on it, or close it when it is already open there.
fn toggle_picker(editor: &mut crate::Editor, id: &str, current: Option<&str>, root: &str, tx: &mut rune::Tx) {
    if editor.icon_picker.as_ref().is_some_and(|picker| picker.block == id) {
        editor.icon_picker = None;
        tx.focus(root.to_owned(), false);
    } else {
        editor.icon_picker = Some(IconPicker::new(id, current));
        editor.slash = None;
        editor.block_menu = None;
        tx.focus("icon-picker-filter", false);
    }
    tx.instant();
}

/// A callout’s icon or hover control: a click opens the icon picker under it to choose
/// another or remove it, like Notion. `picker` is the picker when it is open on this callout.
pub(super) fn callout_icon<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    image: &dyn Fn(&str, &str, f32) -> Option<El>,
    root: &str,
    picker: Option<(&IconPicker, Option<crate::IconHook<S>>)>,
) -> Option<El> {
    let Some(current) = r.icon.as_deref() else {
        if read_only { return None; }
        // A hover control in the outside margin, never a placeholder in the text column.
        let id = r.id.clone();
        let root_key = root.to_owned();
        let top = M::CALLOUT_BORDER + M::CALLOUT_PADDING + M::CALLOUT_ICON_TOP;
        let mut add = row().pin(None, Some(top), Some(-M::CALLOUT_ICON), None)
            .size(M::CALLOUT_ICON, M::CALLOUT_ICON).center().radius(4.0)
            .key(format!("callout-add-icon-{id}"))
            .hover_fill(p.hover).cursor(rune::Cursor::Pointer).role("button").label("Add icon")
            .child(icons::ic(&icons::SMILE, 16.0, p.text_muted))
            .on_press_tx(move |s: &mut S, tx| toggle_picker(lens(s).editor, &id, None, &root_key, tx));
        if let Some((picker, hook)) = picker {
            add = add.child(picker_view(picker, p, lens, hook, root, false)
                .pin(None, Some(M::CALLOUT_ICON + 6.0), Some(0.0), None));
        } else {
            add = add.group_opacity(0.0, 1.0);
        }
        return Some(add);
    };
    let content = if icon::is_emoji(current) {
        text(current.to_owned())
            .font(rune::TextStyle::new(M::CALLOUT_ICON_FONT, 400.0).lh(M::CALLOUT_ICON))
    } else {
        image(current, &r.id, M::CALLOUT_ICON - 4.0)
            .unwrap_or_else(|| el().size(M::CALLOUT_ICON - 4.0, M::CALLOUT_ICON - 4.0).radius(4.0).fill(p.hover))
    };
    let mut button = row()
        .key(format!("callout-icon-{}", r.id))
        .size(M::CALLOUT_ICON, M::CALLOUT_ICON)
        .center()
        .radius(4.0)
        .child(content);
    if !read_only {
        let id = r.id.clone();
        let root = root.to_owned();
        let current = current.to_owned();
        button = button
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label("Change icon")
            .on_press_tx(move |s: &mut S, tx| toggle_picker(lens(s).editor, &id, Some(&current), &root, tx));
    }
    let mut icon = col().w(M::CALLOUT_ICON).pt(M::CALLOUT_ICON_TOP).child(button);
    if let Some((picker, hook)) = picker.filter(|(picker, _)| picker.block == r.id && !read_only) {
        icon = icon.child(
            picker_view(picker, p, lens, hook, root, true)
                .absolute(0.0, M::CALLOUT_ICON_TOP + M::CALLOUT_ICON + 6.0),
        );
    }
    Some(icon)
}

/// Top of the page icon inside the title row (negative under a cover: it overlaps its edge).
fn icon_top(r: &Row) -> f32 {
    if r.cover {
        -41.0
    } else {
        M::TITLE_TOP_PADDING - 24.0
    }
}

/// The open picker, positioned under the title row's icon. Built outside the row's memo, so
/// icons the host loads later show up in it.
pub(super) fn picker_overlay<S: 'static>(r: &Row, picker: &IconPicker, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, hook: Option<crate::IconHook<S>>, root: &str) -> El {
    picker_view(picker, p, lens, hook, root, true).absolute(0.0, icon_top(r) + TITLE_ICON + 6.0)
}

/// A quiet text button of the page controls row (Notion: icon + label, grey).
fn control(p: &Pal, glyph: &'static rune::Icon, label: &str) -> El {
    row()
        .h(28.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .radius(4.0)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(label)
        .child(icons::ic(glyph, 14.0, p.text_faint))
        .child(text(label.to_owned()).font(T::CHROME).color(p.text_faint))
}

fn tab<S: 'static>(p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, label: &str, which: IconTab, current: IconTab) -> El {
    let active = which == current;
    col()
        .key(format!("icon-picker-tab-{label}"))
        .h(36.0)
        .px(2.0)
        .justify_end()
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(move |s: &mut S, tx| {
            if let Some(picker) = lens(s).editor.icon_picker.as_mut() {
                picker.tab = which;
            }
            tx.focus(if which == IconTab::Link { "icon-picker-link" } else { "icon-picker-filter" }, false);
            tx.instant();
        })
        .child(
            row().h(28.0).px(8.0).mb(4.0).center().radius(4.0).hover_fill(p.hover)
                .child(text(label.to_owned()).font(T::CHROME_MEDIUM).color(if active { p.text } else { p.text_muted })),
        )
        .child(el().w_full().h(2.0).fill(if active { p.text } else { rune::Color::TRANSPARENT }))
}

fn input<S: 'static>(
    edit: &rune_edit::TextEdit,
    key: &'static str,
    placeholder: &str,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    field: fn(&mut IconPicker) -> &mut rune_edit::TextEdit,
    root: &str,
    enter: fn(EditorMut<'_>, f64),
) -> El {
    let root = root.to_owned();
    rune::text_input(edit, T::CHROME)
        .key(key)
        .label(placeholder.to_owned())
        .single_line()
        .align_y(rune::Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(28.0)
        .px(8.0)
        .color(p.text)
        .caret(p.caret, p.text_selection)
        .placeholder(placeholder.to_owned(), p.text_faint)
        .fill(p.hover)
        .radius(6.0)
        .border(1.0, p.border)
        .on_edit(move |s: &mut S| field(lens(s).editor.icon_picker.as_mut().expect("open icon picker")))
        .on_input_key(move |s: &mut S, ev, tx| match ev.key {
            rune::Key::Enter => {
                enter(lens(s), tx.clock());
                if lens(s).editor.icon_picker.is_none() {
                    tx.focus(root.clone(), false);
                }
                tx.instant();
                true
            }
            rune::Key::Escape => {
                lens(s).editor.icon_picker = None;
                tx.focus(root.clone(), false);
                tx.instant();
                true
            }
            _ => false,
        })
}

/// One line of the emoji list: a category title or up to twelve emoji.
#[derive(Clone)]
enum Line {
    Title(&'static str),
    Cells(Vec<&'static str>),
}

fn lines(query: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for section in icon::sections(query) {
        out.push(Line::Title(section.title));
        out.extend(section.emoji.chunks(COLUMNS).map(|chunk| Line::Cells(chunk.to_vec())));
    }
    out
}

fn picker_view<S: 'static>(picker: &IconPicker, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, hook: Option<crate::IconHook<S>>, root: &str, has_icon: bool) -> El {
    let page = picker.block.clone();
    let mut tabs = row()
        .w_full()
        .px(8.0)
        .gap(4.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(tab(p, lens, "Emoji", IconTab::Emoji, picker.tab))
        .child(tab(p, lens, "Icons", IconTab::Icons, picker.tab))
        .child(tab(p, lens, "Link", IconTab::Link, picker.tab))
        .child(el().grow(1.0));
    if has_icon {
        let page = page.clone();
        let root = root.to_owned();
        tabs = tabs.child(
            row().key("icon-picker-remove").h(28.0).px(8.0).mb(4.0).self_end().center().radius(4.0)
                .hover_fill(p.hover).cursor(rune::Cursor::Pointer)
                .child(text("Remove").font(T::CHROME).color(p.text_muted))
                .on_press_tx(move |s: &mut S, tx| {
                    icon::set_icon(lens(s), &page, None, tx.clock());
                    tx.focus(root.clone(), false);
                    tx.instant();
                }),
        );
    }
    let body = match picker.tab {
        IconTab::Emoji => emoji_tab(picker, p, lens, root),
        IconTab::Icons => icons_tab(picker, p, lens, hook, root),
        IconTab::Link => link_tab(picker, p, lens, root),
    };
    notion_ui::widgets::floating(p, col().radius(10.0))
        .key("icon-picker")
        .w(PICKER_W)
        .h(PICKER_H)
        .raise()
        .modal_tx(true, move |s: &mut S, tx| {
            lens(s).editor.icon_picker = None;
            tx.instant();
        })
        .child(tabs)
        .child(body.grow(1.0).min_h(0.0))
}

const FIELD_PAD_X: f32 = 10.0;

/// The field line under the tabs, identical in both tabs so the input does not move when
/// switching: input plus a trailing 28 pt control.
fn field_row() -> El {
    row().w_full().h(42.0).px(FIELD_PAD_X).pt(10.0).pb(4.0).gap(6.0).center_y()
}

fn emoji_tab<S: 'static>(picker: &IconPicker, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, root: &str) -> El {
    let page = picker.block.clone();
    let random = {
        let page = page.clone();
        let root = root.to_owned();
        row().key("icon-picker-random").size(28.0, 28.0).center().radius(6.0)
            .border(1.0, p.border).hover_fill(p.hover).cursor(rune::Cursor::Pointer)
            .role("button").label("Random")
            .child(icons::ic(&icons::SHUFFLE, 15.0, p.text_muted))
            .on_press_tx(move |s: &mut S, tx| {
                icon::set_icon(lens(s), &page, Some(icon::random_emoji(tx.clock())), tx.clock());
                tx.focus(root.clone(), false);
                tx.instant();
            })
    };
    let search = field_row()
        .child(input(&picker.filter, "icon-picker-filter", "Filter…", p, lens, |picker| &mut picker.filter, root, icon::pick_first))
        .child(random);
    let lines = Rc::new(lines(&picker.filter.text));
    if lines.is_empty() {
        return col().w_full().child(search).child(
            row().w_full().pt(24.0).center().child(text("No results").font(T::CHROME).color(p.text_muted)),
        );
    }
    let count = lines.len();
    let keys = lines.clone();
    let build = lines.clone();
    let root = root.to_owned();
    let pal = Pal::new(p.dark);
    let list = col()
        .key("icon-picker-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col().w_full().px(FIELD_PAD_X).pb(8.0).growth(GrowthSpec::default()).virtual_rows(
                count,
                CELL,
                move |_: &S, i| match &keys[i] {
                    Line::Title(title) => format!("icon-title-{title}").into(),
                    Line::Cells(cells) => format!("icon-line-{i}-{}", cells[0]).into(),
                },
                move |_: &S, i| match &build[i] {
                    Line::Title(title) => row().w_full().h(30.0).pt(8.0).center_y()
                        .child(text(*title).font(T::CHROME_SMALL).color(pal.text_muted)),
                    Line::Cells(cells) => row().w_full().h(CELL).children(cells.iter().map(|emoji| {
                        let page = page.clone();
                        let root = root.clone();
                        let emoji = *emoji;
                        row().key(format!("icon-emoji-{emoji}")).size(CELL, CELL).center().radius(4.0)
                            .hover_fill(pal.hover).cursor(rune::Cursor::Pointer)
                            .role("button").label(emoji)
                            .child(emoji_text(emoji, 22.0))
                            .on_press_tx(move |s: &mut S, tx| {
                                icon::set_icon(lens(s), &page, Some(emoji), tx.clock());
                                tx.focus(root.clone(), false);
                                tx.instant();
                            })
                    })),
                },
            ),
        );
    col().w_full().child(search).child(list)
}

fn link_tab<S: 'static>(picker: &IconPicker, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, root: &str) -> El {
    let root_owned = root.to_owned();
    let submit = row().key("icon-picker-submit").size(28.0, 28.0).center().radius(6.0)
        .fill(p.accent).cursor(rune::Cursor::Pointer)
        .role("button").label("Submit")
        .child(icons::ic(&icons::ARROW_RIGHT, 15.0, rune::Color::WHITE))
        .on_press_tx(move |s: &mut S, tx| {
            icon::submit_link(lens(s), tx.clock());
            if lens(s).editor.icon_picker.is_none() {
                tx.focus(root_owned.clone(), false);
            }
            tx.instant();
        });
    col().w_full()
        .child(field_row()
            .child(input(&picker.link, "icon-picker-link", "Paste link to an image…", p, lens, |picker| &mut picker.link, root, icon::submit_link))
            .child(submit))
        .child(row().w_full().px(FIELD_PAD_X).pt(6.0)
            .child(text("Works with any image from the web.").font(T::CHROME_SMALL).color(p.text_muted)))
}
/// A swatch colour from `icon::COLORS`.
fn swatch(rgb: u32) -> rune::Color {
    rune::color::hex(&format!("#{rgb:06x}")).unwrap_or(rune::Color::TRANSPARENT)
}

/// Notion's Icons tab: its built-in icons in the chosen colour (loaded from notion.so by the host).
fn icons_tab<S: 'static>(picker: &IconPicker, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, hook: Option<crate::IconHook<S>>, root: &str) -> El {
    let page = picker.block.clone();
    let color = picker.color;
    let dark = p.dark;
    let random = {
        let page = page.clone();
        let root = root.to_owned();
        row().key("icon-picker-random").size(28.0, 28.0).center().radius(6.0)
            .border(1.0, p.border).hover_fill(p.hover).cursor(rune::Cursor::Pointer)
            .role("button").label("Random")
            .child(icons::ic(&icons::SHUFFLE, 15.0, p.text_muted))
            .on_press_tx(move |s: &mut S, tx| {
                let icon = icon::random_notion_icon(tx.clock(), color);
                icon::set_icon(lens(s), &page, Some(&icon), tx.clock());
                tx.focus(root.clone(), false);
                tx.instant();
            })
    };
    let search = field_row()
        .child(input(&picker.filter, "icon-picker-filter", "Filter…", p, lens, |picker| &mut picker.filter, root, icon::pick_first))
        .child(random);
    let swatches = row().w_full().px(FIELD_PAD_X).pt(2.0).pb(2.0).gap(2.0).children(icon::COLORS.iter().map(|&(name, light, dark_rgb)| {
        let chosen = name == color;
        let root = root.to_owned();
        row().key(format!("icon-color-{name}")).size(26.0, 26.0).center().radius(13.0)
            .hover_fill(p.hover).cursor(rune::Cursor::Pointer).role("button").label(name)
            .border(if chosen { 1.5 } else { 0.0 }, p.text_muted)
            .child(el().size(14.0, 14.0).radius(7.0).fill(swatch(if dark { dark_rgb } else { light })))
            .on_press_tx(move |s: &mut S, tx| {
                if let Some(picker) = lens(s).editor.icon_picker.as_mut() {
                    picker.color = name;
                }
                tx.focus("icon-picker-filter", false);
                let _ = &root;
                tx.instant();
            })
    }));
    let mut lines: Vec<Line> = Vec::new();
    for (title, names) in icon::icon_sections(&picker.filter.text) {
        lines.push(Line::Title(title));
        lines.extend(names.chunks(COLUMNS).map(|chunk| Line::Cells(chunk.to_vec())));
    }
    if lines.is_empty() {
        return col().w_full().child(search).child(swatches).child(
            row().w_full().pt(24.0).center().child(text("No results").font(T::CHROME).color(p.text_muted)),
        );
    }
    let lines = Rc::new(lines);
    let count = lines.len();
    let keys = lines.clone();
    let build = lines.clone();
    let root = root.to_owned();
    let pal = Pal::new(p.dark);
    let list = col()
        .key("icon-picker-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col().w_full().px(FIELD_PAD_X).pb(8.0).growth(GrowthSpec::default()).virtual_rows(
                count,
                CELL,
                move |_: &S, i| match &keys[i] {
                    Line::Title(title) => format!("icon-title-{title}").into(),
                    Line::Cells(cells) => format!("notion-icon-line-{i}-{}", cells[0]).into(),
                },
                move |state: &S, i| match &build[i] {
                    Line::Title(title) => row().w_full().h(30.0).pt(8.0).center_y()
                        .child(text(*title).font(T::CHROME_SMALL).color(pal.text_muted)),
                    Line::Cells(cells) => row().w_full().h(CELL).children(cells.iter().map(|name| {
                        let page = page.clone();
                        let root = root.clone();
                        let url = icon::notion_icon(name, color);
                        let drawn = hook
                            .and_then(|f| f(state, &url, &page, 20.0, dark))
                            .unwrap_or_else(|| el().size(20.0, 20.0));
                        row().key(format!("notion-icon-{name}")).size(CELL, CELL).center().radius(4.0)
                            .hover_fill(pal.hover).cursor(rune::Cursor::Pointer)
                            .role("button").label(name.replace('-', " "))
                            .child(drawn)
                            .on_press_tx(move |s: &mut S, tx| {
                                icon::set_icon(lens(s), &page, Some(&url), tx.clock());
                                tx.focus(root.clone(), false);
                                tx.instant();
                            })
                    })),
                },
            ),
        );
    col().w_full().child(search).child(swatches).child(list)
}
