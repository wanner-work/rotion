//! Block decoration and slash menu.
use super::*;

/// Vertical space around a block (above, below), measured in Notion's web client
/// (capture 2026-12-01): every text line also carries 2 pt padding top and bottom.
/// Paragraphs 6/6; headings 30/26/22/18 above and 6 below; list items 1 within a
/// list and 6 at its edges; page links likewise; dividers are 13 pt with no space.
pub(super) fn spacing(prev: Option<&str>, kind: &str, next: Option<&str>) -> (f32, f32) {
    fn group(kind: &str) -> Option<u8> {
        match kind {
            "bulleted_list" | "numbered_list" | "to_do" | "toggle" => Some(1),
            "page" => Some(2),
            _ => None,
        }
    }
    let tight = |other: Option<&str>| group(kind).is_some() && other.and_then(group) == group(kind);
    match kind {
        "page_title" | "divider" => (0.0, 0.0),
        "header" => (30.0, 6.0),
        "sub_header" => (26.0, 6.0),
        "sub_sub_header" => (22.0, 6.0),
        "header_4" => (18.0, 6.0),
        _ if group(kind).is_some() => (
            if tight(prev) { 1.0 } else { 6.0 },
            if tight(next) { 1.0 } else { 6.0 },
        ),
        _ => (6.0, 6.0),
    }
}

