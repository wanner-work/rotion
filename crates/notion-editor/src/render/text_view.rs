//! Text painting, hit testing and drag selection.
use super::*;

pub(crate) fn pick_drag<S: 'static>(
    tx: &mut rune::Tx,
    root: String,
    point: [f32; 2],
    lens: fn(&mut S) -> EditorMut<'_>,
) {
    tx.elements_at_in(root, point[0], point[1], move |s: &mut S, picked, tx| {
        let target = picked
            .iter()
            .filter_map(|p| p.key())
            .find_map(|key| key.strip_prefix("text-").map(str::to_owned));
        let mut state = lens(s);
        if state.editor.drag_point.is_none() {
            return;
        }
        let Some(drag) = state.editor.drag_anchor.clone() else {
            return;
        };
        let target = target.or_else(|| {
            let ids = visible_ids(
                state.records,
                state.editor.page_id(),
                &state.env.toggles_open,
            );
            picked
                .iter()
                .filter_map(|p| p.key())
                .map(|key| key.rsplit_once(":row:").and_then(|(_, row)| row.rsplit_once(':'))
                    .map_or(key, |(id, _)| id))
                .find(|key| ids.iter().any(|id| id == key))
                .map(str::to_owned)
        });
        let Some(target) = target else {
            return;
        };
        // Paragraph drags need no hit offset. Character and word drags do,
        // even across rows. Non-text targets have no caret to hit.
        if target != drag.block && state.records.block(&target).is_some_and(|b|
            !is_text_kind(b.block_type()) && target != state.editor.page_id())
        {
            crate::input::select_range(&mut state, &drag.block, &target);
            tx.instant();
            return;
        }
        if drag.clicks >= 3 {
            crate::input::extend_text_drag(&mut state, target, 0);
            tx.instant();
            return;
        }
        tx.text_offset_at(
            format!("text-{target}"),
            point[0],
            point[1],
            move |s: &mut S, hit, tx| {
                let Some(at) = hit else {
                    return;
                };
                let mut state = lens(s);
                if state.editor.drag_point.is_none() {
                    return;
                }
                let text = state
                    .records
                    .block(&target)
                    .and_then(|b| b.crdt().ok())
                    .map(|t| t.visible_text())
                    .unwrap_or_default();
                let at = crate::input::boundary(
                    &text,
                    model_offset(state.editor, state.records, &target, at),
                );
                crate::input::extend_text_drag(&mut state, target, at);
                tx.instant();
            },
        );
    });
}

thread_local! {
    /// The caret's place in its block and which block it is in (one caret per window).
    static CARET: (rune::Live<[f32; 2]>, std::cell::RefCell<Option<String>>, std::cell::Cell<u64>) =
        (rune::Live::new([0.0, 0.0]), std::cell::RefCell::new(None), std::cell::Cell::new(0));
}

/// Seconds the caret stays solid after the last keystroke or move before it blinks.
const CARET_BLINK_COOLDOWN: f64 = 0.6;

