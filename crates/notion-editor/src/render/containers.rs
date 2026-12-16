//! Keep each container occurrence in one virtual row: backgrounds enclose all children,
//! while the flattened rows retain original block IDs for CRDT edits and navigation.
use super::*;

/// Where a row's group (container or toggle with its children) ends, if it has one.
pub(super) fn group_end(r: &Row) -> Option<usize> {
    r.container_end.or(r.toggle_end).or(r.box_end)
}

pub(super) fn groups(rows: &[Rc<Row>]) -> Vec<usize> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        result.push(index);
        index = group_end(&rows[index]).unwrap_or(index + 1);
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render<S: 'static>(
    rows: &[Rc<Row>], index: usize, render_one: &impl Fn(usize) -> El,
    p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, selection: &Option<Selection>,
    icon: &dyn Fn(&Row) -> Option<El>,
    drag: &Option<crate::gutter::BlockDrag>,
    base_width: f32,
    resize: &Option<columns_view::Resize>,
    read_only: bool,
) -> El {
    let r = &rows[index];
    let end = group_end(r).unwrap_or(index + 1);
    if r.kind == "column_list" {
        return columns_view::render(
            rows, index, end, render_one, p, lens, selection, icon, drag, base_width, resize, read_only,
        );
    }
    let mut children = Vec::new();
    let mut child = index + 1;
    while child < end {
        children.push(if group_end(&rows[child]).is_some() {
            render(rows, child, render_one, p, lens, selection, icon, drag, base_width, resize, read_only)
        } else { render_one(child) });
        child = group_end(&rows[child]).unwrap_or(child + 1);
    }
    // Rows indent relative to their enclosing box; a box carries its own indent.
    let indent = r.depth.saturating_sub(r.base) as f32 * M::LIST_INDENT;
    let callout_box = |content| {
        let mut panel = col().key(format!("callout-box-{}", r.id))
            .w_full().padding(M::CALLOUT_MARGIN).pl(indent + M::CALLOUT_MARGIN)
            .child(callout(r, content, p, icon(r)));
        if matches!(selection, Some(Selection::Blocks(ids)) if ids.contains(&r.id)) {
            panel = panel.child(gutter_view::highlight(indent, M::CALLOUT_RADIUS + M::CALLOUT_MARGIN - 2.0, p));
        }
        if let Some(d) = drag.as_ref().filter(|d| d.target == r.id && d.source != r.id && d.side != crate::gutter::DropSide::Child) {
            let before = d.side == crate::gutter::DropSide::Before;
            panel = panel.child(el().key("block-drop-line").h(2.0).fill(p.accent)
                .pin(Some(indent), before.then_some(0.0), Some(0.0), (!before).then_some(0.0)));
        }
        panel
    };
    if r.box_end.is_some() {
        let head = render_one(index);
        if r.kind == "callout" {
            return callout_box(col().w_full().child(head).children(children));
        }
        // A quote with children: one bar along the quote and everything nested in it.
        return col().w_full().pl(indent)
            .child(el().pin(Some(indent), Some(M::BLOCK_PADDING_Y + 6.0), None, Some(M::BLOCK_PADDING_Y + 6.0))
                .w(M::QUOTE_BORDER).fill(quote_bar(r, p)))
            .child(head)
            .child(col().w_full().pl(M::QUOTE_BORDER + M::QUOTE_PADDING_LEFT).children(children));
    }
    if r.container_end.is_none() {
        // A toggle: the toggle row and its children; opening and closing is instant.
        return col()
            .key(format!("toggle-group-{}", r.id))
            .w_full()
            .child(render_one(index))
            .children(children);
    }
    let content = col().w_full().children(children);
    if r.kind == "callout" {
        return callout_box(content);
    }
    // The caret inside shows the toolbar (not the frame), like Notion.
    let active = rows[index + 1..end].iter().any(|r| match selection {
        Some(Selection::Text { block, .. }) => block == &r.id,
        Some(Selection::Cross { focus_block, .. }) => focus_block == &r.id,
        _ => false,
    });
    let unavailable = index + 1 == end;
    let mut panel = col().w_full().pl(indent).py(4.0);
    if unavailable {
        panel = panel.child(text("Loading synced content…").font(T::BODY).color(p.text_muted).padding(8.0));
    } else { panel = panel.child(content); }
    let key = format!("synced-{}-{index}", r.id);
    let toolbar = synced_toolbar(r, &key, p, lens).group_opacity(if active { 1.0 } else { 0.0 }, 1.0);
    panel.children(synced_frame(&key, toolbar, p))
}

