//! Notion columns: creating a column_list (slash), resizing neighbouring columns and
//! keeping the column tree healthy when blocks leave a column.
use rustc_hash::FxHashSet;

use super::*;

/// Number of columns the slash menu can create.
pub const MIN_COLUMNS: usize = 2;
pub const MAX_COLUMNS: usize = 5;

/// Replace the typed slash block with a column_list of `count` columns, each holding
/// one empty text block. One transaction, shaped like Notion's insert action.
pub fn create_columns(map: &RecordMap, ctx: &EditContext, slash_id: &str, count: usize) -> Result<Action> {
    if !(MIN_COLUMNS..=MAX_COLUMNS).contains(&count) {
        return Err(ModelError::Unavailable("invalid column count"));
    }
    let source = block(map, ctx, slash_id)?;
    let parent = parent(map, ctx, source)?;
    let list_id = ctx.new_block_id()?;
    let empty = CrdtText::empty();
    let ratio = 1.0 / count as f64;
    let mut ops = Vec::new();
    let mut edited = vec![list_id.clone()];
    let mut columns = Vec::new();
    let mut blocks = Vec::new();
    for _ in 0..count {
        let column_id = ctx.new_block_id()?;
        let text_id = ctx.new_block_id()?;
        columns.push((column_id, text_id.clone()));
        blocks.push(text_id);
    }
    // The column_list record first, then its columns and each column's empty text.
    ops.push(create_block(ctx, &list_id, "column_list", &empty, None, false));
    ops.push(set_parent(ctx, &list_id, parent.id));
    for (column_id, _text_id) in &columns {
        ops.push(create_block(
            ctx,
            column_id,
            "column",
            &empty,
            Some(json!({ "column_ratio": ratio })),
            false,
        ));
        ops.push(set_parent(ctx, column_id, &list_id));
        ops.push(list(ctx, &list_id, "listAfter", column_id, None));
        edited.push(column_id.clone());
    }
    for (column_id, text_id) in &columns {
        ops.push(create_block(ctx, text_id, "text", &CrdtText::empty(), None, false));
        ops.push(set_parent(ctx, text_id, column_id));
        ops.push(list(ctx, column_id, "listAfter", text_id, None));
        edited.push(text_id.clone());
    }
    ops.push(list(ctx, parent.id, "listAfter", &list_id, Some(slash_id)));
    ops.extend(remove(ctx, slash_id, parent.id));
    edited.push(slash_id.to_owned());
    let caret = CaretHint::text(blocks[0].clone(), 0);
    let edited_refs: Vec<&str> = edited.iter().map(String::as_str).collect();
    build(map, ctx, "actionRegistry.createInsertAction", ops, &edited_refs, caret)
}

/// Write both neighbouring columns' `format.column_ratio` in one transaction (column resize).
pub fn resize_columns(
    map: &RecordMap,
    ctx: &EditContext,
    list_id: &str,
    left: &str,
    right: &str,
    left_ratio: f64,
    right_ratio: f64,
) -> Result<Action> {
    let list = block(map, ctx, list_id)?;
    if list.block_type() != "column_list" {
        return Err(ModelError::Unavailable("not a column list"));
    }
    if !left_ratio.is_finite() || !right_ratio.is_finite() || left_ratio <= 0.0 || right_ratio <= 0.0 {
        return Err(ModelError::Unavailable("invalid column ratio"));
    }
    let children: Vec<&str> = list.content_ids().collect();
    if !children.contains(&left) || !children.contains(&right) || left == right {
        return Err(ModelError::Unavailable("unknown column"));
    }
    let sum = left_ratio + right_ratio;
    let (left_ratio, right_ratio) = (left_ratio / sum, right_ratio / sum);
    let ops = vec![
        Operation::new(ctx.block(left), &["format"], "update", json!({ "column_ratio": left_ratio })),
        Operation::new(ctx.block(right), &["format"], "update", json!({ "column_ratio": right_ratio })),
    ];
    build(map, ctx, "columnActions.resizeColumn", ops, &[left, right, list_id], CaretHint::Keep)
}

/// Current ratios of a list of columns, with missing ones sharing what is left evenly.
fn ratios_of(map: &RecordMap, ids: &[String]) -> Vec<f64> {
    let mut values: Vec<Option<f64>> = ids
        .iter()
        .map(|id| {
            map.block(id)
                .and_then(|b| b.format()["column_ratio"].as_f64())
                .filter(|r| r.is_finite() && *r > 0.0)
        })
        .collect();
    let present: f64 = values.iter().flatten().sum();
    let missing = values.iter().filter(|v| v.is_none()).count();
    if missing > 0 {
        let each = ((1.0 - present).max(0.0)) / missing as f64;
        let each = if each > 0.0 { each } else { 1.0 / ids.len().max(1) as f64 };
        for value in &mut values {
            if value.is_none() {
                *value = Some(each);
            }
        }
    }
    let mut ratios: Vec<f64> = values.into_iter().map(|v| v.unwrap_or(0.0)).collect();
    let total: f64 = ratios.iter().sum();
    if total > 0.0 {
        for ratio in &mut ratios {
            *ratio /= total;
        }
    } else if !ratios.is_empty() {
        let each = 1.0 / ratios.len() as f64;
        ratios.fill(each);
    }
    ratios
}