pub(super) fn editable_text<S: 'static>(
    r: &Row,
    placeholder: &str,
    style: rune::TextStyle,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    selection: &Option<Selection>,
    layout: Option<&rune::text::TextLayout>,
    scale: f32,
    document_key: &str,
) -> El {
    let text_key = format!("text-{}", r.id);
    let is_text = is_text_kind(&r.kind);
    let nowrap = r.kind == "code" && !r.code_wrap;
    let mut content = rich_text_wrapped(&r.segments, placeholder, style, p, !nowrap).key(text_key.clone());
    let ink = if r.block_color != "default" && !r.block_color.ends_with("_background") {
        Some(r.block_color.as_str())
    } else {
        r.callout_ink.as_deref()
    };
    if let Some(color) = ink.filter(|_| r.segments.iter().any(|s| !s.text.is_empty())) {
        content = content.color(p.notion_color(color));
    }
    if r.kind == "to_do" && r.checked {
        content = content.color(p.text_muted);
    }
    let selected = match selection {
        Some(Selection::Text {
            block,
            anchor,
            focus,
        }) if block == &r.id => Some((*anchor, *focus)),
        _ => None,
    };
    if let Some((a, b)) = selected {
        if a != b {
            content = content.text_highlights([rune::TextHighlight::new(
                model_to_display(r, a.min(b))..model_to_display(r, a.max(b)),
                p.text_selection,
            )]);
        }
    }
    if !r.find.is_empty() {
        content = content.text_highlights(super::find::marks(r, None, p));
    }
    if is_text {
        content = content
            .drag_threshold(0.0)
            .on_drag(text_drag(&r.id, document_key, lens))
            .on_middle_press(text_middle_press(&r.id, lens));
    }
    // Code blocks without code_wrap keep their natural line width inside a horizontal
    // scroller; wrapping text fills the remaining line instead.
    let mut wrapper = if nowrap {
        row().child(content)
    } else {
        row().grow(1.0).shrink().child(content)
    };
    if let (Some((_, focus)), Some(layout)) = (selected, layout) {
        let rect = layout.view().caret(
            model_to_display(r, focus),
            rune::text::parley::Affinity::Downstream,
            scale,
        );
        // Smooth caret (like VS Code's "smooth caret animation"): the caret glides to its
        // new place on a short eased tween through a live offset, independent of the
        // commit's own (instant) motion. Moving to another block lands at once.
        // Its height is about three quarters of the line, centred like Notion's.
        let line = ((rect.y1 - rect.y0) as f32 / scale).max(1.0);
        let height = (line * 0.76).round().max(1.0);
        let target = [rect.x0 as f32 / scale, rect.y0 as f32 / scale + (line - height) / 2.0];
        let (binding, moves) = CARET.with(|(live, block, moves)| {
            let mut block = block.borrow_mut();
            let changed = if block.as_deref() == Some(r.id.as_str()) {
                live.set(target)
            } else {
                *block = Some(r.id.clone());
                live.snap(target);
                true
            };
            if changed {
                moves.set(moves.get().wrapping_add(1));
            }
            (live.smooth_with(rune::Curve::tween(0.09, rune::Easing::EASE_OUT)), moves.get())
        });
        // No blinking while typing or moving: every move remounts the blink track, which
        // holds the caret solid for a cooldown before it starts to blink again.
        wrapper = wrapper.child(
            el().key(format!("caret-{}", r.id))
                .absolute(0.0, 0.0)
                .live_offset(binding)
                .size(1.5, height)
                .child(
                    el().key(format!("caret-blink-{}-{moves}", r.id))
                        .w_full()
                        .h_full()
                        .fill(p.caret)
                        .transition(rune::Transition::none())
                        .looping(rune::LoopSpec::opacity(1.06, CARET_BLINK_COOLDOWN, 1.0, 0.0)),
                ),
        );
        // The IME anchor stays at the caret's true place (composition window, accents).
        wrapper = wrapper.child(
            el().key(format!("ime-anchor-{}", r.id))
                .absolute(target[0], target[1])
                .size(1.0, height)
                .ime_cursor(),
        );
    }
    wrapper
}

/// Blocks whose text takes the caret on a click.
pub(super) fn is_text_kind(kind: &str) -> bool {
    matches!(
        kind,
        "page_title"
            | "text"
            | "header"
            | "sub_header"
            | "sub_sub_header"
            | "header_4"
            | "bulleted_list"
            | "numbered_list"
            | "to_do"
            | "toggle"
            | "quote"
            | "code"
            | "equation"
            | "callout"
    )
}

