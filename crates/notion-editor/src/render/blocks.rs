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

/// Notion's toggle chevron: a filled right-pointing triangle (rotated 90° when open).
static TOGGLE_TRIANGLE: rune::Icon = rune::Icon {
    name: "toggle-triangle",
    view: 24.0,
    body: r#"<path fill="currentColor" d="M8 5.5v13a.5.5 0 0 0 .76.43l10.5-6.5a.5.5 0 0 0 0-.86L8.76 5.07A.5.5 0 0 0 8 5.5z"/>"#,
};

pub(super) fn block_view<S: 'static>(
    r: &Row,
    space: (f32, f32),
    p: &Pal,
    page_typography: PageTypography,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    selection: &Option<Selection>,
    layout: Option<&rune::text::TextLayout>,
    scale: f32,
    document_key: &str,
    slash: &Option<crate::menus::Slash>,
    table_ui: &crate::table::Ui,
    content_width: f32,
    image_space: Option<super::image_view::Space>,
    code_menu: &Option<String>,
    image: &dyn Fn(&str, &str, f32) -> Option<El>,
    // An image block's picture from the host (`EditorHooks::image`).
    picture: Option<(&crate::HostImage, Option<f32>, Option<&rune::TextEdit>)>,
    // A PDF or file block's download state from the host (`EditorHooks::file`).
    // and, for a PDF, its first page (`EditorHooks::image`).
    file: Option<(&crate::HostFile, Option<&crate::HostImage>)>,
    // A web bookmark's favicon and cover, and a generic embed's site favicon.
    bookmark_icon: Option<&crate::HostImage>,
    bookmark_cover: Option<&crate::HostImage>,
    embed_icon: Option<&crate::HostImage>,
    toc_headings: &[super::toc_view::Heading],
) -> El {
    let style = page_typography.style(&r.kind);
    if r.kind == "page_title" {
        let header = super::icon_view::title_header(r, p, lens, read_only, image, document_key);
        let active = matches!(selection, Some(Selection::Text { block, .. }) if block == &r.id);
        return header.child(editable_text(
            r,
            if active { placeholder_for("page_title", true, !read_only) } else { "" },
            style,
            p,
            lens,
            selection,
            layout,
            scale,
            document_key,
        ));
    }
    if r.kind == "table_of_contents" {
        let out = super::toc_view::view(r, space, p, lens, toc_headings, content_width);
        if !read_only {
            let id = r.id.clone();
            return out.on_drop_files(move |s: &mut S, files, tx| {
                lens(s).on_drop_files(files, Some(&id), tx)
            });
        }
        return out;
    }
    let is_active = matches!(selection, Some(Selection::Text { block, .. }) if block == &r.id)
        && layout.is_some();
    let editing = matches!(selection, Some(Selection::Text { block, .. }) if block == &r.id);
    let placeholder = super::placeholder_for_row(r, is_active, !read_only);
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
    // Inside a callout, quote or synced block rows indent from its edge; the head of a
    // boxed group (callout or quote with children) is indented by the group itself.
    let indent = if r.box_end.is_some() { 0.0 } else { r.depth.saturating_sub(r.base) as f32 * M::LIST_INDENT };
    let mut line = row()
        .w_full()
        .pl(indent)
        .pt(space.0 + pad)
        .pb(space.1 + pad);
    if r.kind == "divider" {
        line = line.h(M::DIVIDER_HEIGHT);
    }
    if r.block_color.ends_with("_background") && !matches!(r.kind.as_str(), "callout" | "code") {
        line = line.fill(p.notion_color(&r.block_color)).radius(3.0);
    }
    use notion_ui::icons;
    let marker = match r.kind.as_str() {
        // Notion cycles disc, circle and square with the bulleted-list nesting level.
        "bulleted_list" => Some(match r.bullet_style {
            0 => el().size(6.0, 6.0).radius(3.0).fill(p.text),
            1 => el().size(6.0, 6.0).radius(3.0).border(1.25, p.text),
            _ => el().size(5.5, 5.5).fill(p.text),
        }),
        "numbered_list" => Some(
            text(number_label(r.number, r.number_style))
                .font(page_typography.style("text"))
                .color(p.text),
        ),
        // Notion's checkbox: a 16 pt square outlined in the text colour, filled blue with a
        // white check when done.
        "to_do" => Some(if r.checked {
            row().size(M::CHECKBOX, M::CHECKBOX).radius(3.0).fill(p.accent).center()
                .child(icons::ic(&icons::CHECK, 12.0, rune::Color::WHITE))
        } else {
            el().size(M::CHECKBOX, M::CHECKBOX).radius(3.0).border(1.5, p.text.alpha(0.85))
        }),
        _ if r.kind == "toggle" || r.toggleable => Some(
            rune::icon(&TOGGLE_TRIANGLE, 12.0)
                .color(p.text_muted)
                .rotate(if r.open { std::f32::consts::FRAC_PI_2 } else { 0.0 }),
        ),
        _ => None,
    };
    if let Some(marker) = marker {
        // One text line tall (BODY lh 24, a toggle heading's own line height), centered
        // on that first line like Notion's markers; numbers share the body baseline.
        let mut mark = row()
            .w(M::MARKER_WIDTH)
            .h(super::gutter_view::first_line_height(&r.kind))
            .center_y()
            .key(format!("marker-{}", r.id))
            .child(marker);
        if r.kind == "toggle" || r.toggleable {
            let id = r.id.clone();
            let open = !r.open;
            mark = mark.cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                lens(s).editor.set_toggle(id.clone(), open);
                tx.instant();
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
        // Notion: a 3 px bar in the text colour, 14 px to the text. A quote with children
        // draws one bar along all of them (containers::render), so its head has none.
        "quote" => line
            .child(el().w(M::QUOTE_BORDER).fill(if r.box_end.is_some() {
                rune::Color::TRANSPARENT
            } else {
                super::containers::quote_bar(r, p)
            }))
            .child(row().pl(M::QUOTE_PADDING_LEFT).grow(1.0).child(content)),
        "code" => line.child(super::code_view::view(
            r,
            content,
            p,
            lens,
            read_only,
            code_menu.as_deref() == Some(r.id.as_str()),
            (content_width - indent).max(0.0),
        )),
        "equation" => line.child(equation(r, content, p, lens, editing, document_key)),
        "embed" | "image" | "file" | "pdf" | "video" | "audio" if r.upload_status.as_deref() == Some("pending") || (r.kind == "embed" && r.upload_status.is_some()) => {
            line.child(super::attachment_view::placeholder(r, p, lens, read_only))
        }
        "image" | "file" | "pdf" | "video" | "audio" if r.image.is_none() && r.file.is_none() => {
            line.child(super::attachment_view::placeholder(r, p, lens, read_only))
        }
        "bookmark" => line.child(bookmark(r, p, lens, bookmark_icon, bookmark_cover)),
        "embed" => line.child(embed_card(r, p, lens, embed_icon)),
        "table" => {
            let selected = matches!(selection, Some(Selection::Blocks(ids)) if ids.contains(&r.id));
            line.child(table_view::view(r.table.as_ref(), &r.id, p, page_typography, lens, read_only, table_ui, selected, (content_width - indent).max(0.0), &r.find))
        }
        "image" if r.image.is_some() && picture.is_some() => {
            let (picture, resizing, caption) = picture.unwrap_or((&crate::HostImage::Loading, None, None));
            let space = image_space.unwrap_or_else(|| super::image_view::Space::contained((content_width - indent).max(0.0)));
            line.child(super::image_view::view(r, picture, resizing, caption, p, lens, read_only, space))
        }
        "pdf" | "file" | "video" | "audio" if r.file.is_some() => {
            line.child(super::file_view::view(
                r,
                file.map_or(&crate::HostFile::Idle, |(state, _)| state),
                file.and_then(|(_, page)| page),
                p,
                lens,
                (content_width - indent).max(0.0),
            ))
        }
        "file" | "pdf" | "video" | "audio" | "image" => {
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
        "breadcrumb" => line.child(breadcrumb(r, p, image, lens)),
        "page" | "link_to_page" | "alias" => {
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
                        row().w(M::MARKER_WIDTH).child(super::icon_view::link_icon(r, p, image)),
                    )
                    .child(
                        row()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .border_sides(
                                [0.0, 0.0, 1.0, 0.0],
                                p.text.alpha(if p.dark { 0.10 } else { 0.16 }),
                            )
                            .child(rich_text(
                                &r.segments,
                                "Untitled",
                                page_typography.apply(rune::TextStyle::new(16.0, 500.0).lh(24.0)),
                                p,
                            ).truncate().text_highlights(super::find::marks(r, None, p))),
                    )
                    .cursor(rune::Cursor::Pointer).on_press_tx({
                        let id = id.clone();
                        move |s: &mut S, tx| {
                            if let Some(id)=&id { lens(s).editor.effects.push(EditorEffect::OpenPage {
                                page_id: id.clone(), new_tab: tx.mods().cmd, background: false,
                            }); }
                        }
                    })
                    .on_middle_press(move |s: &mut S, tx| {
                        if let Some(id)=&id { lens(s).editor.effects.push(EditorEffect::OpenPage {
                            page_id: id.clone(), new_tab: true, background: true,
                        }); }
                        tx.instant();
                    }),
            )
        }
        _ if (r.kind == "toggle" || r.toggleable) && r.open && !r.has_children && !read_only => {
            // Notion's hint under an open, empty toggle; a click adds the first block.
            let id = r.id.clone();
            let hint = text("Empty toggle. Click or drop blocks inside.")
                .font(T::BODY)
                .color(p.text_faint)
                .key(format!("toggle-empty-{}", r.id))
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut S, tx| {
                    crate::input::add_first_child(lens(s), &id, tx.clock());
                    tx.instant();
                });
            col().w_full().child(line.child(content)).child(
                row().key(format!("toggle-empty-row-{}", r.id)).w_full().pl(indent + M::MARKER_WIDTH).pb(4.0).child(hint),
            )
        }
        "text" | "header" | "sub_header" | "sub_sub_header" | "header_4" | "bulleted_list" | "numbered_list"
        | "to_do" | "toggle" | "callout" => line.child(content),
        _ => {
            let url = format!("https://app.notion.com/p/{}", r.id.replace('-', ""));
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
    let result = if !read_only && r.kind != "page_title" {
        let id = r.id.clone();
        result.on_drop_files(move |s: &mut S, files, tx| lens(s).on_drop_files(files, Some(&id), tx))
    } else { result };
    if let Some(menu) = slash.as_ref().filter(|menu| menu.block == r.id) {
        let options = crate::menus::matches(&menu.query);
        // One compact row per command. Details live in help, not a second line.
        let height = options.len().clamp(1, 7) as f32 * 28.0;
        let mut list = col().w_full();
        for (index, item) in options.iter().enumerate() {
            let selected = index == menu.selected;
            let (icon, description) = item.presentation();
            list = list.child(
                row()
                    .key(format!("slash-item-{}", item.kind))
                    .role("button").label(format!("{}: {description}", item.title)).help(description)
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(if selected { p.hover } else { rune::Color::TRANSPARENT })
                    .child(row().size(16.0, 16.0).center().child(notion_ui::icons::ic(icon, 15.0, p.text_muted)))
                    .child(text(item.title).font(T::CHROME).color(p.text).truncate())
                    .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                        crate::input::accept_slash(lens(s), index, tx.clock());
                        if let Some(cell) = &lens(s).editor.table_cell { tx.focus(format!("table-input-{}-{}",cell.row,cell.col), false); }
                        tx.instant();
                    }),
            );
        }
        if options.is_empty() {
            list = list.child(text("No results").font(T::CHROME).color(p.text_muted).px(10.0).py(6.0));
        }
        let panel = notion_ui::widgets::floating(p, col().padding(4.0).radius(7.0))
            .key("slash-menu")
            .absolute(0.0, 29.0)
            .w(220.0)
            .raise()
            .child(col().key(format!("slash-list-{}", r.id)).w_full().h(height)
                .scroll(rune::ScrollSpec::default()).scroll_edge_fade(8.0).child(list));
        col().w_full().child(result).child(panel)
    } else {
        result
    }
}

