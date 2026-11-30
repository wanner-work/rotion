use std::ops::Range;

use super::*;
use crate::Mark;

pub fn type_text(
    map: &RecordMap, context: &EditContext, id: &str, offset: usize, content: &str,
) -> Result<Action> {
    replace_text(map, context, id, offset..offset, content)
}

pub fn delete_range(
    map: &RecordMap, context: &EditContext, id: &str, range: Range<usize>,
) -> Result<Action> {
    replace_text(map, context, id, range, "")
}

pub fn replace_text(
    map: &RecordMap, context: &EditContext, id: &str, range: Range<usize>, content: &str,
) -> Result<Action> {
    let block = block(map, context, id)?;
    let mut text = editable_text(block)?;
    let start = range.start;
    let mut ops = Vec::new();
    if !range.is_empty() {
        ops.push(Operation::text(context.block(id), "deleteText", text.delete_text(range)?));
    } else if range.start != range.end {
        return Err(ModelError::InvalidRange);
    }
    if !content.is_empty() {
        ops.push(Operation::text(context.block(id), "insertText",
            text.insert_text(&context.client_id, start, content)?));
    }
    if ops.is_empty() {
        return Err(ModelError::Unavailable("empty edit"));
    }
    let action = if block.block_type() == "code" { "CodeBlockValue.handleMutation" } else { "Text.handleMutation" };
    build(map, context, action, ops, &[id], CaretHint::text(id, start + content.len()))
}

pub fn annotate_selection(
    map: &RecordMap, context: &EditContext, id: &str, range: Range<usize>, mark: &Mark,
) -> Result<Action> {
    let mut text = editable_text(block(map, context, id)?)?;
    let args = text.add_annotation(&context.client_id, range, mark)?;
    build(map, context, "textAnnotationActions.annotateSelection",
        vec![Operation::text(context.block(id), "addAnnotation", args)], &[id], CaretHint::Keep)
}

pub fn insert_mention(
    map: &RecordMap, context: &EditContext, id: &str, query: Range<usize>, mark: &Mark,
) -> Result<Action> {
    if !mark.is_mention() {
        return Err(ModelError::Unavailable("invalid mention mark"));
    }
    let mut text = editable_text(block(map, context, id)?)?;
    let start = query.start;
    let mut ops = Vec::new();
    if query.start != query.end {
        ops.push(Operation::text(context.block(id), "deleteText", text.delete_text(query)?));
    }
    let (action, content) = if matches!(mark, Mark::Page { .. }) {
        ("MentionMenu.getPageResultsMenuSection", "‣ ")
    } else {
        ("MentionMenu.menuItem", "‣")
    };
    ops.push(Operation::text(context.block(id), "insertText", text.insert_text(&context.client_id, start, content)?));
    ops.push(Operation::text(context.block(id), "addAnnotation",
        text.add_annotation(&context.client_id, start..start + "‣".len(), mark)?));
    build(map, context, action, ops, &[id], CaretHint::text(id, start + content.len()))
}
