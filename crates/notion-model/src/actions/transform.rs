use std::ops::Range;

use super::*;
use crate::Mark;

const FILTER: &str = "textFilterActions.runAllFiltersAfterTransaction";

pub fn turn_into(map: &RecordMap, context: &EditContext, id: &str, kind: &str) -> Result<Action> {
    let current = block(map, context, id)?;
    if !supported_kind(kind) || !current.alive() {
        return Err(ModelError::Unavailable("unsupported conversion"));
    }
    let pointer = context.block(id);
    let mut ops = vec![Operation::update(pointer.clone(), json!({ "type": kind }))];
    if kind == "numbered_list" {
        ops.push(clear_list_start(pointer));
    }
    build(
        map,
        context,
        "blockActions.turnInto",
        ops,
        &[id],
        CaretHint::Keep,
    )
}

fn supported_kind(kind: &str) -> bool {
    is_text(kind) || kind == "divider"
}

fn clear_list_start(pointer: Pointer) -> Operation {
    Operation::new(
        pointer,
        &["format"],
        "update",
        json!({ "list_start_index": null }),
    )
}

pub fn toggle_todo(map: &RecordMap, context: &EditContext, id: &str) -> Result<Action> {
    let current = block(map, context, id)?;
    if current.block_type() != "to_do" {
        return Err(ModelError::Unavailable("not a to-do"));
    }
    let value = if current.checked() { "No" } else { "Yes" };
    let op = Operation::new(
        context.block(id),
        &["properties"],
        "update",
        json!({ "checked": [[value]] }),
    );
    build(
        map,
        context,
        "ToDoBlock.handleToggle",
        vec![op],
        &[id],
        CaretHint::Keep,
    )
}

/// Apply a filter after the typed characters have already been applied and queued.
pub fn markdown_shortcut(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
) -> Result<Option<Action>> {
    let current = block(map, context, id)?;
    if current.block_type() != "text" {
        return Ok(None);
    }
    let mut text = editable_text(map, current)?;
    let visible = text.visible_text();
    let pointer = context.block(id);
    let kind = match visible.as_str() {
        "# " => "header",
        "## " => "sub_header",
        "### " => "sub_sub_header",
        "- " | "* " | "+ " => "bulleted_list",
        "1. " | "a. " | "i. " => "numbered_list",
        "[]" | "[] " => "to_do",
        "> " => "toggle",
        "\" " | "“ " | "” " => "quote",
        "---" | "—-" => "divider",
        "```" => "code",
        _ => return typography_or_inline(map, context, id, &mut text, &visible),
    };

    let mut edits = vec![
        Operation::update(pointer.clone(), json!({ "type": kind })),
        Operation::text(
            pointer.clone(),
            "deleteText",
            text.delete_text(0..visible.len())?,
        ),
    ];
    let mut next = None;
    match kind {
        "numbered_list" => edits.push(clear_list_start(pointer)),
        "divider" => {
            let parent = parent(map, context, current)?;
            let new_id = context.new_block_id()?;
            edits.push(create_block(
                context,
                &new_id,
                "text",
                &CrdtText::for_block_property(&new_id, "title"),
                Some(json!({})),
                true,
            ));
            edits.push(set_parent(context, &new_id, parent.id));
            edits.push(list(context, parent.id, "listAfter", &new_id, Some(id)));
            next = Some(new_id);
        }
        "code" => {
            edits.push(Operation::text(
                pointer.clone(),
                "insertText",
                text.insert_text(&context.client_id, 0, "```")?,
            ));
            let mut update = Operation::new(
                pointer.clone(),
                &["properties"],
                "updateBlockPropertyValue",
                json!({
                    "primitiveOp": { "command": "update", "args": { "language": [["JavaScript"]] } },
                }),
            );
            update.additional_updated_pointers.push(pointer.clone());
            update.block_property_value_expected_versions = Some(json!({}));
            edits.push(update);
            edits.push(Operation::new(
                pointer.clone(),
                &["format"],
                "update",
                json!({}),
            ));
            edits.push(Operation::text(
                pointer,
                "deleteText",
                text.delete_text(0..3)?,
            ));
        }
        _ => (),
    }
    let mut touched = vec![id];
    touched.extend(next.as_deref());
    let caret = CaretHint::text(next.as_deref().unwrap_or(id), 0);
    build(map, context, FILTER, edits, &touched, caret).map(Some)
}

