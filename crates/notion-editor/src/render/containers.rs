//! Keep each container occurrence in one virtual row: backgrounds enclose all children,
//! while the flattened rows retain original block IDs for CRDT edits and navigation.
use super::*;

/// Toggle reveal: children fade and slide in quickly (collapsing is instant).
pub(super) const TOGGLE_IN: f32 = 0.14;
/// How fast a toggle's children grow open and shrink away.
const TOGGLE_SPRING: rune::Spring = rune::Spring::new(0.22, 0.0);

/// Per row: (inside an open toggle, inside the toggle just opened). Rows carry depth,
/// so a stack of open toggle ancestors is enough.
pub(super) fn toggle_scopes(rows: &[Rc<Row>], revealed: Option<&str>) -> Vec<(bool, bool)> {
    let mut stack: Vec<(usize, bool, bool)> = Vec::new(); // (depth, is toggle, is revealed)
    rows.iter()
        .map(|r| {
            while stack.last().is_some_and(|(depth, ..)| *depth >= r.depth) {
                stack.pop();
            }
            let inside = stack.iter().any(|(_, toggle, _)| *toggle);
            let fresh = stack.iter().any(|(_, _, revealed)| *revealed);
            stack.push((r.depth, r.kind == "toggle" || r.toggleable, revealed == Some(r.id.as_str())));
            (inside, fresh)
        })
        .collect()
}

/// The reveal transition for a row inside a toggle.
pub(super) fn reveal(el: El, fresh: bool) -> El {
    // Opening grows the rows open in the toggle's growth stack; closing removes them
    // at once (the rows below move up immediately, so a fading row would overlap them).
    let el = el
        .transition(rune::Transition::asymmetric(rune::Transition::opacity(), rune::Transition::none()))
        .transition_motion(
            rune::Curve::tween(TOGGLE_IN, rune::Easing::EASE_OUT),
            rune::Anim::INSTANT,
        );
    if fresh { el.enter_in_instant() } else { el }
}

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

pub(super) fn render(
    rows: &[Rc<Row>], index: usize, render_one: &impl Fn(usize) -> El,
    p: &Pal, selection: &Option<Selection>,
) -> El {
    let r = &rows[index];
    let end = group_end(r).unwrap_or(index + 1);
    let mut children = Vec::new();
    let mut child = index + 1;
    while child < end {
        children.push(if group_end(&rows[child]).is_some() {
            render(rows, child, render_one, p, selection)
        } else { render_one(child) });
        child = group_end(&rows[child]).unwrap_or(child + 1);
    }
    // Rows indent relative to their enclosing box; a box carries its own indent.
    let indent = r.depth.saturating_sub(r.base) as f32 * M::LIST_INDENT;
    if r.box_end.is_some() {
        let head = render_one(index);
        if r.kind == "callout" {
            return col().w_full().pl(indent).py(M::CALLOUT_GUTTER / 2.0)
                .child(callout(r, col().w_full().child(head).children(children), p));
        }
        // A quote with children: one bar along the quote and everything nested in it.
        return col().w_full().pl(indent)
            .child(el().pin(Some(indent), Some(M::BLOCK_PADDING_Y + 6.0), None, Some(M::BLOCK_PADDING_Y + 6.0))
                .w(M::QUOTE_BORDER).fill(quote_bar(r, p)))
            .child(head)
            .child(col().w_full().pl(M::QUOTE_BORDER + M::QUOTE_PADDING_LEFT).children(children));
    }
    if r.container_end.is_none() {
        // A toggle: the toggle row and its children in one growth stack, so the
        // children grow open (and shrink away) and the rows below glide along.
        return col()
            .key(format!("toggle-group-{}", r.id))
            .w_full()
            .growth(GrowthSpec { spring: TOGGLE_SPRING, ..GrowthSpec::default() })
            .child(render_one(index))
            .children(children);
    }
    let content = col().w_full().children(children);
    if r.kind == "callout" {
        return col().w_full().pl(indent).py(M::CALLOUT_GUTTER / 2.0).child(callout(r, content, p));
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
    let mut panel = col().w_full().pl(indent).py(4.0).hover_group().child(frame);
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

/// The quote's bar: the text colour, or the block's text colour when it has one.
pub(super) fn quote_bar(r: &Row, p: &Pal) -> rune::Color {
    if r.block_color != "default" && !r.block_color.ends_with("_background") {
        p.notion_color(&r.block_color)
    } else {
        p.text
    }
}
