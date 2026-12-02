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
        let state = lens(s);
        if state.editor.drag_point.is_none() {
            return;
        }
        let Some((anchor_block, anchor)) = state.editor.drag_anchor.clone() else {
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
                .find(|key| ids.iter().any(|id| id == key))
                .map(str::to_owned)
        });
        let Some(target) = target else {
            return;
        };
        // Leaving the anchor block selects whole blocks (like Notion), not text.
        if target != anchor_block {
            if let Some(ids) = crate::input::block_range(&state, &anchor_block, &target) {
                state.editor.selection = Some(Selection::Blocks(ids));
                tx.instant();
                return;
            }
        }
        tx.text_offset_at(
            format!("text-{target}"),
            point[0],
            point[1],
            move |s: &mut S, hit, tx| {
                let Some(at) = hit else {
                    return;
                };
                let state = lens(s);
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
                state.editor.selection = Some(if anchor_block == target {
                    Selection::Text {
                        block: target,
                        anchor,
                        focus: at,
                    }
                } else {
                    Selection::Cross {
                        anchor_block,
                        anchor,
                        focus_block: target,
                        focus: at,
                    }
                });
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
    let id = r.id.clone();
    let root = document_key.to_owned();
    let is_text = matches!(
        r.kind.as_str(),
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
            | "callout"
    );
    let mut content = rich_text(&r.segments, placeholder, style, p).key(text_key.clone());
    if r.block_color != "default"
        && !r.block_color.ends_with("_background")
        && r.segments.iter().any(|s| !s.text.is_empty())
    {
        content = content.color(p.notion_color(&r.block_color));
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
    if is_text {
        content = content
            .drag_threshold(0.0)
            .on_drag(move |s: &mut S, drag, tx| {
                if drag.cancelled() || drag.phase == rune::Phase::Up {
                    lens(s).editor.drag_point = None;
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
                if phase == rune::Phase::Down {
                    lens(s).editor.table_cell = None;
                    lens(s).editor.table_range = None;
                    tx.focus(root.clone(), false);
                }
                tx.text_flow(key, move |s: &mut S, flow, tx| {
                    let Some(flow) = flow else {
                        return;
                    };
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
                    // ⌘-click on a link or page mention opens it in a new tab.
                    if phase == rune::Phase::Down && cmd {
                        if let Some(effect) = link_effect(state.records, &block, at) {
                            state.editor.effects.push(effect);
                            tx.instant();
                            return;
                        }
                    }
                    let (anchor, focus) = if phase == rune::Phase::Down && clicks >= 3 {
                        (0, visible.len())
                    } else if phase == rune::Phase::Down && clicks == 2 {
                        let left = visible[..at]
                            .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                            .map(|i| i + visible[i..].chars().next().unwrap().len_utf8())
                            .unwrap_or(0);
                        let right = visible[at..]
                            .find(|c: char| !c.is_alphanumeric() && c != '_')
                            .map(|i| at + i)
                            .unwrap_or(visible.len());
                        (left, right)
                    } else if phase == rune::Phase::Move {
                        match &state.editor.selection {
                            Some(Selection::Text {
                                block: current,
                                anchor,
                                ..
                            }) if current == &block => (*anchor, at),
                            _ => (at, at),
                        }
                    } else {
                        (at, at)
                    };
                    state.editor.selection = Some(Selection::Text {
                        block,
                        anchor,
                        focus,
                    });
                    if phase == rune::Phase::Down {
                        if let Some(Selection::Text { block, anchor, .. }) = &state.editor.selection
                        {
                            state.editor.drag_anchor = Some((block.clone(), *anchor));
                        }
                    }
                    state.editor.goal_x = None;
                    if phase == rune::Phase::Down {
                        state.editor.select_all_armed = false;
                        state.editor.typing_marks.clear();
                    }
                    tx.instant();
                });
            });
    }
    let mut wrapper = row().grow(1.0).shrink().child(content);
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
    if let Some(Selection::Blocks(ids)) = selection {
        if ids.contains(&r.id) {
            wrapper = wrapper.fill(p.selection).radius(3.0);
        }
    }
    wrapper
}

/// The open action for a link or page mention at text offset `at` (new tab).
fn link_effect(records: &notion_model::RecordMap, block: &str, at: usize) -> Option<crate::EditorEffect> {
    let spans = records.block(block)?.crdt().ok()?.spans();
    let span = spans.iter().find(|span| {
        matches!(span.mark, notion_model::Mark::Link(_) | notion_model::Mark::Page { .. })
            && span.range.start <= at
            && at <= span.range.end
            && span.range.start < span.range.end
    })?;
    Some(match &span.mark {
        notion_model::Mark::Page { id, .. } => crate::EditorEffect::OpenPage { page_id: id.clone(), new_tab: true },
        notion_model::Mark::Link(url) => match notion_page_id(url) {
            Some(id) => crate::EditorEffect::OpenPage { page_id: id, new_tab: true },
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
