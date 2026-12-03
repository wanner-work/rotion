//! Simple table operations. Cell contents are legacy rich text, not CRDT text.
use super::*;

fn table<'a>(map: &'a RecordMap, ctx: &EditContext, id: &'a str) -> Result<Block<'a>> {
    let b = block(map, ctx, id)?;
    if b.block_type() != "table" {
        return Err(ModelError::Unavailable("not a simple table"));
    }
    Ok(b)
}
fn columns(b: Block<'_>) -> Vec<String> {
    b.format()["table_block_column_order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn new_column(existing: &[String]) -> String {
    loop {
        let id = uuid::Uuid::new_v4().simple().to_string()[..4].to_owned();
        if !existing.contains(&id) {
            return id;
        }
    }
}
fn row_set(ctx: &EditContext, id: &str) -> Operation {
    Operation::new(
        ctx.block(id),
        &[],
        "set",
        json!({
            "id":id,"type":"table_row","space_id":ctx.space_id,"format":{},
            "created_time":ctx.time_ms,"created_by_table":"notion_user",
            "created_by_id":ctx.user_id,"last_edited_time":ctx.time_ms
        }),
    )
}
/// Replace a slash block with a 3-by-3 simple table whose first row is a header.
pub fn table_create(map: &RecordMap, ctx: &EditContext, slash_id: &str) -> Result<Action> {
    let source = block(map, ctx, slash_id)?;
    let parent = parent(map, ctx, source)?;
    let id = ctx.new_block_id()?;
    let rows = (0..3)
        .map(|_| ctx.new_block_id())
        .collect::<Result<Vec<_>>>()?;
    let mut cols = Vec::new();
    for _ in 0..3 {
        cols.push(new_column(&cols));
    }
    let formats: serde_json::Map<String, Value> = cols
        .iter()
        .map(|c| (c.clone(), json!({"width":240})))
        .collect();
    let mut ops = vec![Operation::new(
        ctx.block(&id),
        &[],
        "set",
        json!({
            "id":id,"type":"table","content":rows,"format":{"table_block_column_order":cols,"table_block_column_header":true},
            "space_id":ctx.space_id,"created_time":ctx.time_ms,"created_by_table":"notion_user",
            "created_by_id":ctx.user_id,"last_edited_time":ctx.time_ms
        }),
    )];
    for row in &rows {
        let mut op = row_set(ctx, row);
        op.args["parent_id"] = json!(id);
        op.args["parent_table"] = json!("block");
        op.args["alive"] = json!(true);
        ops.push(op);
    }
    ops.push(Operation::new(
        ctx.block(&id),
        &["format"],
        "update",
        json!({"table_block_column_format":formats}),
    ));
    ops.push(set_parent(ctx, &id, parent.id));
    ops.push(list(ctx, parent.id, "listAfter", &id, Some(slash_id)));
    ops.extend(remove(ctx, slash_id, parent.id));
    build(
        map,
        ctx,
        "actionRegistry.createInsertAction",
        ops,
        &[&id],
        CaretHint::Blocks(vec![id.clone()]),
    )
}
/// Set a whole cell to a legacy rich-text array.
pub fn table_set_cell(
    map: &RecordMap,
    ctx: &EditContext,
    row: &str,
    col: &str,
    rich: Value,
) -> Result<Action> {
    let b = block(map, ctx, row)?;
    if b.block_type() != "table_row" || !rich.is_array() {
        return Err(ModelError::Unavailable("invalid table cell"));
    }
    let parent_id = b
        .parent_id()
        .ok_or(ModelError::Unavailable("row has no table"))?;
    if !columns(table(map, ctx, parent_id)?)
        .iter()
        .any(|c| c == col)
    {
        return Err(ModelError::Unavailable("unknown table column"));
    }
    let op = Operation::new(
        ctx.block(row),
        &["properties", col],
        "updateBlockPropertyValue",
        json!({"primitiveOp":{"command":"set","args":rich}}),
    );
    let mut action = build(
        map,
        ctx,
        "Text.handleMutation",
        vec![op],
        &[row],
        CaretHint::Keep,
    )?;
    // Missing legacy cell properties represent empty rich text; undo must send
    // a rich-text array rather than a null primitive set.
    for inverse in &mut action.inverse {
        if inverse.command == "updateBlockPropertyValue" && inverse.args["primitiveOp"]["args"].is_null() {
            inverse.args["primitiveOp"]["args"] = json!([]);
        }
    }
    Ok(action)
}
/// Insert a row following `after` (or at the start if absent).
pub fn table_add_row(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    after: Option<&str>,
) -> Result<Action> {
    let b = table(map, ctx, id)?;
    if let Some(a) = after {
        if !b.content_ids().any(|x| x == a) {
            return Err(ModelError::Unavailable("unknown table row"));
        }
    }
    let row = ctx.new_block_id()?;
    let mut ops = vec![row_set(ctx, &row)];
    if let Some(a) = after {
        ops.push(Operation::new(
            ctx.block(id),
            &["content"],
            "insertChildrenAfter",
            json!({"ids":[row],"after":a}),
        ));
    } else {
        ops.push(set_parent(ctx, &row, id));
        ops.push(list(ctx, id, "listBefore", &row, None));
    }
    build(
        map,
        ctx,
        "SimpleTableResizer.handleResizeClick",
        ops,
        &[id],
        CaretHint::Blocks(vec![row]),
    )
}
/// Insert a new empty column at a zero-based position.
pub fn table_add_column(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    index: usize,
) -> Result<Action> {
    let b = table(map, ctx, id)?;
    let mut cols = columns(b);
    let col = new_column(&cols);
    let index = index.min(cols.len());
    cols.insert(index, col.clone());
    let mut format = b.format()["table_block_column_format"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    // The table keeps its total width: the new column gets an average share and the
    // others shrink in proportion, so adding a column never makes the table wider.
    let width = |format: &serde_json::Map<String, Value>, c: &str| format.get(c).and_then(|f| f["width"].as_f64()).unwrap_or(240.0);
    let existing: Vec<&String> = cols.iter().filter(|c| **c != col).collect();
    let n = existing.len() as f64;
    let total: f64 = existing.iter().map(|c| width(&format, c)).sum();
    for c in &existing {
        let shrunk = (width(&format, c) * n / (n + 1.0)).round();
        let mut entry = format.get(c.as_str()).and_then(Value::as_object).cloned().unwrap_or_default();
        entry.insert("width".into(), json!(shrunk));
        format.insert((*c).clone(), Value::Object(entry));
    }
    let new_width = if n > 0.0 { (total / (n + 1.0)).round() } else { 240.0 };
    format.insert(col, json!({"width":new_width}));
    let op = Operation::new(
        ctx.block(id),
        &["format"],
        "update",
        json!({"table_block_column_order":cols,"table_block_column_format":format}),
    );
    build(
        map,
        ctx,
        "SimpleTableResizer.handleResizeClick",
        vec![op],
        &[id],
        CaretHint::Keep,
    )
}
pub fn table_delete_row(map: &RecordMap, ctx: &EditContext, id: &str, row: &str) -> Result<Action> {
    let b = table(map, ctx, id)?;
    if !b.content_ids().any(|r| r == row) {
        return Err(ModelError::Unavailable("unknown table row"));
    }
    build(
        map,
        ctx,
        "simpleTable.deleteRow",
        remove(ctx, row, id).into(),
        &[id],
        CaretHint::Keep,
    )
}
pub fn table_delete_column(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    col: &str,
) -> Result<Action> {
    let b = table(map, ctx, id)?;
    let mut cols = columns(b);
    if !cols.iter().any(|c| c == col) {
        return Err(ModelError::Unavailable("unknown table column"));
    }
    cols.retain(|c| c != col);
    let op = Operation::new(
        ctx.block(id),
        &["format"],
        "update",
        json!({"table_block_column_order":cols}),
    );
    build(
        map,
        ctx,
        "simpleTable.deleteColumn",
        vec![op],
        &[id],
        CaretHint::Keep,
    )
}
pub fn table_header(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    row_header: bool,
    enabled: bool,
) -> Result<Action> {
    table(map, ctx, id)?;
    let key = if row_header {
        "table_block_row_header"
    } else {
        "table_block_column_header"
    };
    let op = Operation::new(ctx.block(id), &["format"], "update", json!({key:enabled}));
    build(
        map,
        ctx,
        "simpleTable.toggleHeader",
        vec![op],
        &[id],
        CaretHint::Keep,
    )
}
pub fn table_resize_column(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    col: &str,
    width: f64,
) -> Result<Action> {
    let b = table(map, ctx, id)?;
    if !width.is_finite() || !columns(b).iter().any(|c| c == col) {
        return Err(ModelError::Unavailable("invalid table column width"));
    }
    let mut format = b.format()["table_block_column_format"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut entry = format.get(col).and_then(Value::as_object).cloned().unwrap_or_default();
    entry.insert("width".into(), json!(width.clamp(40.0, 2000.0)));
    format.insert(col.into(), Value::Object(entry));
    let op = Operation::new(
        ctx.block(id),
        &["format"],
        "update",
        json!({"table_block_column_format":format}),
    );
    build(
        map,
        ctx,
        "simpleTable.resizeColumn",
        vec![op],
        &[id],
        CaretHint::Keep,
    )
}
/// Move a row to a zero-based position among the table's rows.
pub fn table_move_row(map: &RecordMap, ctx: &EditContext, id: &str, row: &str, to: usize) -> Result<Action> {
    let b = table(map, ctx, id)?;
    let mut rows: Vec<String> = b.content_ids().map(str::to_owned).collect();
    let Some(from) = rows.iter().position(|r| r == row) else {
        return Err(ModelError::Unavailable("unknown table row"));
    };
    let to = to.min(rows.len() - 1);
    let moved = rows.remove(from);
    rows.insert(to, moved);
    table_reorder_rows(map, ctx, id, &rows)
}
/// Put the table's rows into `order` (all current rows, permuted): only rows whose
/// neighbour changed are re-listed.
pub fn table_reorder_rows(map: &RecordMap, ctx: &EditContext, id: &str, order: &[String]) -> Result<Action> {
    let b = table(map, ctx, id)?;
    let current: Vec<String> = b.content_ids().map(str::to_owned).collect();
    let mut sorted_a = current.clone();
    sorted_a.sort();
    let mut sorted_b = order.to_vec();
    sorted_b.sort();
    if sorted_a != sorted_b {
        return Err(ModelError::Unavailable("table rows changed"));
    }
    let mut ops = Vec::new();
    let mut live = current.clone();
    for (i, row) in order.iter().enumerate() {
        if live.get(i) == Some(row) {
            continue;
        }
        ops.push(list(ctx, id, "listRemove", row, None));
        live.retain(|r| r != row);
        if i == 0 {
            ops.push(list(ctx, id, "listBefore", row, live.first().map(String::as_str)));
        } else {
            ops.push(list(ctx, id, "listAfter", row, Some(&order[i - 1])));
        }
        live.insert(i, row.clone());
    }
    build(map, ctx, "simpleTable.moveRows", ops, &[id], CaretHint::Keep)
}
/// Move a column to a zero-based position in the column order.
pub fn table_move_column(map: &RecordMap, ctx: &EditContext, id: &str, col: &str, to: usize) -> Result<Action> {
    let b = table(map, ctx, id)?;
    let mut cols = columns(b);
    let Some(from) = cols.iter().position(|c| c == col) else {
        return Err(ModelError::Unavailable("unknown table column"));
    };
    let to = to.min(cols.len() - 1);
    let moved = cols.remove(from);
    cols.insert(to, moved);
    let op = Operation::new(ctx.block(id), &["format"], "update", json!({"table_block_column_order":cols}));
    build(map, ctx, "simpleTable.moveColumn", vec![op], &[id], CaretHint::Keep)
}
/// Insert a copy of `row` (all its cells) right below it.
pub fn table_duplicate_row(map: &RecordMap, ctx: &EditContext, id: &str, row: &str) -> Result<Action> {
    let b = table(map, ctx, id)?;
    if !b.content_ids().any(|r| r == row) {
        return Err(ModelError::Unavailable("unknown table row"));
    }
    let source = block(map, ctx, row)?;
    let copy = ctx.new_block_id()?;
    let mut op = row_set(ctx, &copy);
    op.args["properties"] = source.properties().clone();
    let ops = vec![
        op,
        Operation::new(ctx.block(id), &["content"], "insertChildrenAfter", json!({"ids":[copy],"after":row})),
    ];
    build(map, ctx, "simpleTable.duplicateRow", ops, &[id], CaretHint::Blocks(vec![copy]))
}
/// Set several column widths at once (e.g. distribute them evenly).
pub fn table_set_widths(map: &RecordMap, ctx: &EditContext, id: &str, widths: &[(String, f64)]) -> Result<Action> {
    let b = table(map, ctx, id)?;
    let cols = columns(b);
    let mut format = b.format()["table_block_column_format"].as_object().cloned().unwrap_or_default();
    for (col, width) in widths {
        if !width.is_finite() || !cols.contains(col) {
            return Err(ModelError::Unavailable("invalid table column width"));
        }
        let mut entry = format.get(col).and_then(Value::as_object).cloned().unwrap_or_default();
        entry.insert("width".into(), json!(width.clamp(40.0, 2000.0)));
        format.insert(col.clone(), Value::Object(entry));
    }
    let op = Operation::new(ctx.block(id), &["format"], "update", json!({"table_block_column_format":format}));
    build(map, ctx, "simpleTable.resizeColumn", vec![op], &[id], CaretHint::Keep)
}