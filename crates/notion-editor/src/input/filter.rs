//! Rebuild an inline-filter undo with fresh CRDT IDs.
//!
//! The model's inverse builder currently allocates the same undo IDs for the
//! two delimiter deletions in one transaction. Building a replacement against
//! the post-filter state avoids silently losing one delimiter on undo.
use super::*;

/// Apply an inline delimiter filter ending at the caret, even when text follows it.
pub(super) fn inline_at_cursor(state: &mut EditorMut<'_>, id: &str, cursor: usize, now: f64) {
    let body = super::text(state, id);
    let Some(before) = body.get(..cursor) else {
        return;
    };
    for (delimiter, mark) in [
        ("**", Mark::Bold),
        ("*", Mark::Italic),
        ("_", Mark::Italic),
        ("`", Mark::Code),
        ("~", Mark::Strikethrough),
    ] {
        let Some(prefix) = before.strip_suffix(delimiter) else {
            continue;
        };
        let Some(start) = prefix.rfind(delimiter) else {
            continue;
        };
        if start + delimiter.len() >= prefix.len() {
            continue;
        }
        if delimiter == "*" && start > 0 && prefix.as_bytes()[start - 1] == b'*' {
            return;
        }
        let mut staged = state.records.clone();
        let mut transactions = Vec::new();
        let mut inverse = Vec::new();
        let result: notion_model::Result<()> = (|| {
            let suffix = actions::delete_range(
                &staged,
                &state.env.ctx,
                id,
                cursor - delimiter.len()..cursor,
            )?;
            stage_action(&mut staged, suffix, &mut transactions, &mut inverse)?;
            let open =
                actions::delete_range(&staged, &state.env.ctx, id, start..start + delimiter.len())?;
            stage_action(&mut staged, open, &mut transactions, &mut inverse)?;
            let end = cursor - 2 * delimiter.len();
            let annotation =
                actions::annotate_selection(&staged, &state.env.ctx, id, start..end, &mark)?;
            stage_action(&mut staged, annotation, &mut transactions, &mut inverse)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                let before = state.editor.selection.clone();
                let after = Some(Selection::caret(
                    id.to_owned(),
                    cursor - 2 * delimiter.len(),
                ));
                *state.records = staged;
                state.editor.invalidate_structure();
                state.editor.undo.push(History {
                    ops: inverse,
                    before,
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
        return;
    }
}

pub(super) fn inline_inverse(
    records: &notion_model::RecordMap,
    context: &notion_model::EditContext,
    id: &str,
    before: &notion_model::CrdtText,
) -> notion_model::Result<Vec<Operation>> {
    if before.has_unsupported_marks() {
        return Err(notion_model::ModelError::Unavailable(
            "unsupported text annotation",
        ));
    }
    let mut staged = records.clone();
    let mut context = context.clone();
    context.client_id = ClientId::new();
    let length = staged
        .block(id)
        .ok_or(notion_model::ModelError::Unavailable(
            "missing filtered block",
        ))?
        .crdt()?
        .len();
    let mut ops = Vec::new();
    let text = before.visible_text();
    let action = actions::replace_text(&staged, &context, id, 0..length, &text)?;
    action.apply(&mut staged)?;
    ops.extend(
        action
            .transactions()
            .flat_map(|tx| tx.operations.iter().cloned()),
    );
    for span in before.spans() {
        let action = actions::annotate_selection(&staged, &context, id, span.range, &span.mark)?;
        action.apply(&mut staged)?;
        ops.extend(
            action
                .transactions()
                .flat_map(|tx| tx.operations.iter().cloned()),
        );
    }
    Ok(ops)
}