/// Caret placement and drag selection for a text block's text. The text itself
/// and the block's whole hover area (padding, the space right of short lines)
/// use it, so a click lands wherever the gutter handle shows.
pub(super) fn text_drag<S: 'static>(
    block_id: &str,
    document_key: &str,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> impl Fn(&mut S, &mut rune::Drag, &mut rune::Tx) + 'static {
    let id = block_id.to_owned();
    let text_key = format!("text-{id}");
    let root = document_key.to_owned();
    move |s: &mut S, drag, tx| {
        if drag.cancelled() || drag.phase == rune::Phase::Up {
            lens(s).editor.drag_point = None;
            lens(s).editor.drag_anchor = None;
            return;
        }
        if drag.phase == rune::Phase::Down && tx.mods().shift
            && crate::input::select_click(lens(s), &id, tx.mods().cmd)
        {
            tx.focus(root.clone(), false);
            tx.instant();
            return;
        }
        let point = drag.window_point();
        lens(s).editor.drag_point = Some(point);
        tx.wake_after(std::time::Duration::from_millis(16));
        let phase = drag.phase;
        let mut clicks = drag.clicks;
        if phase == rune::Phase::Down {
            let now = tx.clock();
            let editor = &mut lens(s).editor;
            let run = match &editor.last_press {
                Some((block, at, p, n))
                    if block == &id
                        && now - at < 0.5
                        && (p[0] - point[0]).abs() < 5.0
                        && (p[1] - point[1]).abs() < 5.0 => n + 1,
                _ => 1,
            };
            editor.last_press = Some((id.clone(), now, point, run));
            clicks = clicks.max(run);
        }
        if phase == rune::Phase::Move
            && (drag.y < 0.0 || drag.y > drag.h || drag.x < 0.0 || drag.x > drag.w)
        {
            pick_drag(tx, root.clone(), point, lens);
            return;
        }
        let block = id.clone();
        let key = text_key.clone();
        let cmd = tx.mods().cmd;
        let shift = tx.mods().shift;
        if phase == rune::Phase::Down {
            lens(s).editor.code_menu = None;
            lens(s).editor.table_cell = None;
            lens(s).editor.table_range = None;
            tx.focus(root.clone(), false);
        }
        tx.text_flow(key, move |s: &mut S, flow, tx| {
            let Some(flow) = flow else {
                return;
            };
            let mut state = lens(s);
            let visible = state
                .records
                .block(&block)
                .and_then(|b| b.crdt().ok())
                .map(|v| v.visible_text())
                .unwrap_or_default();
            let hit = flow.layout.view().hit(
                (point[0] - flow.origin[0]) * flow.scale,
                (point[1] - flow.origin[1]) * flow.scale,
            );
            let at = crate::input::boundary(
                &visible,
                model_offset(state.editor, state.records, &block, hit.index),
            );
            // ⌘-click on a link or page mention opens it in a new tab.
            if phase == rune::Phase::Down && cmd {
                if let Some(effect) = link_effect(state.records, &block, at, false) {
                    state.editor.effects.push(effect);
                    tx.instant();
                    return;
                }
            }
            if phase == rune::Phase::Down {
                let kind = state.records.block(&block).map(|b| b.block_type().to_owned()).unwrap_or_default();
                let how = match clicks { 1 => "Clicked", 2 => "Double-clicked", _ => "Triple-clicked" };
                let len = visible.chars().count();
                let short = crate::input::short_id(&block);
                state.editor.note_activity(format!("{how} into {kind} block {short} at {at} of {len}"));
                if shift && let Some(Selection::Text { block: origin, anchor, .. }) = &state.editor.selection
                    && origin == &block
                {
                    let anchor = crate::input::boundary(&visible, *anchor);
                    crate::input::begin_text_drag(&mut state, block.clone(), anchor, 1);
                    crate::input::extend_text_drag(&mut state, block, at);
                } else {
                    crate::input::begin_text_drag(&mut state, block, at, clicks);
                }
            } else {
                crate::input::extend_text_drag(&mut state, block, at);
            }
            state.editor.goal_x = None;
            if phase == rune::Phase::Down {
                state.editor.select_all_armed = false;
                state.editor.typing_marks.clear();
            }
            tx.instant();
        });
    }
}

