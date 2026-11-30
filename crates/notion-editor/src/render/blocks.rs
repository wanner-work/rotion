//! Block decoration and slash menu.
use super::*;

pub(super) fn block_view<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    selection: &Option<Selection>,
    layout: Option<&rune::text::TextLayout>,
    scale: f32,
    document_key: &str,
    slash: &Option<crate::menus::Slash>,
) -> El {
    let style = match r.kind.as_str() {
        "page_title" => T::TITLE,
        "header" => T::H1,
        "sub_header" => T::H2,
        "sub_sub_header" => T::H3,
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
    let margin_top = match r.kind.as_str() {
        "header" => M::H1_MARGIN_TOP,
        "sub_header" => M::H2_MARGIN_TOP,
        "sub_sub_header" => M::H3_MARGIN_TOP,
        _ => 0.0,
    };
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
    let mut line = row()
        .w_full()
        .min_h(30.0)
        .py(M::BLOCK_PADDING_Y)
        .pl(r.depth as f32 * M::LIST_INDENT)
        .pt(margin_top + M::BLOCK_PADDING_Y);
    let marker = match r.kind.as_str() {
        "bulleted_list" => Some("•".to_string()),
        "numbered_list" => Some(number_label(r.number, r.depth)),
        "to_do" => Some(if r.checked { "☑" } else { "☐" }.to_owned()),
        "toggle" => Some(if r.open { "▾" } else { "▸" }.to_owned()),
        _ => None,
    };
    if let Some(marker) = marker {
        let mut mark = text(marker)
            .font(T::BODY)
            .color(p.text)
            .w(M::MARKER_WIDTH)
            .key(format!("marker-{}", r.id));
        if r.kind == "toggle" {
            let id = r.id.clone();
            let open = !r.open;
            mark = mark.on_press(move |s: &mut S| {
                lens(s).editor.effects.push(EditorEffect::SetToggle {
                    block_id: id.clone(),
                    open,
                })
            });
        }
        if r.kind == "to_do" && !read_only {
            let id = r.id.clone();
            mark = mark.on_press_tx(move |s: &mut S, tx| {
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
        "table" => {
            let mut table = col().w_full().border(1.0, p.border);
            for cells in &r.cells {
                let mut table_row = row().w_full();
                for cell in cells {
                    table_row = table_row.child(
                        row()
                            .grow(1.0)
                            .min_h(32.0)
                            .padding(6.0)
                            .border(0.5, p.border)
                            .child(text(cell.clone()).font(T::BODY).color(p.text).wrap()),
                    );
                }
                table = table.child(table_row);
            }
            line.child(table)
        }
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
                card = card.on_press(move |s: &mut S| {
                    lens(s)
                        .editor
                        .effects
                        .push(EditorEffect::OpenUrl(u.clone()))
                });
            }
            line.child(card)
        }
        "page" => {
            let id = r.id.clone();
            line.child(content.on_press(move |s: &mut S| {
                lens(s).editor.effects.push(EditorEffect::OpenPage {
                    page_id: id.clone(),
                    new_tab: false,
                })
            }))
        }
        "text" | "header" | "sub_header" | "sub_sub_header" | "bulleted_list" | "numbered_list"
        | "to_do" | "toggle" => line.child(content),
        _ => {
            let url = format!("https://app.notion.com/{}", r.id.replace('-', ""));
            line.child(
                text("Open in Notion ↗")
                    .font(T::BODY)
                    .color(p.text_muted)
                    .on_press(move |s: &mut S| {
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
            .w(270.0)
            .padding(5.0)
            .radius(6.0)
            .fill(p.bg)
            .border(1.0, p.border)
            .shadow(3.0, 12.0, p.shadow)
            .raise();
        panel = panel.child(
            text("BASIC BLOCKS")
                .font(T::CHROME_SMALL)
                .color(p.text_muted)
                .px(8.0)
                .py(5.0),
        );
        let start = menu.selected.saturating_sub(5);
        for (index, item) in options.iter().enumerate().skip(start).take(7) {
            let selected = index == menu.selected;
            panel = panel.child(
                row()
                    .key(format!("slash-item-{}", item.kind))
                    .w_full()
                    .px(8.0)
                    .py(6.0)
                    .radius(4.0)
                    .fill(if selected {
                        p.hover
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .child(text(item.title).font(T::CHROME).color(p.text))
                    .on_press_tx(move |s: &mut S, tx| {
                        crate::input::accept_slash(lens(s), index, tx.clock());
                        tx.instant();
                    }),
            );
        }
        col().w_full().child(result).child(panel)
    } else {
        result
    }
}
