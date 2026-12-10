//! Transaction commits and per-page undo/redo.
use super::*;
pub(crate) fn stop_typing(editor: &mut crate::Editor) {
    if let Some(last) = editor.undo.last_mut() { last.typing = false; }
}

pub(crate) fn apply(state: &mut EditorMut<'_>, action: Action, structural: bool, now: f64) -> bool {
    let before = state.editor.selection.clone();
    let caret = action.caret.clone();
    if let Err(err) = action.apply(state.records) {
        state
            .editor
            .effects
            .push(EditorEffect::Toast(err.to_string()));
        return false;
    }
    match caret {
        CaretHint::Text { block_id, offset } => {
            state.editor.selection = Some(Selection::caret(block_id, offset))
        }
        CaretHint::Blocks(ids) => state.editor.selection = Some(Selection::Blocks(ids)),
        CaretHint::Clear => state.editor.selection = None,
        CaretHint::Page(id) => state.editor.effects.push(EditorEffect::OpenPage {
            page_id: id,
            new_tab: false,
            background: false,
        }),
        CaretHint::Keep => {}
    }
    let transactions: Vec<_> = action.transactions().cloned().collect();
    if !transactions.is_empty() {
        state.editor.invalidate_transactions(&transactions);
        let after = state.editor.selection.clone();
        let group = !structural
            && state
                .editor
                .undo
                .last()
                .is_some_and(|h| h.typing && now - h.time < 0.75 && h.after == before);
        if group {
            let h = state.editor.undo.last_mut().unwrap();
            let mut ops = action.inverse;
            ops.append(&mut h.ops);
            h.ops = ops;
            h.after = after;
        } else {
            state.editor.undo.push(History {
                ops: action.inverse,
                before,
                after,
                time: now,
                typing: !structural,
            });
        }
        state.editor.redo.clear();
        state.editor.effects.push(EditorEffect::Commit {
            transactions,
            flush_now: structural,
        });
    }
    true
}
pub(super) fn run(
    state: &mut EditorMut<'_>,
    action: notion_model::Result<Action>,
    structural: bool,
    now: f64,
) -> bool {
    match action {
        Ok(a) => apply(state, a, structural, now),
        // Like Notion, keys such as ⇧Tab on a top-level block silently do nothing.
        Err(notion_model::ModelError::NoOp(_)) => false,
        Err(e) => {
            state
                .editor
                .effects
                .push(EditorEffect::Toast(e.to_string()));
            false
        }
    }
}
pub(crate) fn toggle_todo(mut state: EditorMut<'_>, id: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    let action = actions::toggle_todo(state.records, &state.env.ctx, id);
    run(&mut state, action, true, now);
}
pub(crate) fn history(state: &mut EditorMut<'_>, redo: bool, now: f64) {
    let stack = if redo {
        &mut state.editor.redo
    } else {
        &mut state.editor.undo
    };
    let Some(h) = stack.pop() else {
        return;
    };
    match state.records.apply_with_inverse(&h.ops, &ClientId::new()) {
        Ok(ops) => {
            let caret = if redo {
                h.after.clone()
            } else {
                h.before.clone()
            };
            let tx = Transaction::undo(
                &state.env.ctx.space_id,
                &state.env.ctx.user_id,
                state.env.ctx.time_ms,
                h.ops,
            );
            state
                .editor
                .invalidate_transactions(std::slice::from_ref(&tx));
            let inverse = History {
                ops,
                before: h.before,
                after: h.after,
                time: now,
                typing: false,
            };
            if redo {
                state.editor.undo.push(inverse);
            } else {
                state.editor.redo.push(inverse);
            }
            state.editor.selection = caret;
            state.editor.effects.push(EditorEffect::Commit {
                transactions: vec![tx],
                flush_now: true,
            });
        }
        Err(e) => {
            if redo {
                state.editor.redo.push(h);
            } else {
                state.editor.undo.push(h);
            }
            state
                .editor
                .effects
                .push(EditorEffect::Toast(e.to_string()));
        }
    }
}
