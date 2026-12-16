use std::ops::Range;

use super::*;
use crate::Mark;

const FILTER: &str = "textFilterActions.runAllFiltersAfterTransaction";

pub fn turn_into(map: &RecordMap, context: &EditContext, id: &str, kind: &str) -> Result<Action> {
    let (kind, toggleable) = command_kind(kind);
    let current = block(map, context, id)?;
    if !supported_kind(kind) || !current.alive() {
        return Err(ModelError::Unavailable("unsupported conversion"));
    }
    let pointer = context.block(id);
    let mut ops = vec![Operation::update(pointer.clone(), json!({ "type": kind }))];
    if toggleable {
        ops.push(Operation::new(pointer.clone(), &["format"], "update", json!({"toggleable": true})));
    } else if is_heading(current.block_type()) {
        ops.push(Operation::new(pointer.clone(), &["format"], "update", json!({"toggleable": null})));
    }
    if kind == "table_of_contents" {
        ops.push(Operation::new(pointer.clone(), &["format"], "update", json!({"block_color": "gray"})));
    }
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

/// Menu identifiers are local; Notion stores the normal heading type plus format.toggleable.
fn command_kind(kind: &str) -> (&str, bool) {
    match kind {
        "toggle_header" => ("header", true),
        "toggle_sub_header" => ("sub_header", true),
        "toggle_sub_sub_header" => ("sub_sub_header", true),
        "toggle_header_4" => ("header_4", true),
        _ => (kind, false),
    }
}

fn supported_kind(kind: &str) -> bool {
    is_text(kind) || matches!(kind, "divider" | "transclusion_container" | "table_of_contents")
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
    // Live-captured (web client, 2026-12-01): a plain `update properties` is rejected with
    // "Block property value updates must use high-level property operations".
    let mut op = Operation::new(
        context.block(id),
        &["properties"],
        "updateBlockPropertyValue",
        json!({ "primitiveOp": { "command": "update", "args": { "checked": [[value]] } } }),
    );
    op.additional_updated_pointers.push(context.block(id));
    build(
        map,
        context,
        "TodoBlock.toggleChecked",
        vec![op],
        &[id],
        CaretHint::Keep,
    )
}

/// Set a code block's language (`properties.language`), as the web client's picker does.
pub fn set_code_language(map: &RecordMap, context: &EditContext, id: &str, language: &str) -> Result<Action> {
    let current = block(map, context, id)?;
    if current.block_type() != "code" {
        return Err(ModelError::Unavailable("not a code block"));
    }
    let pointer = context.block(id);
    let mut update = Operation::new(
        pointer.clone(),
        &["properties"],
        "updateBlockPropertyValue",
        json!({ "primitiveOp": { "command": "update", "args": { "language": [[language]] } } }),
    );
    update.additional_updated_pointers.push(pointer);
    build(map, context, "CodeBlock.setLanguage", vec![update], &[id], CaretHint::Keep)
}

/// Resize an image block to `width` points (`format.block_width`), as Notion's resize
/// handles do (`BlockResizer.handleDragEnd`): it then fits its own width, no longer
/// spanning the page or column, and any stored height is cleared.
pub fn set_image_width(map: &RecordMap, context: &EditContext, id: &str, width: f64) -> Result<Action> {
    image_width_action(map, context, id, width, false)
}

/// Resize an image to Notion's full-width image: the whole editor width edge to edge
/// (`format.block_full_width`), still storing the dragged width in `block_width`.
pub fn set_image_full_width(map: &RecordMap, context: &EditContext, id: &str, width: f64) -> Result<Action> {
    image_width_action(map, context, id, width, true)
}

fn image_width_action(map: &RecordMap, context: &EditContext, id: &str, width: f64, full: bool) -> Result<Action> {
    let current = block(map, context, id)?;
    if current.block_type() != "image" {
        return Err(ModelError::Unavailable("not an image block"));
    }
    if !width.is_finite() || width <= 0.0 {
        return Err(ModelError::Unavailable("invalid image width"));
    }
    let update = Operation::new(
        context.block(id),
        &["format"],
        "update",
        json!({
            "block_height": null,
            "block_width": width.round(),
            "block_full_width": full,
            "block_page_width": false,
        }),
    );
    build(map, context, "BlockResizer.handleDragEnd", vec![update], &[id], CaretHint::Keep)
}

/// Set an image block's caption (`properties.caption`); an empty one removes it.
pub fn set_image_caption(map: &RecordMap, context: &EditContext, id: &str, caption: &str) -> Result<Action> {
    let current = block(map, context, id)?;
    if current.block_type() != "image" {
        return Err(ModelError::Unavailable("not an image block"));
    }
    let value = if caption.is_empty() { json!([]) } else { json!([[caption]]) };
    let pointer = context.block(id);
    let mut update = Operation::new(
        pointer.clone(),
        &["properties"],
        "updateBlockPropertyValue",
        json!({ "primitiveOp": { "command": "update", "args": { "caption": value } } }),
    );
    update.additional_updated_pointers.push(pointer);
    build(map, context, "embedBlockActions.setCaption", vec![update], &[id], CaretHint::Keep)
}

/// Set or remove (`None`) a page's icon: an emoji, an image URL or Notion's `/icons/...` path,
/// stored in `format.page_icon` like Notion does.
pub fn set_page_icon(map: &RecordMap, context: &EditContext, id: &str, icon: Option<&str>) -> Result<Action> {
    let current = block(map, context, id)?;
    if !current.alive() {
        return Err(ModelError::Unavailable("page is deleted"));
    }
    let icon = icon.map(str::trim).filter(|icon| !icon.is_empty());
    if current.icon() == icon {
        return Err(ModelError::Unavailable("icon unchanged"));
    }
    let update = Operation::new(context.block(id), &["format"], "update", json!({ "page_icon": icon }));
    build(map, context, "pageActions.setIcon", vec![update], &[id], CaretHint::Keep)
}

/// Apply a filter after the typed characters have already been applied and queued.
pub fn markdown_shortcut(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
) -> Result<Option<Action>> {
    let current = block(map, context, id)?;
    if matches!(current.block_type(), "code" | "equation") || !is_text(current.block_type()) {
        return Ok(None);
    }
    let mut text = editable_text(map, current)?;
    let visible = text.visible_text();
    let pointer = context.block(id);
    if is_heading(current.block_type()) && visible == "> " {
        let mut edits = vec![Operation::update(pointer.clone(), json!({"type": current.block_type()})),
            Operation::new(pointer.clone(), &["format"], "update", json!({"toggleable": true}))];
        edits.extend(Operation::texts(&pointer, "deleteText", text.delete_text(0..visible.len())?));
        return build(map, context, FILTER, edits, &[id], CaretHint::text(id, 0)).map(Some);
    }
    if current.block_type() != "text" {
        return typography_or_inline(map, context, id, &mut text, &visible);
    }
    let kind = match visible.as_str() {
        "# " => "header",
        "## " => "sub_header",
        "### " => "sub_sub_header",
        "#### " => "header_4",
        "- " | "* " | "+ " => "bulleted_list",
        "1. " | "a. " | "i. " => "numbered_list",
        "[]" | "[] " => "to_do",
        "> " => "toggle",
        "\" " | "“ " | "” " => "quote",
        "---" | "—-" => "divider",
        "```" => "code",
        _ => return typography_or_inline(map, context, id, &mut text, &visible),
    };

    let mut edits = vec![Operation::update(pointer.clone(), json!({ "type": kind }))];
    edits.extend(Operation::texts(&pointer, "deleteText", text.delete_text(0..visible.len())?));
    let mut next = None;
    match kind {
        "numbered_list" => edits.push(numbered_format(pointer.clone(), &visible)),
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
            edits.extend(Operation::texts(&pointer, "deleteText", text.delete_text(0..3)?));
        }
        _ => (),
    }
    let mut touched = vec![id];
    touched.extend(next.as_deref());
    let caret = CaretHint::text(next.as_deref().unwrap_or(id), 0);
    build(map, context, FILTER, edits, &touched, caret).map(Some)
}