/// Notion's synced block toolbar above the block's top right: where the content comes from
/// (a reference opens its original's page) and "Copy synced block".
fn synced_toolbar<S: 'static>(r: &Row, key: &str, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>) -> El {
    use notion_ui::icons;
    let origin = r.sync.clone();
    let mut bar = row().key(format!("{key}-toolbar")).h(32.0).px(3.0).gap(2.0).center_y().radius(6.0)
        .fill(p.bg).border(1.0, p.border).shadow(3.0, 10.0, p.shadow).raise();
    let source = match &origin {
        Some(o) if r.kind == "transclusion_reference" => {
            let title = if o.page_title.is_empty() { "another page".to_owned() } else { o.page_title.clone() };
            let page = o.page.clone();
            let mut source = row().key(format!("{key}-source")).h(26.0).px(6.0).gap(6.0).center_y().radius(4.0)
                .child(icons::ic(&icons::ARROW_UP_RIGHT, 14.0, p.text_muted))
                .child(text(format!("Synced from {title}")).font(T::CHROME).color(p.text_muted).truncate().max_w(260.0));
            if let Some(page) = page {
                source = source.hover_fill(p.hover).cursor(rune::Cursor::Pointer).help("Open the original")
                    .on_press_tx({
                        let page = page.clone();
                        move |s: &mut S, tx| {
                            lens(s).editor.effects.push(EditorEffect::OpenPage { page_id: page.clone(), new_tab: tx.mods().cmd, background: false });
                        }
                    })
                    .on_middle_press({
                        move |s: &mut S, tx| {
                            lens(s).editor.effects.push(EditorEffect::OpenPage { page_id: page.clone(), new_tab: true, background: true });
                            tx.instant();
                        }
                    });
            }
            source
        }
        _ => row().h(26.0).px(6.0).center_y()
            .child(text("Original synced block").font(T::CHROME).color(p.text_muted)),
    };
    bar = bar.child(source);
    if let Some(origin) = origin {
        let container = origin.container;
        bar = bar
            .child(el().w(1.0).h(16.0).fill(p.border))
            .child(
                notion_ui::widgets::icon_button(p, "Copy synced block", icons::ic(&icons::COPY, 15.0, p.text_muted),
                    move |s: &mut S, tx| { crate::input::copy_synced(lens(s), &container, tx); })
                    .key(format!("{key}-copy"))
                    .size(26.0, 26.0),
            );
    }
    bar
}

/// The synced block's frame: a thin, rounded blue outline with the toolbar, only while the
/// pointer is near the block's edge (or on the toolbar). Four bands along the outline (10 pt
/// wide, centred on it) share one hover group, so hovering the content leaves it hidden. Each
/// band shows its own piece of one rounded outline, clipped to the band: the top and bottom
/// bands run the full width (corners included), the side bands fill in between, so no part is
/// drawn twice.
fn synced_frame(key: &str, toolbar: El, p: &Pal) -> Vec<El> {
    const BAND: f32 = 10.0;
    const LINE: f32 = 1.5;
    const RADIUS: f32 = 8.0;
    // The outline's distance from the panel: outside it left and right, inside its 4 pt
    // vertical padding top and bottom, so the gap to the content is about the same all round.
    const SIDE: f32 = 12.0;
    const INSET_Y: f32 = 4.0;
    let half = BAND / 2.0;
    let color = p.accent.alpha(0.5);
    // A piece of the outline: the band's clip shows only the part along this band.
    let piece = || el().radius(RADIUS).border(LINE, color);
    let clipped = |piece: El| el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_rounded(0.0)
        .group_opacity(0.0, 1.0).child(piece);
    let shared = format!("{key}-edge");
    let band = || el().hover_group_shared(shared.clone());
    let tall = 4.0 * RADIUS;
    vec![
        // Top, with the toolbar resting just above the outline at its right end.
        band().pin(Some(-SIDE - half), Some(INSET_Y - half), Some(-SIDE - half), None).h(BAND)
            .child(clipped(piece().pin(Some(half), Some(half), Some(half), None).h(tall)))
            .child(el().pin(None, None, Some(half), Some(BAND - 1.0)).child(toolbar)),
        band().pin(Some(-SIDE - half), None, Some(-SIDE - half), Some(INSET_Y - half)).h(BAND)
            .child(clipped(piece().pin(Some(half), None, Some(half), Some(half)).h(tall))),
        band().pin(Some(-SIDE - half), Some(INSET_Y + half), None, Some(INSET_Y + half)).w(BAND)
            .child(clipped(piece().pin(Some(half), Some(-BAND), None, Some(-BAND)).w(tall))),
        band().pin(None, Some(INSET_Y + half), Some(-SIDE - half), Some(INSET_Y + half)).w(BAND)
            .child(clipped(piece().pin(None, Some(-BAND), Some(half), Some(-BAND)).w(tall))),
    ]
}

