mod navigation;
mod pages;
mod paste;

use super::*;
use super::columns::{cleanup_empty_columns, column_parent};
use rustc_hash::FxHashSet;

pub use navigation::{Direction, DropSide, drop_blocks, indent, move_blocks, outdent};
pub use pages::{PageDestination, create_page, duplicate};
pub use paste::{PasteBlock, PastePosition, fill_block, insert_blocks, pasteable_kind, replace_rich_text};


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
    // Like Notion: Enter in an empty list item or quote turns it into text.
    if (is_list(kind) || kind == "quote") && source.is_empty() && offset == 0 {
        return turn_to_text(map, context, id);
    }
    if kind == "equation" {
        // An equation is one formula: Enter continues in a new text block below.
        return insert_text_after(map, context, current);
    }
    if offset > source.len() {
        return Err(ModelError::InvalidRange);
    }
    // Like Notion: Enter at the very start of a filled heading, list item, quote, callout,
    // toggle … pushes the block down instead of moving its text into a plain paragraph.
    // An empty line (same kind for list items) appears above, the caret stays put.
    if offset == 0 && !source.is_empty() && !matches!(kind, "text" | "page") {
        return insert_before(map, context, current);
    }

    // A callout's own line continues inside the callout (its first child), like Notion.
    let child = kind == "page" || kind == "callout" || ((kind == "toggle" || current.format()["toggleable"].as_bool() == Some(true)) && toggle_open);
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
        let (split, moved) = source.enter_split(&context.client_id, offset, &new_id, &mut target)?;
        if let Some(split) = split {
            ops.push(Operation::text(context.block(id), "splitText", split));
        }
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
    if is_list(kind) || matches!(kind, "toggle" | "quote" | "callout") {
        return turn_to_text(map, context, id);
    }
    if matches!(kind, "code" | "equation") {
        // Never merge a code block or formula into the text above: an empty one turns
        // into text, a filled one keeps the caret where it is.
        return if editable_text(map, current)?.is_empty() {
            turn_to_text(map, context, id)
        } else {
            build(map, context, "textBackspaceActions.textBackspaceAtBeginning", Vec::new(), &[], CaretHint::text(id, 0))
        };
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

/// A new empty block right before `current` (a list item for list items, text otherwise);
/// the caret stays at the start of `current`.
fn insert_before(map: &RecordMap, context: &EditContext, current: Block<'_>) -> Result<Action> {
    let parent = parent(map, context, current)?;
    let new_id = context.new_block_id()?;
    let target = CrdtText::for_block_property(&new_id, "title");
    let kind = current.block_type();
    let new_type = if is_list(kind) { kind } else { "text" };
    let ops = vec![
        create_block(context, &new_id, new_type, &target, None, false),
        set_parent(context, &new_id, parent.id),
        list(context, parent.id, "listBefore", &new_id, Some(current.id)),
    ];
    build(map, context, "Text.handleEnter", ops, &[new_id.as_str(), parent.id], CaretHint::text(current.id, 0))
}

/// A new empty text block right after `current`, caret in it.
fn insert_text_after(map: &RecordMap, context: &EditContext, current: Block<'_>) -> Result<Action> {
    let parent = parent(map, context, current)?;
    let new_id = context.new_block_id()?;
    let target = CrdtText::for_block_property(&new_id, "title");
    let ops = vec![
        create_block(context, &new_id, "text", &target, None, false),
        set_parent(context, &new_id, parent.id),
        list(context, parent.id, "listAfter", &new_id, Some(current.id)),
    ];
    build(map, context, "Text.handleEnter", ops, &[new_id.as_str(), parent.id], CaretHint::text(&new_id, 0))
}

/// Dissolve a container (callout): its children take its place, in order, and the
/// container is removed. Backspace at the start of a callout's first line does this,
/// like turning a callout with its text into plain text in Notion.
pub fn unwrap_container(map: &RecordMap, context: &EditContext, id: &str) -> Result<Action> {
    let container = block(map, context, id)?;
    let parent = parent(map, context, container)?;
    let children: Vec<&str> = container.content_ids().collect();
    let mut ops = Vec::new();
    let mut anchor = container.id;
    for child in &children {
        ops.extend([
            list(context, container.id, "listRemove", child, None),
            set_parent(context, child, parent.id),
            list(context, parent.id, "listAfter", child, Some(anchor)),
        ]);
        anchor = child;
    }
    ops.extend(remove(context, container.id, parent.id));
    let mut touched: Vec<&str> = children.clone();
    touched.push(container.id);
    let caret = match children.first() {
        Some(first) => CaretHint::text(*first, 0),
        None => CaretHint::Clear,
    };
    build(map, context, "textBackspaceActions.textBackspaceAtBeginning", ops, &touched, caret)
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

/// The column a block lives in (its nearest column ancestor), if any.
fn column_ancestor(map: &RecordMap, id: &str) -> Option<String> {
    let mut seen = FxHashSet::default();
    let mut at = id.to_owned();
    loop {
        let block = map.block(&at)?;
        if block.block_type() == "column" {
            return Some(block.id.to_owned());
        }
        if block.parent_table() != Some("block") {
            return None;
        }
        let next = block.parent_id()?.to_owned();
        if !seen.insert(next.clone()) {
            return None;
        }
        at = next;
    }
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
    if column_ancestor(map, source.id) != column_ancestor(map, target.id) {
        return Err(ModelError::NoOp("cannot merge across columns"));
    }
    let source_parent = parent(map, context, source)?;
    let mut from = editable_text(map, source)?;
    let mut to = editable_text(map, target)?;
    from.require_structural_editable()?;
    to.require_structural_editable()?;
    let caret = CaretHint::text(target.id, to.len());
    let mut ops = Vec::new();
    if !from.is_empty() {
        let (split, moved) = from.merge_into(&context.client_id, target.id, &mut to)?;
        ops.push(Operation::text(context.block(source.id), "splitText", split));
        ops.push(Operation::text(context.block(source.id), "moveTextSlice", moved));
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

pub fn delete_blocks<'a>(map: &'a RecordMap, context: &EditContext, ids: &[&'a str]) -> Result<Action> {
    // A callout (v2) keeps its text in its children: deleting all of them deletes the
    // callout too, instead of leaving an empty box behind.
    let mut ids = ids.to_vec();
    loop {
        let emptied = ids.iter().find_map(|id| {
            let block = map.block(id).filter(|b| b.parent_table() == Some("block"))?;
            let parent = map.block(block.parent_id()?)?;
            let callout = parent.block_type() == "callout"
                && parent.format()["callout_version"].as_u64() == Some(2);
            (callout
                && !ids.contains(&parent.id)
                && parent
                    .content_ids()
                    .filter(|child| map.block(child).is_some_and(|c| c.alive()))
                    .all(|child| ids.contains(&child)))
            .then_some(parent.id)
        });
        let Some(parent) = emptied else { break };
        ids.push(parent);
    }
    let blocks = navigation::selected_roots(map, context, &ids)?;
    let gone: FxHashSet<String> = blocks.iter().map(|b| b.id.to_owned()).collect();
    let candidates: Vec<String> = blocks.iter().filter_map(|b| column_parent(map, b.id)).collect();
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
    let mut cleaned = Vec::new();
    cleanup_empty_columns(map, context, &candidates, &gone, &mut ops, &mut cleaned);
    let mut touched: Vec<String> = edited.iter().map(|id| (*id).to_owned()).collect();
    touched.extend(cleaned);
    let touched: Vec<&str> = touched.iter().map(String::as_str).collect();
    build(
        map,
        context,
        "selectableBlockActions.removeBlocksWithMaybeConfirmation",
        ops,
        &touched,
        CaretHint::Clear,
    )
}
