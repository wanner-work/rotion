//! Mouse selection granularity and atomic multi-block replacements.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug)]
pub(crate) struct TextDrag {
    pub block: String,
    start: usize,
    end: usize,
    pub clicks: u32,
}

/// UAX #29 boundaries, including punctuation/whitespace segments. Offsets are
/// UTF-8 bytes, like the CRDT and text hit tester. At EOF use the final segment.
fn word_range(text: &str, at: usize) -> std::ops::Range<usize> {
    let at = boundary(text, at);
    text.split_word_bound_indices()
        .find(|(start, part)| at < start + part.len())
        .map(|(start, part)| start..start + part.len())
        .unwrap_or_else(|| {
            text.split_word_bound_indices()
                .next_back()
                .map(|(start, _)| start..text.len())
                .unwrap_or(0..0)
        })
}

pub(crate) fn begin_text_drag(state: &mut EditorMut<'_>, block: String, at: usize, clicks: u32) {
    let body = text(state, &block);
    let range = if clicks >= 3 {
        0..body.len()
    } else if clicks == 2 {
        word_range(&body, at)
    } else {
        at..at
    };
    state.editor.selection = Some(Selection::Text {
        block: block.clone(),
        anchor: range.start,
        focus: range.end,
    });
    state.editor.drag_anchor = Some(TextDrag {
        block,
        start: range.start,
        end: range.end,
        clicks,
    });
}

pub(crate) fn extend_text_drag(state: &mut EditorMut<'_>, target: String, at: usize) {
    let Some(drag) = state.editor.drag_anchor.clone() else {
        return;
    };
    if drag.clicks == 1 && target != drag.block {
        if let Some(ids) = block_range(state, &drag.block, &target) {
            state.editor.selection = Some(Selection::Blocks(ids));
        }
        return;
    }
    let backwards = if target == drag.block {
        at < drag.start
    } else {
        let ids = crate::render::visible_ids(
            state.records,
            state.editor.page_id(),
            &state.env.toggles_open,
        );
        let Some(a) = ids.iter().position(|id| id == &drag.block) else {
            return;
        };
        let Some(f) = ids.iter().position(|id| id == &target) else {
            return;
        };
        f < a
    };
    let (anchor, focus) = if drag.clicks >= 3 {
        // Paragraph-granular text selection, never a structural block selection:
        // typing, paste and Backspace must use the ordinary text replacement path.
        if backwards {
            (drag.end, 0)
        } else {
            (drag.start, text(state, &target).len())
        }
    } else if drag.clicks == 2 {
        let range = word_range(&text(state, &target), at);
        if backwards {
            (drag.end, range.start)
        } else {
            (drag.start, range.end)
        }
    } else {
        (drag.start, at)
    };
    state.editor.selection = Some(if target == drag.block {
        Selection::Text {
            block: target,
            anchor,
            focus,
        }
    } else {
        Selection::Cross {
            anchor_block: drag.block,
            anchor,
            focus_block: target,
            focus,
        }
    });
}
pub(super) fn enter_cross(state: &mut EditorMut<'_>, selection: Selection, now: f64) {
    let mut staged = state.records.clone();
    let mut temporary = crate::Editor::new(state.editor.page_id());
    temporary.selection = Some(selection.clone());
    {
        let mut edit = EditorMut {
            editor: &mut temporary,
            records: &mut staged,
            env: state.env.clone(),
        };
        replace_cross(&mut edit, selection.clone(), "", now);
    }
    let Some(Selection::Text { block, focus, .. }) = temporary.selection.clone() else {
        for effect in temporary.drain_effects() {
            if let EditorEffect::Toast(message) = effect {
                state.editor.effects.push(EditorEffect::Toast(message));
            }
        }
        return;
    };
    let Some(previous) = temporary.undo.pop() else {
        return;
    };
    let action = actions::enter(
        &staged,
        &state.env.ctx,
        &block,
        focus,
        state.env.toggles_open.contains(&block),
    );
    match action {
        Ok(action) => {
            if let Err(error) = action.apply(&mut staged) {
                state
                    .editor
                    .effects
                    .push(EditorEffect::Toast(error.to_string()));
                return;
            }
            let after = match &action.caret {
                CaretHint::Text { block_id, offset } => {
                    Some(Selection::caret(block_id.clone(), *offset))
                }
                _ => {
                    state.editor.effects.push(EditorEffect::Toast(
                        "Cannot split the selection here".into(),
                    ));
                    return;
                }
            };
            let mut transactions = Vec::new();
            for effect in temporary.drain_effects() {
                if let EditorEffect::Commit {
                    transactions: old, ..
                } = effect
                {
                    transactions.extend(old);
                }
            }
            transactions.extend(action.transactions().cloned());
            let mut inverse = action.inverse;
            inverse.extend(previous.ops);
            *state.records = staged;
            state.editor.invalidate_structure();
            state.editor.undo.push(History {
                ops: inverse,
                before: Some(selection),
                after: after.clone(),
                time: now,
                typing: false,
            });
            state.editor.redo.clear();
            state.editor.selection = after;
            state.editor.effects.push(EditorEffect::Commit {
                transactions,
                flush_now: true,
            });
        }
        Err(error) => state
            .editor
            .effects
            .push(EditorEffect::Toast(error.to_string())),
    }
}