/// A block marker typed in front of existing text: `#`–`####` + space turn the paragraph into
/// a heading, `- ` (or `* `, `+ `) into a bulleted and `1. ` (or `a. `, `i. `) into a
/// numbered list item, `[]` into a to-do. `caret` is the byte offset right after the
/// typed character; the marker must be everything before it and text must follow.
pub fn markdown_prefix_shortcut(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    caret: usize,
) -> Result<Option<Action>> {
    let current = block(map, context, id)?;
    if current.block_type() != "text" {
        return Ok(None);
    }
    let mut text = editable_text(map, current)?;
    let visible = text.visible_text();
    let Some(prefix) = visible.get(..caret) else {
        return Ok(None);
    };
    if caret >= visible.len() {
        return Ok(None);
    }
    let kind = match prefix {
        "# " => "header",
        "## " => "sub_header",
        "### " => "sub_sub_header",
        "#### " => "header_4",
        "- " | "* " | "+ " => "bulleted_list",
        "1. " | "a. " | "i. " => "numbered_list",
        "[]" | "[] " => "to_do",
        _ => return Ok(None),
    };
    let pointer = context.block(id);
    let mut edits = vec![Operation::update(pointer.clone(), json!({ "type": kind }))];
    edits.extend(Operation::texts(&pointer, "deleteText", text.delete_text(0..caret)?));
    if kind == "numbered_list" {
        edits.push(numbered_format(pointer, prefix));
    }
    build(map, context, FILTER, edits, &[id], CaretHint::text(id, 0)).map(Some)
}