/// A block equation: the TeX source while the caret is in it (monospace, in a panel
/// like code), otherwise a centred, readable rendering; a click edits it.
fn equation<S: 'static>(
    r: &Row,
    content: El,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    editing: bool,
    document_key: &str,
) -> El {
    let source: String = r.segments.iter().map(|s| s.text.as_str()).collect();
    if editing {
        return col()
            .w_full()
            .radius(8.0)
            .fill(super::code_view::fill(p))
            .border(1.0, p.accent.alpha(0.45))
            .child(
                row().w_full().h(30.0).px(12.0).center_y().gap(6.0)
                    .child(text("TeX").font(T::CHROME_SMALL).color(p.text_muted))
                    .child(el().grow(1.0))
                    .child(text("Enter to finish").font(T::CHROME_SMALL).color(p.text_faint)),
            )
            .child(row().w_full().px(14.0).pb(12.0).child(content));
    }
    let id = r.id.clone();
    let len = source.len();
    let root = document_key.to_owned();
    let shown = if source.trim().is_empty() {
        row().gap(8.0).center_y()
            .child(text("√x").font(rune::TextStyle::new(16.0, 400.0).family(rune::Family::Named("STIX Two Math".into())).lh(24.0)).color(p.text_muted))
            .child(text("Add a TeX equation").font(T::BODY).color(p.text_muted))
    } else {
        row().child(super::equation::view(&source, p))
    };
    let mut panel = row()
        .key(format!("equation-{}", r.id))
        .w_full()
        .min_h(48.0)
        .py(8.0)
        .px(12.0)
        .radius(6.0)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .on_press_tx(move |s: &mut S, tx| {
            lens(s).editor.selection = Some(Selection::caret(id.clone(), len));
            tx.focus(root.clone(), false);
            tx.instant();
        });
    panel = if source.trim().is_empty() {
        panel.fill(p.text.alpha(0.04)).center_y().child(shown)
    } else {
        panel.center().child(shown)
    };
    panel
}

