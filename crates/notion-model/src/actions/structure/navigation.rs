use rustc_hash::{FxHashMap, FxHashSet};

use super::*;
use super::columns::cleanup_empty_columns;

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
    let mut column_candidates = Vec::new();
    let mut gone = FxHashSet::default();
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
        if old.block_type() == "column" && old.id != destination.id {
            column_candidates.push(old.id.to_owned());
            gone.insert(child.id.to_owned());
        }
    }
    if destination.block_type() != "page" { touched.push(destination.id); }
    let mut cleaned = Vec::new();
    cleanup_empty_columns(map, context, &column_candidates, &gone, &mut ops, &mut cleaned);
    touched.extend(cleaned.iter().map(String::as_str));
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
    let mut touched: Vec<String> = Vec::new();
    let mut placements: FxHashMap<(String, &'static str, Option<String>), &str> = FxHashMap::default();
    let mut column_candidates = Vec::new();
    let mut gone = FxHashSet::default();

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
        let in_column = parent.block_type() == "column";
        // A block at the edge of a column steps out beside the whole column_list, never
        // into it (column_list may only contain column blocks).
        let outside_column: Option<(String, String)> = in_column
            .then(|| {
                let list_id = parent.parent_id()?;
                let list = map.block(list_id).filter(|b| b.block_type() == "column_list")?;
                if list.parent_table().is_some_and(|t| t != "block") { return None; }
                let outer = list.parent_id()?;
                map.block(outer)?;
                Some((outer.to_owned(), list.id.to_owned()))
            })
            .flatten();
        let grandparent = parent.parent_id().filter(|_| parent.parent_table() == Some("block") && parent.block_type() != "page");
        let placement: Option<(String, &'static str, Option<String>)> = match action {
            Placement::Indent => previous.map(|id| (id.to_owned(), "listAfter", None)),
            Placement::Outdent => match &outside_column {
                Some((outer, list)) => Some((outer.clone(), "listAfter", Some(list.clone()))),
                None => grandparent.map(|id| (id.to_owned(), "listAfter", Some(parent.id.to_owned()))),
            },
            Placement::Move(Direction::Up) => match previous {
                Some(id) if nest_on_move(map, id, child) => Some((id.to_owned(), "listBefore", None)),
                Some(id) => Some((parent.id.to_owned(), "listBefore", Some(id.to_owned()))),
                None => match &outside_column {
                    Some((outer, list)) => Some((outer.clone(), "listBefore", Some(list.clone()))),
                    None => grandparent.map(|id| (id.to_owned(), "listBefore", Some(parent.id.to_owned()))),
                },
            },
            Placement::Move(Direction::Down) => match next {
                Some(id) if nest_on_move(map, id, child) => Some((id.to_owned(), "listBefore", None)),
                Some(id) => Some((parent.id.to_owned(), "listAfter", Some(id.to_owned()))),
                None => match &outside_column {
                    Some((outer, list)) => Some((outer.clone(), "listAfter", Some(list.clone()))),
                    None => grandparent.map(|id| (id.to_owned(), "listAfter", Some(parent.id.to_owned()))),
                },
            },
        };
        let Some((destination, command, anchor)) = placement else { continue };
        block(map, context, &destination)?;
        let key = (destination.clone(), command, anchor.clone());
        let prior = placements.insert(key, child.id);
        let (command, anchor) = prior.map_or((command, anchor.as_deref()), |id| ("listAfter", Some(id)));

        ops.extend(remove(context, child.id, parent.id));
        ops.push(set_parent(context, child.id, &destination));
        ops.push(list(context, &destination, command, child.id, anchor));
        touched.push(child.id.to_owned());
        // Include the list container affected by an indent/outdent. Page touches
        // in captures are throttled independently from the structural operations.
        if parent.block_type() != "page" || matches!(action, Placement::Move(Direction::Up)) { touched.push(parent.id.to_owned()); }
        if map.block(&destination).is_some_and(|block| block.block_type() != "page") {
            touched.push(destination.clone());
        }
        if in_column && destination != parent.id {
            column_candidates.push(parent.id.to_owned());
            gone.insert(child.id.to_owned());
        }
    }
    if ops.is_empty() { return Err(ModelError::NoOp("no move destination")); }
    let mut cleaned = Vec::new();
    cleanup_empty_columns(map, context, &column_candidates, &gone, &mut ops, &mut cleaned);
    touched.extend(cleaned);
    let name = match action {
        Placement::Indent => "Text.handleTab",
        Placement::Outdent => "Text.handleUntab",
        Placement::Move(Direction::Up) => "Text.handleMoveUp",
        Placement::Move(Direction::Down) => "Text.handleMoveDown",
    };
    let touched: Vec<&str> = touched.iter().map(String::as_str).collect();
    build(map, context, name, ops, &touched, CaretHint::Keep)
}

fn nest_on_move(map: &RecordMap, target: &str, child: Block<'_>) -> bool {
    (is_list(child.block_type()) || child.block_type() == "toggle") &&
        map.block(target).is_some_and(|target| is_list(target.block_type()) || target.block_type() == "toggle")
}