/// The column a block sits in (its parent, when that is a column block).
pub(crate) fn column_parent(map: &RecordMap, id: &str) -> Option<String> {
    let block = map.block(id)?;
    if block.parent_table().is_some_and(|t| t != "block") {
        return None;
    }
    let parent = block.parent_id()?;
    map.block(parent)
        .filter(|b| b.block_type() == "column")
        .map(|b| b.id.to_owned())
}

/// Remove columns that lost their last block and keep the column tree valid:
/// with two or more columns left their ratios are normalised; with one column left the
/// column_list unwraps (its blocks move to the list's place and the list is removed);
/// with none left the empty column_list is removed too. `gone` holds blocks already
/// removed or moved away by the caller; cleanup ops are appended to `ops` and every
/// touched record id to `touched` (all in the same transaction as the caller).
pub(crate) fn cleanup_empty_columns(
    map: &RecordMap,
    ctx: &EditContext,
    candidates: &[String],
    gone: &FxHashSet<String>,
    ops: &mut Vec<Operation>,
    touched: &mut Vec<String>,
) {
    let mut gone = gone.clone();
    let mut queue: Vec<String> = candidates.to_vec();
    let mut done = FxHashSet::default();
    while let Some(column_id) = queue.pop() {
        if !done.insert(column_id.clone()) || gone.contains(&column_id) {
            continue;
        }
        let Some(column) = map.block(&column_id) else { continue };
        if !column.alive() || column.block_type() != "column" {
            continue;
        }
        let has_children = column
            .content_ids()
            .any(|child| !gone.contains(child) && map.block(child).is_some_and(|b| b.alive()));
        if has_children {
            continue;
        }
        let Some(list_id) = column.parent_id().map(str::to_owned) else { continue };
        let Some(list_block) = map.block(&list_id) else { continue };
        if list_block.block_type() != "column_list" || !list_block.alive() {
            continue;
        }
        let Some(list_parent_id) = list_block.parent_id().map(str::to_owned) else { continue };
        let Some(list_parent) = map.block(&list_parent_id) else { continue };
        // Drop the emptied column from its list.
        ops.extend(remove(ctx, &column_id, &list_id));
        gone.insert(column_id.clone());
        touched.push(column_id.clone());
        touched.push(list_id.clone());

        let remaining: Vec<String> = list_block
            .content_ids()
            .filter(|child| {
                *child != column_id
                    && !gone.contains(*child)
                    && map.block(child).is_some_and(|b| b.alive())
            })
            .map(str::to_owned)
            .collect();
        match remaining.len() {
            0 => {
                // No columns left: remove the empty column_list as well.
                ops.extend(remove(ctx, &list_id, &list_parent_id));
                gone.insert(list_id.clone());
                touched.push(list_id.clone());
                touched.push(list_parent_id.clone());
                if list_parent.block_type() == "column" {
                    queue.push(list_parent_id);
                }
            }
            1 => {
                // One column left: unwrap it into the column_list's place in its parent.
                let last = &remaining[0];
                let children: Vec<String> = map
                    .block(last)
                    .map(|b| {
                        b.content_ids()
                            .filter(|child| {
                                !gone.contains(*child)
                                    && map.block(child).is_some_and(|c| c.alive())
                            })
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut anchor = list_id.clone();
                for child in children {
                    ops.push(list(ctx, last, "listRemove", &child, None));
                    ops.push(set_parent(ctx, &child, &list_parent_id));
                    ops.push(list(ctx, &list_parent_id, "listAfter", &child, Some(&anchor)));
                    anchor = child.clone();
                    touched.push(child);
                }
                ops.extend(remove(ctx, last, &list_id));
                gone.insert(last.clone());
                touched.push(last.clone());
                ops.extend(remove(ctx, &list_id, &list_parent_id));
                gone.insert(list_id.clone());
                touched.push(list_id.clone());
                touched.push(list_parent_id.clone());
                if list_parent.block_type() == "column" {
                    queue.push(list_parent_id);
                }
            }
            _ => {
                // Redistribute the ratios of the remaining columns evenly by proportion.
                let ratios = ratios_of(map, &remaining);
                for (id, ratio) in remaining.iter().zip(ratios) {
                    ops.push(Operation::new(
                        ctx.block(id),
                        &["format"],
                        "update",
                        json!({ "column_ratio": ratio }),
                    ));
                    touched.push(id.clone());
                }
            }
        }
    }
}
