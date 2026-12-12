use rustc_hash::{FxHashMap, FxHashSet};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Up, Down }

pub(super) fn is_ancestor<'a>(map: &'a RecordMap, ancestor: &str, mut id: &'a str) -> bool {
    let mut seen = FxHashSet::default();
    while let Some(block) = map.block(id) {
        let Some(parent) = block.parent_id().filter(|_| block.parent_table() == Some("block")) else {
            break;
        };
        if parent == ancestor { return true; }
        if !seen.insert(parent) { break; }
        id = parent;
    }
    false
}

pub(super) fn selected_roots<'a>(map: &'a RecordMap, context: &EditContext, ids: &[&'a str]) -> Result<Vec<Block<'a>>> {
    let mut seen = FxHashSet::default();
    let mut blocks = Vec::new();
    for id in ids.iter().copied().filter(|id| seen.insert(*id)) {
        let block = block(map, context, id)?;
        if !ids.iter().any(|&parent| parent != id && is_ancestor(map, parent, id)) {
            blocks.push(block);
        }
    }
    blocks.sort_by_cached_key(|block| {
        let mut key = Vec::new();
        let mut block = *block;
        let mut seen = FxHashSet::default();
        while block.parent_table() == Some("block")
            && let Some(parent) = block.parent_id().and_then(|id| map.block(id))
            && seen.insert(parent.id)
        {
            key.push(parent.content_ids().position(|id| id == block.id).unwrap_or(usize::MAX));
            block = parent;
        }
        key.reverse();
        (block.id, key)
    });
    Ok(blocks)
}

fn previous_block<'a>(parent: Block<'a>, child: &str) -> Option<&'a str> {
    let mut previous = None;
    for id in parent.content_ids() {
        if id == child { return previous; }
        previous = Some(id);
    }
    None
}

fn next_block<'a>(parent: Block<'a>, child: &str) -> Option<&'a str> {
    let mut ids = parent.content_ids();
    ids.find(|id| *id == child)?;
    ids.next()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropSide { Before, After, Child }

/// Move the outermost selected subtrees as one undoable edit. Anchor each
/// subsequent insertion to its predecessor, even when changing parents.
pub fn drop_blocks(map: &RecordMap, context: &EditContext, ids: &[&str], target: &str, side: DropSide) -> Result<Action> {
    let selected = selected_roots(map, context, ids)?;
    let target = block(map, context, target)?;
    if selected.is_empty() || selected.iter().any(|b| b.id == target.id || is_ancestor(map, b.id, target.id)) {
        return Err(ModelError::NoOp("invalid drop target"));
    }
    let destination = if side == DropSide::Child { target } else { parent(map, context, target)? };
    let (mut command, mut anchor) = match side {
        DropSide::Before => ("listBefore", Some(target.id)),
        DropSide::After => ("listAfter", Some(target.id)),
        DropSide::Child => ("listBefore", None),
    };
    let mut ops = Vec::new();
    let mut touched = Vec::new();
    let mut moved = Vec::new();
    for child in selected {
        let old = parent(map, context, child)?;
        ops.extend(remove(context, child.id, old.id));
        ops.push(set_parent(context, child.id, destination.id));
        ops.push(list(context, destination.id, command, child.id, anchor));
        command = "listAfter";
        anchor = Some(child.id);
        moved.push(child.id.to_owned());
        touched.push(child.id);
        if old.block_type() != "page" { touched.push(old.id); }
    }
    if destination.block_type() != "page" { touched.push(destination.id); }
    build(map, context, "selectableBlockActions.moveBlocks", ops, &touched, CaretHint::Blocks(moved))
}

pub fn indent(map: &RecordMap, context: &EditContext, ids: &[&str]) -> Result<Action> {
    relocate(map, context, ids, Placement::Indent)
}

pub fn outdent(map: &RecordMap, context: &EditContext, ids: &[&str]) -> Result<Action> {
    relocate(map, context, ids, Placement::Outdent)
}

pub fn move_blocks(map: &RecordMap, context: &EditContext, ids: &[&str], direction: Direction) -> Result<Action> {
    relocate(map, context, ids, Placement::Move(direction))
}

#[derive(Clone, Copy)]
enum Placement { Indent, Outdent, Move(Direction) }

fn relocate(map: &RecordMap, context: &EditContext, ids: &[&str], action: Placement) -> Result<Action> {
    let selected = selected_roots(map, context, ids)?;
    let selected_ids: FxHashSet<_> = selected.iter().map(|block| block.id).collect();
    let mut ops = Vec::new();
    let mut touched = Vec::new();
    let mut placements = FxHashMap::default();

    for child in selected {
        let parent = parent(map, context, child)?;
        let mut previous = previous_block(parent, child.id);
        while let Some(id) = previous.filter(|id| selected_ids.contains(id)) {
            previous = previous_block(parent, id);
        }
        let mut next = next_block(parent, child.id);
        while let Some(id) = next.filter(|id| selected_ids.contains(id)) {
            next = next_block(parent, id);
        }
        let grandparent = parent.parent_id().filter(|_| parent.parent_table() == Some("block") && parent.block_type() != "page");
        let placement = match action {
            Placement::Indent => previous.map(|id| (id, "listAfter", None)),
            Placement::Outdent => grandparent.map(|id| (id, "listAfter", Some(parent.id))),
            Placement::Move(Direction::Up) => match previous {
                Some(id) if nest_on_move(map, id, child) => Some((id, "listBefore", None)),
                Some(id) => Some((parent.id, "listBefore", Some(id))),
                None => grandparent.map(|id| (id, "listBefore", Some(parent.id))),
            },
            Placement::Move(Direction::Down) => match next {
                Some(id) if nest_on_move(map, id, child) => Some((id, "listBefore", None)),
                Some(id) => Some((parent.id, "listAfter", Some(id))),
                None => grandparent.map(|id| (id, "listAfter", Some(parent.id))),
            },
        };
        let Some((destination, command, anchor)) = placement else { continue };
        block(map, context, destination)?;
        let prior = placements.insert((destination, command, anchor), child.id);
        let (command, anchor) = prior.map_or((command, anchor), |id| ("listAfter", Some(id)));

        ops.extend(remove(context, child.id, parent.id));
        ops.push(set_parent(context, child.id, destination));
        ops.push(list(context, destination, command, child.id, anchor));
        touched.push(child.id);
        // Include the list container affected by an indent/outdent. Page touches
        // in captures are throttled independently from the structural operations.
        if parent.block_type() != "page" || matches!(action, Placement::Move(Direction::Up)) { touched.push(parent.id); }
        if map.block(destination).is_some_and(|block| block.block_type() != "page") {
            touched.push(destination);
        }
    }
    if ops.is_empty() { return Err(ModelError::NoOp("no move destination")); }
    let name = match action {
        Placement::Indent => "Text.handleTab",
        Placement::Outdent => "Text.handleUntab",
        Placement::Move(Direction::Up) => "Text.handleMoveUp",
        Placement::Move(Direction::Down) => "Text.handleMoveDown",
    };
    build(map, context, name, ops, &touched, CaretHint::Keep)
}

fn nest_on_move(map: &RecordMap, target: &str, child: Block<'_>) -> bool {
    (is_list(child.block_type()) || child.block_type() == "toggle") &&
        map.block(target).is_some_and(|target| is_list(target.block_type()) || target.block_type() == "toggle")
}