/// Rune paints borders over the fill, so reserve the CSS border in the layout too.
const INNER: f32 = M::CALLOUT_BORDER + M::CALLOUT_PADDING;

/// Distance from the column to the text, also used to keep the gutter stationary.
pub(super) fn inset(icon: bool) -> f32 {
    M::CALLOUT_MARGIN + INNER + if icon { M::CALLOUT_ICON + M::CALLOUT_GUTTER } else { 0.0 }
}

/// Notion's callout (N1): 10 px radius, 12 px padding, a 24 px icon box nudged 7.5 px
/// down, 1 px border. Background-coloured callouts use their tint without a border;
/// the default (no background) and text-coloured callouts are transparent with the
/// theme border. The icon comes from `icon_view::callout_icon` (none once removed).
fn callout(r: &Row, content: El, p: &Pal, icon: Option<El>) -> El {
    let gap = if r.icon.is_some() { M::CALLOUT_GUTTER } else { 0.0 };
    let (fill, border) = callout_colors(&r.block_color, p);
    row().key(format!("callout-surface-{}", r.id)).w_full().padding(INNER).gap(gap)
        .radius(M::CALLOUT_RADIUS).hover_group_pointer()
        .border(M::CALLOUT_BORDER, border)
        .fill(fill)
        .children(icon)
        .child(content.grow(1.0).shrink().min_w(0.0))
}

fn callout_colors(block_color: &str, p: &Pal) -> (rune::Color, rune::Color) {
    let background = block_color.ends_with("_background");
    let fill = match block_color {
        "default" => rune::Color::TRANSPARENT,
        "gray_background" => {
            if p.dark { p.notion_color("gray_background").mix(p.bg, 0.75) }
            else { rune::color::hex("#f9f8f7").unwrap() }
        }
        color if background => p.notion_color(color),
        _ => rune::Color::TRANSPARENT,
    };
    let border = if background { rune::Color::TRANSPARENT } else { p.border };
    (fill, border)
}

/// The quote's bar: the text colour, or the block's text colour when it has one.
pub(super) fn quote_bar(r: &Row, p: &Pal) -> rune::Color {
    if r.block_color != "default" && !r.block_color.ends_with("_background") {
        p.notion_color(&r.block_color)
    } else {
        p.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callout_without_background_is_transparent_with_a_border() {
        for dark in [false, true] {
            let p = Pal::new(dark);
            let (fill, border) = callout_colors("default", &p);
            assert_eq!(fill, rune::Color::TRANSPARENT);
            assert_eq!(border, p.border);
            let (fill, border) = callout_colors("red", &p);
            assert_eq!(fill, rune::Color::TRANSPARENT);
            assert_eq!(border, p.border);
            let (fill, border) = callout_colors("teal_background", &p);
            assert_eq!(fill, p.notion_color("teal_background"));
            assert_eq!(border, rune::Color::TRANSPARENT);
            let (fill, _) = callout_colors("gray_background", &p);
            assert_ne!(fill, rune::Color::TRANSPARENT);
        }
    }
}