/// The format of a numbered list typed as `1. `, `a. ` or `i. `: `a.` and `i.` pick
/// letters or roman numerals (Notion's `list_format`); `1.` keeps the default (numbers,
/// letters deeper in a numbered list), as Notion sends it.
fn numbered_format(pointer: Pointer, marker: &str) -> Operation {
    let mut format = json!({ "list_start_index": null });
    match marker {
        "a. " => format["list_format"] = json!("letters"),
        "i. " => format["list_format"] = json!("roman"),
        _ => {}
    }
    Operation::new(pointer, &["format"], "update", format)
}

fn typography_or_inline(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    text: &mut CrdtText,
    visible: &str,
) -> Result<Option<Action>> {
    if let Some((range, content)) = typography(visible)
        .filter(|(range, _)| !text.spans().iter().any(|span| span.mark == Mark::Code && span.range.start < range.end && range.start < span.range.end))
    {
        let caret = CaretHint::text(id, range.start + content.len());
        let start = range.start;
        let pointer = context.block(id);
        let mut edits = Operation::texts(&pointer, "deleteText", text.delete_text(range)?);
        edits.push(Operation::text(
            pointer,
            "insertText",
            text.insert_text(&context.client_id, start, content)?,
        ));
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
        let mut edits = Operation::texts(&pointer, "deleteText", text.delete_text(prefix.len()..visible.len())?);
        edits.extend(Operation::texts(&pointer, "deleteText", text.delete_text(start..content_start)?));
        edits.extend(Operation::texts(
            &pointer,
            "addAnnotation",
            text.add_annotation(
                &context.client_id,
                start..prefix.len() - delimiter.len(),
                &mark,
            )?,
        ));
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
    // As observed in Notion (N4): "<-" then ">" becomes "↔"; (c), (r), (tm), ~= stay as typed.
    for (raw, replacement) in [("←>", "↔"), ("<->", "↔"), ("<-", "←"), ("->", "→"),
        ("=>", "⇒"), ("<=", "≤"), (">=", "≥"), ("!=", "≠"), ("--", "—"), ("...", "…")] {
        if visible.ends_with(raw) { return Some((last - raw.len()..last, replacement)); }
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
    let (kind, toggleable) = command_kind(kind);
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
        Operation::texts(&context.block(id), "deleteText", source.delete_text(range)?),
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
    if toggleable {
        ops.push(Operation::new(context.block(&new_id), &["format"], "update", json!({"toggleable": true})));
    }
    if kind == "table_of_contents" {
        ops.push(Operation::new(context.block(&new_id), &["format"], "update", json!({"block_color": "gray"})));
    }
    let mut child = None;
    if matches!(kind, "callout" | "transclusion_container") {
        let child_id = context.new_block_id()?;
        ops.extend([
            create_block(context, &child_id, "text", &CrdtText::for_block_property(&child_id, "title"), Some(json!({})), true),
            set_parent(context, &child_id, &new_id),
            list(context, &new_id, "listBefore", &child_id, None),
        ]);
        if kind == "callout" {
            ops.push(Operation::new(context.block(&new_id), &["format"], "update",
                json!({"callout_version":2,"page_icon":"💡","block_color":"gray_background"})));
        }
        child = Some(child_id);
    }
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
    edited.extend(child);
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


#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientId, Pointer, Record};

    fn map() -> RecordMap {
        let mut map = RecordMap::new();
        map.insert(
            Pointer::block("img", "space"),
            Record::new(
                json!({
                    "id": "img", "type": "image", "version": 1, "alive": true, "space_id": "space",
                    "parent_id": "page", "parent_table": "block",
                    "format": {
                        "block_width": 300, "block_height": 200, "block_aspect_ratio": 0.75,
                        "block_full_width": false, "block_page_width": true,
                    },
                }),
                None,
            ),
        );
        map.insert(
            Pointer::block("text", "space"),
            Record::new(json!({"id": "text", "type": "text", "alive": true, "space_id": "space"}), None),
        );
        map
    }

    #[test]
    fn image_resize_actions_write_notions_format_shape() {
        let map = map();
        let ctx = EditContext::new("space", "user", ClientId::new(), 1000);
        let action = set_image_width(&map, &ctx, "img", 420.4).unwrap();
        assert_eq!(action.transaction.debug.user_action, "BlockResizer.handleDragEnd");
        let op = action.transaction.operations.iter().find(|op| op.path.as_slice() == ["format"]).unwrap();
        assert_eq!(op.command, "update");
        assert_eq!(op.args, json!({
            "block_height": null,
            "block_width": 420.0,
            "block_full_width": false,
            "block_page_width": false,
        }));
        let mut applied = map.clone();
        action.apply(&mut applied).unwrap();
        let image = applied.block("img").unwrap();
        assert_eq!(image.format()["block_width"], json!(420.0));
        assert_eq!(image.format()["block_height"], Value::Null);
        assert_eq!(image.format()["block_full_width"], json!(false));
        assert_eq!(image.format()["block_page_width"], json!(false));

        let full = set_image_full_width(&applied, &ctx, "img", 1400.0).unwrap();
        let op = full.transaction.operations.iter().find(|op| op.path.as_slice() == ["format"]).unwrap();
        assert_eq!(op.args, json!({
            "block_height": null,
            "block_width": 1400.0,
            "block_full_width": true,
            "block_page_width": false,
        }));
        let mut with_full = applied.clone();
        full.apply(&mut with_full).unwrap();
        let image = with_full.block("img").unwrap();
        assert_eq!(image.format()["block_full_width"], json!(true));
        assert_eq!(image.format()["block_width"], json!(1400.0));
        // Undo restores the previous width and flags.
        with_full.apply_operations(&full.inverse).unwrap();
        let image = with_full.block("img").unwrap();
        assert_eq!(image.format()["block_full_width"], json!(false));
        assert_eq!(image.format()["block_width"], json!(420.0));
    }

    #[test]
    fn image_resize_actions_reject_non_images_and_bad_widths() {
        let map = map();
        let ctx = EditContext::new("space", "user", ClientId::new(), 1000);
        assert!(set_image_width(&map, &ctx, "text", 100.0).is_err());
        assert!(set_image_full_width(&map, &ctx, "missing", 100.0).is_err());
        for width in [0.0, -10.0, f64::NAN, f64::INFINITY] {
            assert!(set_image_width(&map, &ctx, "img", width).is_err());
            assert!(set_image_full_width(&map, &ctx, "img", width).is_err());
        }
    }
}