/// Notion's breadcrumb block: the current page's ancestor path with page icons.
fn breadcrumb<S: 'static>(
    r: &Row,
    p: &Pal,
    image: &dyn Fn(&str, &str, f32) -> Option<El>,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let style = rune::TextStyle::new(14.0, 400.0).lh(21.0);
    let mut path = row().w_full().min_w(0.0).items_center().py(2.0);
    for (index, crumb) in r.crumbs.iter().enumerate() {
        if index > 0 {
            path = path.child(text("/").font(style).color(p.text_faint).px(6.0));
        }
        let mut item = row()
            .key(format!("breadcrumb-{}", crumb.id))
            .items_center()
            .gap(5.0)
            .h(24.0)
            .radius(4.0)
            .px(2.0)
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer);
        if let Some(icon) = crumb.icon.as_deref() {
            item = item.child(super::icon_view::icon_for(Some(icon), &crumb.id, 16.0, p, image));
        }
        item = item.child(text(crumb.title.clone()).font(style).color(p.text_muted).truncate());
        let id = crumb.id.clone();
        path = path.child(item.on_press_tx(move |s: &mut S, tx| {
            lens(s).editor.effects.push(EditorEffect::OpenPage {
                page_id: id.clone(),
                new_tab: tx.mods().cmd,
                background: false,
            });
            tx.instant();
        }));
    }
    path
}