fn typography_or_inline(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    text: &mut CrdtText,
    visible: &str,
) -> Result<Option<Action>> {
    if let Some((range, content)) = typography(visible) {
        let caret = CaretHint::text(id, range.start + content.len());
        let start = range.start;
        let pointer = context.block(id);
        let edits = vec![
            Operation::text(pointer.clone(), "deleteText", text.delete_text(range)?),
            Operation::text(
                pointer,
                "insertText",
                text.insert_text(&context.client_id, start, content)?,
            ),
        ];
        return build(map, context, FILTER, edits, &[id], caret).map(Some);
    }

    for (delimiter, mark) in [
        ("**", Mark::Bold),
        ("*", Mark::Italic),
        ("_", Mark::Italic),
        ("`", Mark::Code),
        ("~", Mark::Strikethrough),
    ] {
        let Some(prefix) = visible.strip_suffix(delimiter) else {
            continue;
        };
        let Some(start) = prefix.rfind(delimiter) else {
            continue;
        };
        let content_start = start + delimiter.len();
        if content_start == prefix.len() {
            continue;
        }
        let pointer = context.block(id);
        let edits = vec![
            Operation::text(
                pointer.clone(),
                "deleteText",
                text.delete_text(prefix.len()..visible.len())?,
            ),
            Operation::text(
                pointer.clone(),
                "deleteText",
                text.delete_text(start..content_start)?,
            ),
            Operation::text(
                pointer,
                "addAnnotation",
                text.add_annotation(
                    &context.client_id,
                    start..prefix.len() - delimiter.len(),
                    &mark,
                )?,
            ),
        ];
        return build(
            map,
            context,
            FILTER,
            edits,
            &[id],
            CaretHint::text(id, visible.len() - 2 * delimiter.len()),
        )
        .map(Some);
    }
    Ok(None)
}

fn typography(visible: &str) -> Option<(Range<usize>, &'static str)> {
    let last = visible.len();
    if visible.ends_with("--") {
        return Some((last - 2..last, "—"));
    }
    let (start, last_char) = visible.char_indices().next_back()?;
    let prior = &visible[..start];
    let opening = prior
        .chars()
        .next_back()
        .is_none_or(|ch| ch.is_whitespace() || "([{".contains(ch));
    let replacement = match last_char {
        '"' if opening => "“",
        '"' => "”",
        '\'' if opening => "‘",
        '\'' => "’",
        _ => return None,
    };
    Some((start..last, replacement))
}

/// Replace a slash command typed into an otherwise empty block.
pub fn slash_replace(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    range: Range<usize>,
    kind: &str,
) -> Result<Action> {
    if !supported_kind(kind) {
        return Err(ModelError::Unavailable("unsupported slash action"));
    }
    let current = block(map, context, id)?;
    let parent = parent(map, context, current)?;
    let mut source = editable_text(map, current)?;
    if range.start != 0 || range.end != source.len() {
        return Err(ModelError::Unavailable(
            "slash replacement requires an otherwise empty block",
        ));
    }
    let accept = transaction(
        context,
        "SlashMenu.handleAccept",
        vec![Operation::text(
            context.block(id),
            "deleteText",
            source.delete_text(range)?,
        )],
        &[id],
    );

    let new_id = context.new_block_id()?;
    let position = list(context, parent.id, "listAfter", &new_id, Some(id));
    let mut ops = vec![
        create_block(
            context,
            &new_id,
            kind,
            &CrdtText::for_block_property(&new_id, "title"),
            Some(json!({})),
            true,
        ),
        set_parent(context, &new_id, parent.id),
        position,
    ];
    ops.extend(remove(context, id, parent.id));
    let mut edited = vec![new_id.clone()];
    if kind == "divider" {
        let empty = context.new_block_id()?;
        ops.extend([
            create_block(
                context,
                &empty,
                "text",
                &CrdtText::for_block_property(&empty, "title"),
                Some(json!({})),
                true,
            ),
            set_parent(context, &empty, parent.id),
            list(context, parent.id, "listAfter", &empty, Some(&new_id)),
        ]);
        edited.push(empty);
    }
    let mut touched: Vec<_> = edited.iter().map(String::as_str).collect();
    if kind == "page" {
        touched.push(parent.id);
    }
    touched.push(id);
    let replacement = transaction(context, "actionRegistry.createInsertAction", ops, &touched);
    let caret = if kind == "page" {
        CaretHint::Page(new_id)
    } else {
        CaretHint::text(edited.last().unwrap(), 0)
    };
    Action::finish(map, accept, vec![replacement], caret)
}