pub(super) fn block_view<S: 'static>(
    r: &Row,
    space: (f32, f32),
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    selection: &Option<Selection>,
    layout: Option<&rune::text::TextLayout>,
    scale: f32,
    document_key: &str,
    slash: &Option<crate::menus::Slash>,
    table_cell: &Option<crate::table::Cell>,
    table_menu: &Option<crate::table::Menu>,
    table_range: &Option<crate::table::RangeSel>,
    content_width: f32,
) -> El {
    let style = match r.kind.as_str() {
        "page_title" => T::TITLE,
        "header" => T::H1,
        "sub_header" => T::H2,
        "sub_sub_header" => T::H3,
        "header_4" => T::H4,
        "code" => T::CODE,
        _ => T::BODY,
    };
    if r.kind == "page_title" {
        let mut header = col()
            .w_full()
            .pt(if r.cover { 24.0 } else { M::TITLE_TOP_PADDING })
            .pb(24.0);
        if let Some(icon) = r
            .icon
            .as_ref()
            .filter(|i| !i.starts_with("http") && !i.starts_with('/'))
        {
            header = header.child(text(icon.clone()).font(T::TITLE).pb(12.0));
        }
        return header.child(editable_text(
            r,
            "New page",
            style,
            p,
            lens,
            selection,
            layout,
            scale,
            document_key,
        ));
    }
    let is_active = matches!(selection, Some(Selection::Text { block, .. }) if block == &r.id)
        && layout.is_some();
    let placeholder = placeholder_for(&r.kind, is_active);
    let content = editable_text(
        r,
        placeholder,
        style,
        p,
        lens,
        selection,
        layout,
        scale,
        document_key,
    );
    let pad = if r.kind == "divider" { 0.0 } else { M::BLOCK_PADDING_Y };
    let mut line = row()
        .w_full()
        .pl(r.depth as f32 * M::LIST_INDENT)
        .pt(space.0 + pad)
        .pb(space.1 + pad);
    if r.kind == "divider" {
        line = line.h(M::DIVIDER_HEIGHT);
    }
    if r.block_color.ends_with("_background") && r.kind != "callout" {
        line = line.fill(p.notion_color(&r.block_color)).radius(3.0);
    }
    use notion_ui::icons;
    let marker = match r.kind.as_str() {
        "bulleted_list" => Some(el().size(5.0, 5.0).radius(2.5).fill(p.text_muted)),
        "numbered_list" => Some(
            text(number_label(r.number, r.depth))
                .font(T::BODY)
                .color(p.text),
        ),
        "to_do" => Some(icons::ic(
            if r.checked {
                &icons::SQUARE_CHECK
            } else {
                &icons::SQUARE
            },
            16.0,
            if r.checked { p.accent } else { p.text_muted },
        )),
        _ if r.kind == "toggle" || r.toggleable => Some(
            icons::ic(&icons::CHEVRON_RIGHT, 14.0, p.text_muted).rotate(if r.open {
                std::f32::consts::FRAC_PI_2
            } else {
                0.0
            }),
        ),
        _ => None,
    };
    if let Some(marker) = marker {
        // One text line tall (BODY lh 24), centered on that first line like
        // Notion's markers; numbers share the body baseline.
        let mut mark = row()
            .w(M::MARKER_WIDTH)
            .h(24.0)
            .center_y()
            .key(format!("marker-{}", r.id))
            .child(marker);
        if r.kind == "toggle" || r.toggleable {
            let id = r.id.clone();
            let open = !r.open;
            mark = mark.cursor(rune::Cursor::Pointer).on_press(move |s: &mut S| {
                lens(s).editor.effects.push(EditorEffect::SetToggle {
                    block_id: id.clone(),
                    open,
                })
            });
        }
        if r.kind == "to_do" && !read_only {
            let id = r.id.clone();
            mark = mark.cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                crate::input::toggle_todo(lens(s), &id, tx.clock());
                tx.instant();
            });
        }
        line = line.child(mark);
    }
    let result = match r.kind.as_str() {
        "divider" => line
            .items_center()
            .child(el().w_full().h(1.0).fill(p.border)),
        "quote" => line
            .child(el().w(M::QUOTE_BORDER).fill(p.text))
            .child(row().pl(M::QUOTE_PADDING_LEFT).grow(1.0).child(content)),
        "code" => line.child(
            col()
                .w_full()
                .px(M::CODE_PADDING_X)
                .py(M::CODE_PADDING_Y)
                .radius(4.0)
                .fill(p.notion_color("gray_background"))
                .child(
                    text(r.language.clone())
                        .font(T::CHROME_SMALL)
                        .color(p.text_muted)
                        .pb(8.0),
                )
                .child(content),
        ),
        "callout" => {
            let color = if r.block_color == "default" {
                "gray_background".to_string()
            } else if r.block_color.ends_with("_background") {
                r.block_color.clone()
            } else {
                format!("{}_background", r.block_color)
            };
            line.child(
                row()
                    .w_full()
                    .padding(M::CALLOUT_PADDING)
                    .radius(4.0)
                    .fill(p.notion_color(&color))
                    .child(
                        text(r.icon.clone().unwrap_or_else(|| "💡".into()))
                            .font(T::BODY)
                            .pr(12.0),
                    )
                    .child(content),
            )
        }
        "table" => line.child(table_view::view(r.table.as_ref(), &r.id, p, lens, read_only, table_cell, table_menu, table_range, (content_width - r.depth as f32 * M::LIST_INDENT).max(0.0))),
        "bookmark" | "embed" | "file" | "pdf" | "video" | "image" => {
            let label = if r.kind == "image" { "Image" } else { &r.kind };
            let title = r
                .segments
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>();
            let url = r.url.clone();
            let mut card = col()
                .w_full()
                .padding(16.0)
                .border(1.0, p.border)
                .radius(4.0)
                .child(
                    text(if title.is_empty() {
                        label.to_string()
                    } else {
                        title
                    })
                    .font(T::BODY)
                    .color(p.text),
                );
            if let Some(ref u) = url {
                card = card.child(text(u.clone()).font(T::CHROME_SMALL).color(p.text_muted));
            }
            if let Some(u) = url {
                card = card.cursor(rune::Cursor::Pointer).on_press(move |s: &mut S| {
                    lens(s)
                        .editor
                        .effects
                        .push(EditorEffect::OpenUrl(u.clone()))
                });
            }
            line.child(card)
        }
        "page" | "link_to_page" => {
            let id = r.page_target.clone().or_else(|| (r.kind == "page").then(||r.id.clone()));
            line.child(
                row()
                    .w_full()
                    .items_center()
                    .py(2.0)
                    .radius(4.0)
                    .hover_fill(p.hover)
                    .cursor(rune::Cursor::Pointer)
                    .child(
                        match r
                            .icon
                            .clone()
                            .filter(|icon| !icon.starts_with("http") && !icon.starts_with('/'))
                        {
                            Some(emoji) => {
                                row().w(M::MARKER_WIDTH).child(text(emoji).font(T::BODY))
                            }
                            None => row().w(M::MARKER_WIDTH).child(notion_ui::icons::ic(
                                &notion_ui::icons::FILE_TEXT,
                                20.0,
                                p.text_muted,
                            )),
                        },
                    )
                    .child(
                        row()
                            .border_sides(
                                [0.0, 0.0, 1.0, 0.0],
                                p.text.alpha(if p.dark { 0.10 } else { 0.16 }),
                            )
                            .child(rich_text(
                                &r.segments,
                                "Untitled",
                                rune::TextStyle::new(16.0, 500.0).lh(24.0),
                                p,
                            )),
                    )
                    .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                        if let Some(id)=&id { lens(s).editor.effects.push(EditorEffect::OpenPage {
                            page_id: id.clone(), new_tab: tx.mods().cmd,
                        }); }
                    }),
            )
        }
        "text" | "header" | "sub_header" | "sub_sub_header" | "header_4" | "bulleted_list" | "numbered_list"
        | "to_do" | "toggle" => line.child(content),
        _ => {
            let url = format!("https://app.notion.com/{}", r.id.replace('-', ""));
            line.child(
                row()
                    .items_center()
                    .gap(6.0)
                    .child(text("Open in Notion").font(T::BODY).color(p.text_muted))
                    .child(notion_ui::icons::ic(
                        &notion_ui::icons::ARROW_UP_RIGHT,
                        14.0,
                        p.text_muted,
                    ))
                    .cursor(rune::Cursor::Pointer).on_press(move |s: &mut S| {
                        lens(s)
                            .editor
                            .effects
                            .push(EditorEffect::OpenUrl(url.clone()))
                    }),
            )
        }
    };
    if let Some(menu) = slash.as_ref().filter(|menu| menu.block == r.id) {
        let options = crate::menus::matches(&menu.query);
        let mut panel = col()
            .key("slash-menu")
            .absolute(0.0, 29.0)
            .w(330.0)
            .padding(5.0)
            .radius(6.0)
            .fill(p.bg)
            .border(1.0, p.border)
            .shadow(3.0, 12.0, p.shadow)
            .raise();
        panel = panel.child(
            text("Basic blocks")
                .font(T::CHROME_SMALL)
                .color(p.text_muted)
                .px(8.0)
                .py(5.0),
        );
        let start = menu.selected.saturating_sub(5);
        for (index, item) in options.iter().enumerate().skip(start).take(7) {
            let selected = index == menu.selected;
            let (icon, description) = item.presentation();
            panel = panel.child(
                row()
                    .key(format!("slash-item-{}", item.kind))
                    .w_full()
                    .px(8.0)
                    .py(5.0)
                    .items_center()
                    .radius(4.0)
                    .fill(if selected {
                        p.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(
                        row()
                            .size(42.0, 42.0)
                            .center()
                            .radius(4.0)
                            .border(1.0, p.border)
                            .fill(p.surface)
                            .child(notion_ui::icons::ic(icon, 16.0, p.text)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .pl(10.0)
                            .child(text(item.title).font(T::CHROME_MEDIUM).color(p.text))
                            .child(
                                text(description)
                                    .font(T::CHROME_SMALL)
                                    .color(p.text_muted)
                                    .wrap(),
                            ),
                    )
                    .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                        crate::input::accept_slash(lens(s), index, tx.clock());
                        if let Some(cell) = &lens(s).editor.table_cell { tx.focus(format!("table-input-{}-{}",cell.row,cell.col), false); }
                        tx.instant();
                    }),
            );
        }
        col().w_full().child(result).child(panel)
    } else {
        result
    }
}