/// Notion's web bookmark: a bordered card with the page title, two lines of description,
/// the site favicon and URL, and the site's cover picture on the right; the whole card opens
/// the link. The favicon and cover come from `format.bookmark_icon` / `format.bookmark_cover`
/// through the host's image hook.
fn bookmark<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    icon: Option<&crate::HostImage>,
    cover: Option<&crate::HostImage>,
) -> El {
    use notion_ui::icons;
    let title: String = r.segments.iter().map(|s| s.text.as_str()).collect();
    let Some(url) = r.url.clone() else {
        return row().w_full().h(44.0).px(12.0).gap(10.0).center_y().radius(6.0)
            .fill(p.text.alpha(0.04))
            .child(icons::ic(&icons::BOOKMARK, 18.0, p.text_muted))
            .child(text("Add a web bookmark").font(T::BODY).color(p.text_muted));
    };
    let host = host_of(&url);
    let display_title = if title.trim().is_empty() { host } else { title };
    let mut info = col().grow(1.0).min_w(0.0).gap(4.0).child(
        text(display_title)
            .font(rune::TextStyle::new(14.0, 500.0).lh(20.0))
            .color(p.text)
            .truncate(),
    );
    if let Some(description) = r.description.clone().filter(|d| !d.is_empty()) {
        info = info.child(
            text(description)
                .font(rune::TextStyle::new(12.0, 400.0).lh(16.0))
                .color(p.text_muted)
                .wrap()
                .max_lines(2),
        );
    }
    info = info.child(
        row().gap(6.0).pt(4.0).center_y()
            .child(site_icon(format!("bookmark-icon-{}", r.id), icon, 16.0, p))
            .child(text(url.clone()).font(rune::TextStyle::new(12.0, 400.0).lh(16.0)).color(p.text).truncate()),
    );
    let cover_el = match cover {
        Some(crate::HostImage::Ready(image)) => Some(
            el()
                .key(format!("bookmark-cover-{}", r.id))
                .w(BOOKMARK_COVER_WIDTH)
                .h(BOOKMARK_COVER_HEIGHT)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill),
        ),
        Some(crate::HostImage::Loading) => Some(
            el()
                .key(format!("bookmark-cover-{}", r.id))
                .w(BOOKMARK_COVER_WIDTH)
                .h(BOOKMARK_COVER_HEIGHT)
                .fill(p.hover),
        ),
        Some(crate::HostImage::Failed) | None => None,
    };
    row()
        .key(format!("bookmark-{}", r.id))
        .w_full()
        .radius(8.0)
        .clip_rounded(8.0)
        .border(1.0, p.border)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .child(col().grow(1.0).min_w(0.0).px(14.0).py(12.0).child(info))
        .children(cover_el)
        .on_press(move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenUrl(url.clone())))
}

