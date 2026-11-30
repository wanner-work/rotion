//! Rebuild an inline-filter undo with fresh CRDT IDs.
//!
//! The model's inverse builder currently allocates the same undo IDs for the
//! two delimiter deletions in one transaction. Building a replacement against
//! the post-filter state avoids silently losing one delimiter on undo.
use super::*;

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
