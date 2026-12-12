//! Floating formatting toolbar and link editor.
use super::*;
use notion_model::Mark;

pub(super) fn wrap<S: 'static>(
    content: El,
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    selection: &Option<Selection>,
    layout: Option<&rune::text::TextLayout>,
    scale: f32,
    root: &str,
    link: &Option<crate::input::LinkPrompt>,
    colors_open: bool,
) -> El {
    let Some(Selection::Text {
        block,
        anchor,
        focus,
    }) = selection
    else {
        return content;
    };
    if block != &r.id || (anchor == focus && link.is_none()) {
        return content;
    }
    let Some(layout) = layout else {
        return content;
    };
    let range = (*anchor).min(*focus)..(*anchor).max(*focus);
    let bounds = layout.view().range_boxes(
        model_to_display(r, range.start),
        model_to_display(r, range.end),
        false,
    );
    let x = bounds
        .first()
        .map_or_else(
            || {
                layout
                    .view()
                    .caret(
                        model_to_display(r, *focus),
                        rune::text::parley::Affinity::Downstream,
                        scale,
                    )
                    .x0 as f32
                    / scale
            },
            |(b, _)| b.x0 as f32 / scale,
        )
        .clamp(0.0, 280.0);
    let id = r.id.clone();
    let mut toolbar = notion_ui::widgets::floating(p, row().radius(8.0))
        .key("selection-toolbar")
        .absolute(x, -44.0)
        .h(36.0)
        .padding(4.0)
        .gap(2.0)
        .center_y()
        .raise();
    use notion_ui::icons;
    let turn_id = id.clone();
    toolbar = toolbar.child(
        button("toolbar-turn", p)
            .gap(6.0)
            .role("button")
            .label(format!(
                "{} — change block type",
                crate::menus::block_title(&r.kind, r.toggleable)
            ))
            .help("Change block type")
            .child(
                text(crate::menus::block_title(&r.kind, r.toggleable))
                    .font(T::CHROME_MEDIUM)
                    .color(p.text),
            )
            .child(icons::ic(&icons::CHEVRON_DOWN, 14.0, p.text_muted))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut S| {
                lens(s).editor.block_menu = Some(crate::gutter::BlockMenu::new(
                    turn_id.clone(),
                    crate::gutter::MenuSection::TurnInto,
                    true,
                ));
            }),
    );
    toolbar = toolbar.child(separator(p));
    for (icon, key, label, mark) in [
        (&icons::BOLD, "toolbar-bold", "Bold · ⌘B", Mark::Bold),
        (
            &icons::ITALIC,
            "toolbar-italic",
            "Italic · ⌘I",
            Mark::Italic,
        ),
        (
            &icons::UNDERLINE,
            "toolbar-underline",
            "Underline · ⌘U",
            Mark::Underline,
        ),
        (
            &icons::STRIKETHROUGH,
            "toolbar-strike",
            "Strikethrough · ⌘⇧S",
            Mark::Strikethrough,
        ),
        (&icons::CODE, "toolbar-code", "Inline code · ⌘E", Mark::Code),
    ] {
        let id = id.clone();
        let range = range.clone();
        let active = selection_marked(r, &range, &mark);
        toolbar = toolbar.child(
            button(key, p)
                .w(28.0)
                .px(0.0)
                .role("button")
                .label(label)
                .help(label)
                .fill(if active {
                    p.selection
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(icons::ic(
                    icon,
                    15.0,
                    if active { p.accent } else { p.text_muted },
                ))
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut S, tx| {
                    crate::input::annotate(
                        &mut lens(s),
                        &id,
                        range.clone(),
                        mark.clone(),
                        tx.clock(),
                    );
                    tx.instant();
                }),
        );
    }
    toolbar = toolbar.child(separator(p));
    let link_id = id.clone();
    let link_range = range.clone();
    toolbar = toolbar.child(
        button("toolbar-link", p)
            .w(28.0)
            .px(0.0)
            .role("button")
            .label("Add link")
            .help("Add link · ⌘K")
            .child(icons::ic(&icons::LINK, 15.0, p.text_muted))
            .cursor(rune::Cursor::Pointer)
            .on_press_tx(move |s: &mut S, tx| {
                crate::input::open_link(&mut lens(s), &link_id, link_range.clone());
                tx.focus("editor-link-input", false);
                tx.instant();
            }),
    );
    toolbar = toolbar.child(
        button("toolbar-color", p)
            .w(28.0)
            .px(0.0)
            .role("button")
            .label("Text and background colour")
            .help("Text and background colour")
            .fill(if colors_open {
                p.selection
            } else {
                rune::Color::TRANSPARENT
            })
            .child(icons::ic(
                &icons::PALETTE,
                15.0,
                if colors_open { p.accent } else { p.text_muted },
            ))
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut S| {
                let e = lens(s).editor;
                e.toolbar_color = !e.toolbar_color;
            }),
    );
    let mut wrapper = col().w_full().child(content);
    if anchor != focus {
        wrapper = wrapper.child(toolbar);
    }
    if colors_open && anchor != focus {
        // Two rows like Notion's colour menu: text colours, then background colours.
        let swatch = |value: String, fill: Option<rune::Color>, fg: rune::Color| {
            let mark = Mark::Color(value.clone());
            let id = id.clone();
            let range = range.clone();
            let mut cell = row()
                .key(format!("inline-color-{value}"))
                .size(24.0, 24.0)
                .center()
                .radius(4.0)
                .hover_fill(p.hover);
            if let Some(fill) = fill {
                cell = cell.fill(fill);
            }
            cell.child(text("A").font(T::CHROME_MEDIUM).color(fg))
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut S, tx| {
                    let mut state = lens(s);
                    state.editor.toolbar_color = false;
                    crate::input::annotate(
                        &mut state,
                        &id,
                        range.clone(),
                        mark.clone(),
                        tx.clock(),
                    );
                    tx.instant();
                })
        };
        let mut text_row = row().gap(2.0);
        for color in notion_ui::NOTION_COLORS {
            text_row = text_row.child(swatch(color.to_owned(), None, p.notion_color(color)));
        }
        // First cell clears the background, like Notion's "Default background".
        let clear_id = id.clone();
        let clear_range = range.clone();
        let mut background_row = row().gap(2.0).child(
            row()
                .key("inline-color-no-background")
                .size(24.0, 24.0)
                .center()
                .radius(4.0)
                .border(1.0, p.border)
                .hover_fill(p.hover)
                .child(text("A").font(T::CHROME_MEDIUM).color(p.text))
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut S, tx| {
                    let mut state = lens(s);
                    state.editor.toolbar_color = false;
                    crate::input::clear_background(
                        &mut state,
                        &clear_id,
                        clear_range.clone(),
                        tx.clock(),
                    );
                    tx.instant();
                }),
        );
        for color in notion_ui::NOTION_COLORS
            .into_iter()
            .filter(|c| *c != "default")
        {
            let value = format!("{color}_background");
            let fill = p.notion_color(&value);
            background_row = background_row.child(swatch(value, Some(fill), p.text));
        }
        let panel = col()
            .key("toolbar-colors")
            .absolute(x, -104.0)
            .padding(4.0)
            .gap(2.0)
            .radius(5.0)
            .fill(p.bg)
            .border(1.0, p.border)
            .raise()
            .child(text_row)
            .child(background_row);
        wrapper = wrapper.child(panel);
    }
    if let Some(prompt) = link.as_ref().filter(|prompt| prompt.block == r.id) {
        let root = root.to_owned();
        let input = rune::text_input(&prompt.edit, T::CHROME)
            .key("editor-link-input")
            .single_line()
            .w(280.0)
            .h(36.0)
            .px(10.0)
            .color(p.text)
            .caret(p.caret, p.text_selection)
            .placeholder("Paste a link", p.text_faint)
            .fill(p.bg)
            .radius(5.0)
            .border(1.0, p.border)
            .on_edit(move |s: &mut S| {
                &mut lens(s)
                    .editor
                    .link_prompt
                    .as_mut()
                    .expect("active link prompt")
                    .edit
            })
            .on_input_key(move |s: &mut S, ev, tx| match ev.key {
                rune::Key::Enter => {
                    crate::input::commit_link(lens(s), tx.clock());
                    tx.focus(root.clone(), false);
                    tx.instant();
                    true
                }
                rune::Key::Escape => {
                    lens(s).editor.link_prompt = None;
                    tx.focus(root.clone(), false);
                    tx.instant();
                    true
                }
                _ => false,
            });
        wrapper = wrapper.child(
            row()
                .key("link-prompt")
                .absolute(x, if anchor == focus { -41.0 } else { -82.0 })
                .raise()
                .child(input),
        );
    }
    wrapper
}
fn button(key: &str, p: &Pal) -> El {
    row()
        .key(key)
        .px(8.0)
        .h(28.0)
        .center()
        .radius(4.0)
        .hover_fill(p.hover)
}

fn separator(p: &Pal) -> El {
    row().w(1.0).h(18.0).mx(3.0).fill(p.border)
}

/// Highlight a format only when it covers the whole model selection.
fn selection_marked(r: &Row, range: &std::ops::Range<usize>, mark: &Mark) -> bool {
    let mut offset = 0;
    let mut found = false;
    for (segment, len) in r.segments.iter().zip(&r.source_lengths) {
        let end = offset + len;
        if offset < range.end && end > range.start {
            if !segment.marks.contains(mark) {
                return false;
            }
            found = true;
        }
        offset = end;
    }
    found
}