pub(super) fn enter_selection(state: &mut EditorMut<'_>, id: &str, a: usize, b: usize, now: f64) {
    let mut staged = state.records.clone();
    let ctx = &state.env.ctx;
    let mut transactions = Vec::new();
    let mut inverse = Vec::new();
    let result: notion_model::Result<CaretHint> = (|| {
        let action = actions::delete_range(&staged, ctx, id, a.min(b)..a.max(b))?;
        stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        let action = actions::enter(
            &staged,
            ctx,
            id,
            a.min(b),
            state.env.toggles_open.contains(id),
        )?;
        let caret = action.caret.clone();
        stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        Ok(caret)
    })();
    match result {
        Ok(CaretHint::Text { block_id, offset }) => {
            *state.records = staged;
            state.editor.invalidate_structure();
            let after = Some(Selection::caret(block_id, offset));
            state.editor.undo.push(History {
                ops: inverse,
                before: state.editor.selection.clone(),
                after: after.clone(),
                time: now,
                typing: false,
            });
            state.editor.redo.clear();
            state.editor.selection = after;
            state.editor.effects.push(EditorEffect::Commit {
                transactions,
                flush_now: true,
            });
        }
        Ok(_) => state.editor.effects.push(EditorEffect::Toast(
            "Cannot split the selection here".into(),
        )),
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
}

pub(super) fn replace_cross(
    state: &mut EditorMut<'_>,
    selection: Selection,
    inserted: &str,
    now: f64,
) {
    let Selection::Cross {
        anchor_block,
        anchor,
        focus_block,
        focus,
    } = &selection
    else {
        return;
    };
    let ids = crate::render::visible_ids(
        state.records,
        state.editor.page_id(),
        &state.env.toggles_open,
    );
    let Some(a) = ids.iter().position(|id| id == anchor_block) else {
        return;
    };
    let Some(f) = ids.iter().position(|id| id == focus_block) else {
        return;
    };
    let (start, end, first_at, last_at) = if a <= f {
        (a, f, *anchor, *focus)
    } else {
        (f, a, *focus, *anchor)
    };
    let first = &ids[start];
    let last = &ids[end];
    let ctx = &state.env.ctx;
    let mut staged = state.records.clone();
    let mut transactions = Vec::new();
    let mut inverse = Vec::new();
    let result: notion_model::Result<()> = (|| {
        let first_len = staged
            .block(first)
            .ok_or(notion_model::ModelError::Unavailable(
                "missing selected block",
            ))?
            .crdt()?
            .len();
        let last_block = staged
            .block(last)
            .ok_or(notion_model::ModelError::Unavailable(
                "missing selected block",
            ))?;
        if last_block.content_ids().next().is_some() {
            return Err(notion_model::ModelError::Unavailable(
                "cross-block replacement with nested children",
            ));
        }
        let last_text = last_block.crdt()?;
        if last_text.has_unsupported_marks() {
            return Err(notion_model::ModelError::Unavailable(
                "unsupported text annotation",
            ));
        }
        let last_len = last_text.len();
        if first_at > first_len || last_at > last_len {
            return Err(notion_model::ModelError::InvalidRange);
        }
        if first_at < first_len {
            let action = actions::delete_range(&staged, ctx, first, first_at..first_len)?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        }
        let visible = last_text.visible_text();
        let suffix = visible
            .get(last_at..)
            .ok_or(notion_model::ModelError::InvalidRange)?;
        if !suffix.is_empty() {
            let action = actions::type_text(&staged, ctx, first, first_at, suffix)?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
            for span in last_text.spans() {
                let begin = span.range.start.max(last_at);
                let end = span.range.end.min(last_len);
                if begin < end {
                    let action = actions::annotate_selection(
                        &staged,
                        ctx,
                        first,
                        first_at + begin - last_at..first_at + end - last_at,
                        &span.mark,
                    )?;
                    stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
                }
            }
        }
        let refs: Vec<_> = ids[start + 1..=end].iter().map(String::as_str).collect();
        let action = actions::delete_blocks(&staged, ctx, &refs)?;
        stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        if !inserted.is_empty() {
            let action = actions::type_text(&staged, ctx, first, first_at, inserted)?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            *state.records = staged;
            state.editor.invalidate_structure();
            let after = Some(Selection::caret(first.clone(), first_at + inserted.len()));
            state.editor.undo.push(History {
                ops: inverse,
                before: Some(selection),
                after: after.clone(),
                time: now,
                typing: false,
            });
            state.editor.redo.clear();
            state.editor.selection = after;
            state.editor.effects.push(EditorEffect::Commit {
                transactions,
                flush_now: true,
            });
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
}
pub(super) fn replace_blocks(
    state: &mut EditorMut<'_>,
    ids: Vec<String>,
    inserted: &str,
    now: f64,
) {
    let Some(first) = ids.first() else {
        return;
    };
    let mut staged = state.records.clone();
    let ctx = &state.env.ctx;
    let mut transactions = Vec::new();
    let mut inverse = Vec::new();
    let result: notion_model::Result<()> = (|| {
        if ids.len() > 1 {
            let rest: Vec<_> = ids[1..].iter().map(String::as_str).collect();
            let action = actions::delete_blocks(&staged, ctx, &rest)?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        }
        let block = staged
            .block(first)
            .ok_or(notion_model::ModelError::Unavailable(
                "missing selected block",
            ))?;
        let len = block.crdt()?.len();
        if block.block_type() != "text" {
            let action = actions::turn_into(&staged, ctx, first, "text")?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        }
        let action = actions::replace_text(&staged, ctx, first, 0..len, inserted)?;
        stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            *state.records = staged;
            state.editor.invalidate_structure();
            let after = Some(Selection::caret(first.clone(), inserted.len()));
            state.editor.undo.push(History {
                ops: inverse,
                before: Some(Selection::Blocks(ids)),
                after: after.clone(),
                time: now,
                typing: false,
            });
            state.editor.redo.clear();
            state.editor.selection = after;
            state.editor.effects.push(EditorEffect::Commit {
                transactions,
                flush_now: true,
            });
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
}