/// A middle click on a link or page mention opens it in a background tab; an
/// external link opens in the browser. Elsewhere in the text it does nothing.
fn text_middle_press<S: 'static>(
    block_id: &str,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> impl Fn(&mut S, &mut rune::Tx) + 'static {
    let id = block_id.to_owned();
    let text_key = format!("text-{id}");
    move |_s: &mut S, tx| {
        let Some(press) = tx.press_point() else { return };
        let point = [press.window_x, press.window_y];
        let block = id.clone();
        tx.text_flow(text_key.clone(), move |s: &mut S, flow, tx| {
            let Some(flow) = flow else { return };
            let state = lens(s);
            let visible = state
                .records
                .block(&block)
                .and_then(|b| b.crdt().ok())
                .map(|v| v.visible_text())
                .unwrap_or_default();
            let hit = flow.layout.view().hit(
                (point[0] - flow.origin[0]) * flow.scale,
                (point[1] - flow.origin[1]) * flow.scale,
            );
            let at = crate::input::boundary(
                &visible,
                model_offset(state.editor, state.records, &block, hit.index),
            );
            if let Some(effect) = link_effect(state.records, &block, at, true) {
                state.editor.effects.push(effect);
                tx.instant();
            }
        });
    }
}

/// The open action for a link or page mention at text offset `at`: a new tab, or a
/// background tab when `background`.
fn link_effect(records: &notion_model::RecordMap, block: &str, at: usize, background: bool) -> Option<crate::EditorEffect> {
    let spans = records.block(block)?.crdt().ok()?.spans();
    let span = spans.iter().find(|span| {
        matches!(span.mark, notion_model::Mark::Link(_) | notion_model::Mark::Page { .. })
            && span.range.start <= at
            && at <= span.range.end
            && span.range.start < span.range.end
    })?;
    Some(match &span.mark {
        notion_model::Mark::Page { id, .. } => crate::EditorEffect::OpenPage { page_id: id.clone(), new_tab: true, background },
        notion_model::Mark::Link(url) => match notion_page_id(url) {
            Some(id) => crate::EditorEffect::OpenPage { page_id: id, new_tab: true, background },
            None => crate::EditorEffect::OpenUrl(url.clone()),
        },
        _ => return None,
    })
}

/// The page id of a Notion URL (`…/Title-<32 hex>` or `/<32 hex>`, also `#<id>`), dashed.
pub(crate) fn notion_page_id(url: &str) -> Option<String> {
    let is_notion = url.starts_with('/')
        || ["notion.so", "notion.site", "notion.com"].iter().any(|host| url.contains(host));
    if !is_notion {
        return None;
    }
    let path = url.split(['?']).next().unwrap_or(url);
    let tail = path.rsplit(['/', '-', '#']).find(|part| !part.is_empty())?;
    let hex: String = tail.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let h = hex.to_ascii_lowercase();
    Some(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

#[cfg(test)]
mod link_tests {
    #[test]
    fn notion_urls_resolve_to_page_ids() {
        assert_eq!(
            super::notion_page_id("https://www.notion.so/team/Startseite-3d6fd86de1ea80548989c6b8ea9056c7").as_deref(),
            Some("3d6fd86d-e1ea-8054-8989-c6b8ea9056c7")
        );
        assert_eq!(super::notion_page_id("/3d6fd86de1ea80548989c6b8ea9056c7").as_deref(), Some("3d6fd86d-e1ea-8054-8989-c6b8ea9056c7"));
        assert_eq!(super::notion_page_id("https://example.org/3d6fd86de1ea80548989c6b8ea9056c7"), None);
        assert_eq!(super::notion_page_id("https://notion.so/pricing"), None);
    }
}