/// Width and height of a web bookmark's cover preview on the right of its card.
const BOOKMARK_COVER_WIDTH: f32 = 190.0;
const BOOKMARK_COVER_HEIGHT: f32 = 112.0;

/// A site favicon in a square box, falling back to the generic globe while it loads,
/// fails, or the block has no icon.
fn site_icon(key: String, image: Option<&crate::HostImage>, size: f32, p: &Pal) -> El {
    use notion_ui::icons;
    let content = match image {
        Some(crate::HostImage::Ready(image)) => el()
            .key(key)
            .size(size, size)
            .radius(2.0)
            .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
        _ => icons::ic(&icons::GLOBE, (size - 3.0).max(10.0), p.text_muted),
    };
    row().size(size, size).center().child(content)
}

/// A generic embed block (an iframe like OpenStreetMap): a tidy card with the site's
/// favicon, its domain or title, the URL and an Open button; clicking opens the link.
fn embed_card<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    icon: Option<&crate::HostImage>,
) -> El {
    use notion_ui::icons;
    let Some(url) = r.url.clone() else {
        return row()
            .key(format!("embed-{}", r.id))
            .w_full()
            .h(48.0)
            .px(12.0)
            .gap(10.0)
            .center_y()
            .radius(8.0)
            .fill(p.text.alpha(0.04))
            .child(icons::ic(&icons::GLOBE, 18.0, p.text_muted))
            .child(text("Paste a link to embed").font(T::BODY).color(p.text_muted));
    };
    let host = host_of(&url);
    let stored_title: String = r.segments.iter().map(|s| s.text.as_str()).collect();
    let title = if stored_title.trim().is_empty() { host } else { stored_title };
    row()
        .key(format!("embed-{}", r.id))
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .radius(8.0)
        .border(1.0, p.border)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .child(site_icon(format!("embed-icon-{}", r.id), icon, 20.0, p))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(rune::TextStyle::new(14.0, 500.0).lh(20.0))
                        .color(p.text)
                        .truncate(),
                )
                .child(
                    text(url.clone())
                        .font(rune::TextStyle::new(12.0, 400.0).lh(16.0))
                        .color(p.text_muted)
                        .truncate(),
                ),
        )
        .child(
            row()
                .key(format!("embed-open-{}", r.id))
                .h(28.0)
                .px(10.0)
                .gap(5.0)
                .center_y()
                .radius(6.0)
                .fill(p.bg)
                .border(1.0, p.border)
                .child(text("Open").font(T::CHROME_SMALL).color(p.text))
                .child(icons::ic(&icons::ARROW_UP_RIGHT, 12.0, p.text_muted)),
        )
        .on_press(move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenUrl(url.clone())))
}

/// The host name of a URL without a scheme, user info, port or leading `www.`.
fn host_name(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?.trim();
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next().unwrap_or(host);
    let host = host.trim().trim_start_matches("www.").to_ascii_lowercase();
    (!host.is_empty() && host.contains('.')).then_some(host)
}

fn host_of(url: &str) -> String {
    host_name(url).unwrap_or_else(|| url.to_owned())
}

/// The favicon URL for a generic embed block's site: the host's favicon through Google's
/// public favicon service (which returns a small icon for most sites).
pub(crate) fn favicon_url(url: &str) -> Option<String> {
    let host = host_name(url)?;
    Some(format!("https://www.google.com/s2/favicons?domain={host}&sz=64"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_and_favicons_follow_embed_urls() {
        assert_eq!(host_of("https://www.openstreetmap.org/export/embed.html?bbox=1"), "openstreetmap.org");
        assert_eq!(host_of("https://example.com:8080/a?b=c"), "example.com");
        assert_eq!(host_of("http://user@sub.example.ch/path"), "sub.example.ch");
        assert_eq!(
            favicon_url("https://www.openstreetmap.org/export/embed.html"),
            Some("https://www.google.com/s2/favicons?domain=openstreetmap.org&sz=64".to_owned())
        );
        assert_eq!(favicon_url("not a url"), None);
    }
}
