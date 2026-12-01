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
    let mut text = editable_text(map, block)?;
    let start = range.start;
    let nested = text.is_nested();
    let mut ops = Vec::new();
    if !range.is_empty() {
        ops.extend(Operation::texts(&context.block(id), "deleteText", text.delete_text(range)?));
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
    let mut edited = vec![id];
    if nested {
        if let Some(parent) = block.parent_id().filter(|parent| *parent != id)
            .filter(|_| block.parent_table().is_none_or(|table| table == "block")) {
            if map.block(parent).is_some() { edited.push(parent); }
        }
    }
    build(map, context, action, ops, &edited, CaretHint::text(id, start + content.len()))
}

pub fn annotate_selection(
    map: &RecordMap, context: &EditContext, id: &str, range: Range<usize>, mark: &Mark,
) -> Result<Action> {
    let mut text = editable_text(map, block(map, context, id)?)?;
    let args = text.add_annotation(&context.client_id, range, mark)?;
    annotate_action(map, context, id, Operation::texts(&context.block(id), "addAnnotation", args))
}

/// Remove inline formatting over `range` (J1): `removeAnnotation` carrying only
/// the annotation key. Colour removal targets `hf`/`hb` and anchors at the start
/// sentinel (J3).
pub fn remove_annotation(
    map: &RecordMap, context: &EditContext, id: &str, range: Range<usize>, mark: &Mark,
) -> Result<Action> {
    let mut text = editable_text(map, block(map, context, id)?)?;
    let args = text.remove_annotation(&context.client_id, range, mark)?;
    annotate_action(map, context, id, Operation::texts(&context.block(id), "removeAnnotation", args))
}

/// Toggle behaviour (J5): the selection already carries `mark` everywhere ->
/// `removeAnnotation`; entirely unmarked or mixed -> `addAnnotation` over the
/// whole selection (the client overlaps markers instead of splitting).
pub fn toggle_annotation(
    map: &RecordMap, context: &EditContext, id: &str, range: Range<usize>, mark: &Mark,
) -> Result<Action> {
    let text = editable_text(map, block(map, context, id)?)?;
    if text.range_has_mark(&range, mark)? {
        remove_annotation(map, context, id, range, mark)
    } else {
        annotate_selection(map, context, id, range, mark)
    }
}

/// Annotation transactions close with a last-edited touch on the block, and on
/// the parent page only when its own time is stale (J1-J5).
fn annotate_action(map: &RecordMap, context: &EditContext, id: &str, ops: Vec<Operation>) -> Result<Action> {
    let block = block(map, context, id)?;
    let mut edited = vec![id];
    let parent = block.parent_id()
        .filter(|_| block.parent_table().is_none_or(|table| table == "block"))
        .and_then(|parent| map.block(parent))
        .filter(|parent| parent.id != id)
        .filter(|parent| {
            parent.value()["last_edited_time"].as_u64()
                .is_none_or(|time| context.time_ms.saturating_sub(time) > PARENT_TOUCH_INTERVAL_MS)
        });
    edited.extend(parent.map(|parent| parent.id));
    build(map, context, "textAnnotationActions.annotateSelection", ops, &edited, CaretHint::Keep)
}

pub fn insert_mention(
    map: &RecordMap, context: &EditContext, id: &str, query: Range<usize>, mark: &Mark,
) -> Result<Action> {
    if !mark.is_mention() {
        return Err(ModelError::Unavailable("invalid mention mark"));
    }
    let mut text = editable_text(map, block(map, context, id)?)?;
    let start = query.start;
    let mut ops = Vec::new();
    if query.start != query.end {
        ops.extend(Operation::texts(&context.block(id), "deleteText", text.delete_text(query)?));
    }
    let (action, content) = if matches!(mark, Mark::Page { .. }) {
        ("MentionMenu.getPageResultsMenuSection", "‣ ")
    } else {
        ("MentionMenu.menuItem", "‣")
    };
    ops.push(Operation::text(context.block(id), "insertText", text.insert_text(&context.client_id, start, content)?));
    ops.extend(Operation::texts(&context.block(id), "addAnnotation",
        text.add_annotation(&context.client_id, start..start + "‣".len(), mark)?));
    build(map, context, action, ops, &[id], CaretHint::text(id, start + content.len()))
}
