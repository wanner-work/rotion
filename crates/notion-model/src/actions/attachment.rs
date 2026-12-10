//! File uploads start as embeds, then become images, PDFs or files after S3 succeeds.
use super::*;

pub fn create_attachment(
    map: &RecordMap,
    ctx: &EditContext,
    page: &str,
    after: Option<&str>,
    name: &str,
) -> Result<(Action, String)> {
    let parent_id = match after {
        Some(id) => parent(map, ctx, block(map, ctx, id)?)?.id,
        None => block(map, ctx, page)?.id,
    };
    let id = ctx.new_block_id()?;
    let mut title = CrdtText::for_block_property(&id, "title");
    let mut ops = vec![
        create_block(
            ctx,
            &id,
            "embed",
            &title,
            Some(json!({"rotion_upload_status": "pending"})),
            false,
        ),
        set_parent(ctx, &id, parent_id),
        list(ctx, parent_id, "listAfter", &id, after),
    ];
    ops.push(Operation::text(
        ctx.block(&id),
        "insertText",
        title.insert_copy(&ClientId::new(), 0, name)?,
    ));
    let action = build(map, ctx, "paste", ops, &[&id, parent_id], CaretHint::Keep)?;
    Ok((action, id))
}

pub fn finish_attachment(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    source: &str,
    kind: &str,
    size: u64,
) -> Result<Action> {
    let current = block(map, ctx, id)?;
    if !current.alive() {
        return Err(ModelError::Unavailable("upload block was deleted"));
    }
    let file_id = source
        .strip_prefix("attachment:")
        .and_then(|s| s.split(':').next())
        .filter(|id| !id.is_empty())
        .ok_or(ModelError::Unavailable("invalid upload source"))?;
    let ops = vec![
        Operation::new(
            ctx.block(id),
            &["file_ids"],
            "listAfter",
            json!({"id": file_id}),
        ),
        Operation::update(
            ctx.block(id),
            json!({
                "type": kind,
                "properties": {"source": [[source]], "size": [[format!("{size} B")]]},
                "format": {"display_source": source, "rotion_upload_status": ""}
            }),
        ),
    ];
    build(
        map,
        ctx,
        "initializeEmbedBlock",
        ops,
        &[id],
        CaretHint::Keep,
    )
}

/// Persist a visible failure instead of leaving an embed labelled as uploading forever.
pub fn fail_attachment(map: &RecordMap, ctx: &EditContext, id: &str) -> Result<Action> {
    block(map, ctx, id)?;
    build(
        map,
        ctx,
        "uploadActions.failed",
        vec![Operation::new(
            ctx.block(id),
            &["format"],
            "update",
            json!({"rotion_upload_status": "failed"}),
        )],
        &[id],
        CaretHint::Keep,
    )
}
