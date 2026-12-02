//! Keep each container occurrence in one virtual row: backgrounds enclose all children,
//! while the flattened rows retain original block IDs for CRDT edits and navigation.
use super::*;

pub(super) fn groups(rows: &[Rc<Row>]) -> Vec<usize> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        result.push(index);
        index = rows[index].container_end.unwrap_or(index + 1);
    }
    result
}

pub(super) fn render(
    rows: &[Rc<Row>], index: usize, render_one: &impl Fn(usize) -> El,
    p: &Pal, selection: &Option<Selection>,
) -> El {
    let r = &rows[index];
    let end = r.container_end.unwrap_or(index + 1);
    let mut content = col().w_full();
    let mut child = index + 1;
    while child < end {
        content = content.child(if rows[child].container_end.is_some() {
            render(rows, child, render_one, p, selection)
        } else { render_one(child) });
        child = rows[child].container_end.unwrap_or(child + 1);
    }
    if r.kind == "callout" {
        return col().w_full().py(M::CALLOUT_GUTTER / 2.0).child(callout(r, content, p));
    }
    let active = rows[index + 1..end].iter().any(|r| match selection {
        Some(Selection::Text { block, .. }) => block == &r.id,
        Some(Selection::Cross { focus_block, .. }) => focus_block == &r.id,
        _ => false,
    });
    let border = p.notion_color("orange");
    let label = if r.kind == "transclusion_reference" { "Synced" } else { "Original" };
    let unavailable = index + 1 == end;
    // Notion: an orange 2 px frame while hovered or editing inside, no extra row.
    // The frame sits under the content and a little outside it, so text stays aligned.
    let frame = el().pin(Some(-8.0), Some(0.0), Some(-8.0), Some(0.0)).radius(6.0)
        .border(2.0, border)
        .group_opacity(if active { 1.0 } else { 0.0 }, 1.0);
    let mut panel = col().w_full().py(4.0).hover_group().child(frame);
    if unavailable {
        panel = panel.child(text("Loading synced content…").font(T::BODY).color(p.text_muted).padding(8.0));
    } else { panel = panel.child(content); }
    panel.child(
        row().pin(None, Some(-9.0), Some(2.0), None).px(6.0).h(18.0).center_y().radius(4.0)
            .fill(border)
            .group_opacity(if active { 1.0 } else { 0.0 }, 1.0)
            .child(text(label).font(T::CHROME_SMALL).color(rune::Color::WHITE)),
    )
}

/// Notion's callout (N1): 10 px radius, 12 px padding, a 24 px icon box nudged 7.5 px
/// down, 1 px border that is only visible for text-coloured callouts. The default
/// (gray) callout uses Notion's lighter primary gray, coloured ones the background tint.
pub(super) fn callout(r: &Row, content: El, p: &Pal) -> El {
    let background = r.block_color == "default" || r.block_color.ends_with("_background");
    let fill = match r.block_color.as_str() {
        "default" | "gray_background" => {
            p.notion_color("gray_background").mix(p.bg, if p.dark { 0.75 } else { 0.6 })
        }
        color if background => p.notion_color(color),
        _ => rune::Color::TRANSPARENT,
    };
    row().w_full().padding(M::CALLOUT_PADDING).radius(M::CALLOUT_RADIUS)
        .border(1.0, if background { rune::Color::TRANSPARENT } else { p.border })
        .fill(fill)
        .child(col().w(M::CALLOUT_ICON).pt(M::CALLOUT_ICON_TOP).child(
            text(r.icon.clone().unwrap_or_else(|| "💡".into()))
                .font(rune::TextStyle::new(M::CALLOUT_ICON_FONT, 400.0).lh(M::CALLOUT_ICON))
        ))
        .child(content.grow(1.0).min_w(0.0).pl(M::CALLOUT_GUTTER))
}
