//! Pasting copied blocks: new block trees after/before a block, filling an empty block, and
//! rich (annotated) text into an existing block.
use std::ops::Range;

use serde_json::Map;

use super::*;
use crate::{Mark, Span};

/// One block to paste, with its subtree. `properties` holds the non-title properties in wire
/// shape (`checked`, `language`, …), `format` the block format (`block_color`, `page_icon`,
/// `toggleable`, …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PasteBlock {
    pub kind: String,
    pub text: String,
    pub spans: Vec<Span>,
    pub properties: Map<String, Value>,
    pub format: Map<String, Value>,
    pub children: Vec<PasteBlock>,
}

impl PasteBlock {
    pub fn new(kind: impl Into<String>, text: impl Into<String>) -> Self {
        Self { kind: kind.into(), text: text.into(), ..Self::default() }
    }
}

/// Block types a paste can create.
pub fn pasteable_kind(kind: &str) -> bool {
    (is_text(kind) && kind != "page") || kind == "divider" || kind == "transclusion_reference"
}

/// Where new blocks go, relative to an existing block (as siblings).
#[derive(Clone, Copy, Debug)]
pub enum PastePosition<'a> {
    After(&'a str),
    Before(&'a str),
}

/// Create `blocks` (with their children) as siblings next to an existing block. The caret
/// lands at the end of the last created block in document order.
pub fn insert_blocks(
    map: &RecordMap,
    context: &EditContext,
    position: PastePosition<'_>,
    blocks: &[PasteBlock],
) -> Result<Action> {
    if blocks.is_empty() {
        return Err(ModelError::Unavailable("nothing to paste"));
    }
    let anchor = match position {
        PastePosition::After(id) | PastePosition::Before(id) => id,
    };
    let parent = parent(map, context, block(map, context, anchor)?)?;
    let client = ClientId::new();
    let mut ops = Vec::new();
    let mut edited = Vec::new();
    let mut last = None;
    let mut previous: Option<String> = None;
    for pasted in blocks {
        let (command, anchor) = match (&previous, position) {
            (Some(previous), _) => ("listAfter", previous.as_str()),
            (None, PastePosition::After(id)) => ("listAfter", id),
            (None, PastePosition::Before(id)) => ("listBefore", id),
        };
        let id = create_tree(
            context, &client, parent.id, command, Some(anchor), pasted, &mut ops, &mut edited,
            &mut last,
        )?;
        previous = Some(id);
    }
    edited.push(parent.id.to_owned());
    let touched: Vec<_> = edited.iter().map(String::as_str).collect();
    let caret = last.map_or(CaretHint::Keep, |(id, len)| CaretHint::text(id, len));
    build(map, context, "paste", ops, &touched, caret)
}

#[allow(clippy::too_many_arguments)]
fn create_tree(
    context: &EditContext,
    client: &ClientId,
    parent: &str,
    command: &str,
    anchor: Option<&str>,
    pasted: &PasteBlock,
    ops: &mut Vec<Operation>,
    edited: &mut Vec<String>,
    last: &mut Option<(String, usize)>,
) -> Result<String> {
    if !pasteable_kind(&pasted.kind) {
        return Err(ModelError::Unavailable("block type cannot be pasted"));
    }
    let id = context.new_block_id()?;
    let pointer = context.block(&id);
    let mut text = CrdtText::for_block_property(&id, "title");
    let format = (!pasted.format.is_empty()).then(|| Value::Object(pasted.format.clone()));
    ops.push(create_block(context, &id, &pasted.kind, &text, format, false));
    ops.push(set_parent(context, &id, parent));
    ops.push(list(context, parent, command, &id, anchor));
    let mut properties = pasted.properties.clone();
    properties.remove("title");
    if !properties.is_empty() {
        // Like `duplicate`: a new block takes its properties in a plain update.
        ops.push(Operation::update(pointer.clone(), json!({ "properties": properties })));
    }
    if pasted.kind != "divider" && !pasted.text.is_empty() {
        ops.push(Operation::text(
            pointer.clone(),
            "insertText",
            text.insert_copy(client, 0, &pasted.text)?,
        ));
        annotate(&mut text, client, &pointer, 0, &pasted.text, &pasted.spans, ops)?;
    }
    edited.push(id.clone());
    if pasted.kind != "transclusion_reference" {
        // A synced reference has no text of its own to put the caret in.
        *last = Some((id.clone(), pasted.text.len()));
    }
    for child in &pasted.children {
        create_tree(context, client, &id, "listAfter", None, child, ops, edited, last)?;
    }
    Ok(id)
}

fn annotate(
    text: &mut CrdtText,
    client: &ClientId,
    pointer: &Pointer,
    at: usize,
    content: &str,
    spans: &[Span],
    ops: &mut Vec<Operation>,
) -> Result<()> {
    for span in spans {
        let range = span.range.start.min(content.len())..span.range.end.min(content.len());
        if range.is_empty() || matches!(span.mark, Mark::Unknown(_)) {
            continue;
        }
        if !content.is_char_boundary(range.start) || !content.is_char_boundary(range.end) {
            continue;
        }
        ops.extend(Operation::texts(
            pointer,
            "addAnnotation",
            text.add_annotation(client, at + range.start..at + range.end, &span.mark)?,
        ));
    }
    Ok(())
}

/// Turn an existing (empty) block into the pasted block: its type, format, properties, text
/// and children. Used when a paste lands in an empty line, like Notion.
pub fn fill_block(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    pasted: &PasteBlock,
) -> Result<Action> {
    let current = block(map, context, id)?;
    if !pasteable_kind(&pasted.kind) {
        return Err(ModelError::Unavailable("block type cannot be pasted"));
    }
    let mut text = editable_text(map, current)?;
    let pointer = context.block(id);
    let mut ops = Vec::new();
    if current.block_type() != pasted.kind {
        ops.push(Operation::update(pointer.clone(), json!({ "type": pasted.kind })));
    }
    let mut format = pasted.format.clone();
    if current.format()["toggleable"].as_bool() == Some(true) && !format.contains_key("toggleable") {
        format.insert("toggleable".into(), Value::Null);
    }
    if !current.format()["list_start_index"].is_null() && !format.contains_key("list_start_index") {
        format.insert("list_start_index".into(), Value::Null);
    }
    if !format.is_empty() {
        ops.push(Operation::new(pointer.clone(), &["format"], "update", Value::Object(format)));
    }
    for (key, value) in pasted.properties.iter().filter(|(key, _)| *key != "title") {
        // Existing blocks need the high-level property operation (see `toggle_todo`).
        let mut op = Operation::new(
            pointer.clone(),
            &["properties"],
            "updateBlockPropertyValue",
            json!({ "primitiveOp": { "command": "update", "args": { key.as_str(): value } } }),
        );
        op.additional_updated_pointers.push(pointer.clone());
        ops.push(op);
    }
    let start = text.len();
    if pasted.kind != "divider" && !pasted.text.is_empty() {
        ops.push(Operation::text(
            pointer.clone(),
            "insertText",
            text.insert_text(&context.client_id, start, &pasted.text)?,
        ));
        annotate(&mut text, &context.client_id, &pointer, start, &pasted.text, &pasted.spans, &mut ops)?;
    }
    let mut edited = vec![id.to_owned()];
    let mut last = Some((id.to_owned(), start + pasted.text.len()));
    let client = ClientId::new();
    for child in &pasted.children {
        create_tree(context, &client, id, "listAfter", None, child, &mut ops, &mut edited, &mut last)?;
    }
    if ops.is_empty() {
        return Err(ModelError::Unavailable("empty edit"));
    }
    let touched: Vec<_> = edited.iter().map(String::as_str).collect();
    let caret = last.map_or(CaretHint::Keep, |(id, len)| CaretHint::text(id, len));
    build(map, context, "paste", ops, &touched, caret)
}

/// Replace `range` of a block's text with annotated text (bold, links, colours, mentions).
pub fn replace_rich_text(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    range: Range<usize>,
    content: &str,
    spans: &[Span],
) -> Result<Action> {
    let current = block(map, context, id)?;
    let mut text = editable_text(map, current)?;
    let pointer = context.block(id);
    let mut ops = Vec::new();
    if !range.is_empty() {
        ops.extend(Operation::texts(&pointer, "deleteText", text.delete_text(range.clone())?));
    }
    if !content.is_empty() {
        ops.push(Operation::text(
            pointer.clone(),
            "insertText",
            text.insert_text(&context.client_id, range.start, content)?,
        ));
        annotate(&mut text, &context.client_id, &pointer, range.start, content, spans, &mut ops)?;
    }
    if ops.is_empty() {
        return Err(ModelError::Unavailable("empty edit"));
    }
    let action = if current.block_type() == "code" { "CodeBlockValue.handleMutation" } else { "Text.handleMutation" };
    build(map, context, action, ops, &[id], CaretHint::text(id, range.start + content.len()))
}