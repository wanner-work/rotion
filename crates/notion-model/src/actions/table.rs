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
/// Replace a slash block with a 3-by-3 simple table.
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
            "id":id,"type":"table","content":rows,"format":{"table_block_column_order":cols},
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
    format.insert(col, json!({"width":240}));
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
    format.insert(col.into(), json!({"width":width.clamp(40.0, 2000.0)}));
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
