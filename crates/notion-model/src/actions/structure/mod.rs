mod navigation;
mod pages;

use super::*;

pub use navigation::{Direction, indent, move_blocks, outdent};
pub use pages::{PageDestination, create_page, duplicate};

use crate::crdt::ItemId;

pub fn enter(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    offset: usize,
    toggle_open: bool,
) -> Result<Action> {
    let current = block(map, context, id)?;
    let mut source = editable_text(map, current)?;
    source.require_structural_editable()?;
    let kind = current.block_type();
    if kind == "code" {
        return super::text::type_text(map, context, id, offset, "\n");
    }
    if is_list(kind) && source.is_empty() && offset == 0 {
        return turn_to_text(map, context, id);
    }
    if offset > source.len() {
        return Err(ModelError::InvalidRange);
    }

    let child = kind == "page" || (kind == "toggle" && toggle_open);
    let parent = if child {
        current
    } else {
        parent(map, context, current)?
    };
    let new_id = context.new_block_id()?;
    let mut target = CrdtText::for_block_property(&new_id, "title");
    let new_type = if is_list(kind) { kind } else { "text" };
    let mut ops = vec![
        create_block(context, &new_id, new_type, &target, None, false),
        set_parent(context, &new_id, parent.id),
        list(
            context,
            parent.id,
            if child { "listBefore" } else { "listAfter" },
            &new_id,
            (!child).then_some(id),
        ),
    ];
    if offset < source.len() {
        let split = source.split_text(&context.client_id, offset)?;
        let start: ItemId = serde_json::from_value(split["id"].clone())?;
        let moved = source.move_text_slice_into_block(&start, &new_id, &mut target)?;
        ops.push(Operation::text(context.block(id), "splitText", split));
        ops.push(Operation::text(
            context.block(id),
            "moveTextSliceIntoBlock",
            moved,
        ));
    }
    let edited = [
        new_id.as_str(),
        if offset < source.len() + target.len() {
            id
        } else {
            parent.id
        },
    ];
    build(
        map,
        context,
        "Text.handleEnter",
        ops,
        &edited,
        CaretHint::text(&new_id, 0),
    )
}

pub fn backspace_at_start(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    previous: Option<&str>,
) -> Result<Action> {
    let current = block(map, context, id)?;
    let kind = current.block_type();
    if is_list(kind) || matches!(kind, "toggle" | "quote") {
        return turn_to_text(map, context, id);
    }
    let Some(previous_id) = previous else {
        return Err(ModelError::Unavailable("no preceding block"));
    };
    let previous = block(map, context, previous_id)?;
    let current_text = editable_text(map, current)?;
    if is_heading(kind) && current_text.is_empty() {
        let parent = parent(map, context, current)?;
        let caret = if is_text(previous.block_type()) {
            CaretHint::text(previous.id, editable_text(map, previous)?.len())
        } else {
            CaretHint::Blocks(vec![previous.id.into()])
        };
        return build(
            map,
            context,
            "textBackspaceActions.textBackspaceAtBeginning",
            remove(context, id, parent.id).into(),
            &[id],
            caret,
        );
    }
    if !is_text(previous.block_type()) {
        return build(
            map,
            context,
            "textBackspaceActions.textBackspaceAtBeginning",
            Vec::new(),
            &[],
            CaretHint::Blocks(vec![previous_id.into()]),
        );
    }
    if previous.block_type() == "page" && !current_text.is_empty() {
        return build(
            map,
            context,
            "textBackspaceActions.textBackspaceAtBeginning",
            Vec::new(),
            &[],
            CaretHint::text(previous.id, editable_text(map, previous)?.len()),
        );
    }
    merge(
        map,
        context,
        current,
        previous,
        "textBackspaceActions.textBackspaceAtBeginning",
    )
}

pub fn delete_forward(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    next: &str,
) -> Result<Action> {
    let target = block(map, context, id)?;
    let source = block(map, context, next)?;
    let action = "textDeleteActions.textDeleteAtEnd";
    if !is_text(source.block_type()) || source.block_type() == "page" {
        return build(
            map,
            context,
            action,
            Vec::new(),
            &[],
            CaretHint::Blocks(vec![next.into()]),
        );
    }
    merge(map, context, source, target, action)
}

fn turn_to_text(map: &RecordMap, context: &EditContext, id: &str) -> Result<Action> {
    build(
        map,
        context,
        "textBackspaceActions.annotatedContentBlockBackspaceAtBeginning",
        vec![Operation::update(
            context.block(id),
            json!({ "type": "text" }),
        )],
        &[id],
        CaretHint::text(id, 0),
    )
}

fn merge(
    map: &RecordMap,
    context: &EditContext,
    source: Block<'_>,
    target: Block<'_>,
    action: &str,
) -> Result<Action> {
    if navigation::is_ancestor(map, source.id, target.id) || source.id == target.id {
        return Err(ModelError::Unavailable("merge would create a cycle"));
    }
    let source_parent = parent(map, context, source)?;
    let mut from = editable_text(map, source)?;
    let mut to = editable_text(map, target)?;
    from.require_structural_editable()?;
    to.require_structural_editable()?;
    let caret = CaretHint::text(target.id, to.len());
    let mut ops = Vec::new();
    if !from.is_empty() {
        let split = from.split_text(&context.client_id, 0)?;
        let start: ItemId = serde_json::from_value(split["id"].clone())?;
        match from.move_text_slice(&start, target.id, &mut to) {
            Ok(moved) => {
                ops.push(Operation::text(
                    context.block(source.id),
                    "splitText",
                    split,
                ));
                ops.push(Operation::text(
                    context.block(source.id),
                    "moveTextSlice",
                    moved,
                ));
            }
            Err(ModelError::Crdt("overlapping slice identities")) => {
                let start = to.len();
                let text = from.visible_text();
                ops.push(Operation::text(
                    context.block(target.id),
                    "insertText",
                    to.insert_text(&context.client_id, start, &text)?,
                ));
                for span in from.spans() {
                    ops.push(Operation::text(
                        context.block(target.id),
                        "addAnnotation",
                        to.add_annotation(
                            &context.client_id,
                            start + span.range.start..start + span.range.end,
                            &span.mark,
                        )?,
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    for child in source.content_ids() {
        ops.extend([
            list(context, source.id, "listRemove", child, None),
            set_parent(context, child, target.id),
            list(context, target.id, "listAfter", child, None),
        ]);
    }
    ops.extend(remove(context, source.id, source_parent.id));
    build(map, context, action, ops, &[source.id], caret)
}

pub fn delete_blocks(map: &RecordMap, context: &EditContext, ids: &[&str]) -> Result<Action> {
    let blocks = navigation::selected_roots(map, context, ids)?;
    let mut ops = Vec::new();
    let mut edited = Vec::new();
    for block in blocks {
        let parent_id = block
            .parent_id()
            .ok_or(ModelError::Unavailable("no parent"))?;
        if block.parent_table() == Some("block") {
            ops.extend(remove(context, block.id, parent_id));
        } else {
            ops.push(Operation::update(
                context.block(block.id),
                json!({ "alive": false }),
            ));
        }
        edited.push(block.id);
    }
    build(
        map,
        context,
        "selectableBlockActions.removeBlocksWithMaybeConfirmation",
        ops,
        &edited,
        CaretHint::Clear,
    )
}
