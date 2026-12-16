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
    // Existing blocks require Notion's high-level property update (capture D-upload).
    let mut properties = Operation::new(
        ctx.block(id),
        &["properties"],
        "updateBlockPropertyValue",
        json!({"primitiveOp": {"command": "update", "args": {
            "source": [[source]], "size": [[format!("{size} B")]]
        }}}),
    );
    properties.additional_updated_pointers.push(ctx.block(id));
    // Notion's media formats: PDFs and videos share a 708 × 320 frame; audio spans the
    // text column.
    let mut format = json!({"display_source": source, "rotion_upload_status": ""});
    match kind {
        "pdf" | "video" => {
            format["block_width"] = json!(708);
            format["block_height"] = json!(320);
            format["block_full_width"] = json!(false);
            format["block_page_width"] = json!(false);
            format["block_preserve_scale"] = json!(false);
        }
        "audio" => {
            format["block_full_width"] = json!(false);
            format["block_page_width"] = json!(true);
            format["block_preserve_scale"] = json!(false);
        }
        _ => {}
    }
    let ops = vec![
        Operation::new(
            ctx.block(id),
            &["file_ids"],
            "listAfter",
            json!({"id": file_id}),
        ),
        properties,
        Operation::new(
            ctx.block(id),
            &["format"],
            "update",
            format,
        ),
        Operation::update(ctx.block(id), json!({"type": kind})),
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

/// Slash commands create a real empty media block, without inventing a source URL.
pub fn create_media_block(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    range: std::ops::Range<usize>,
    kind: &str,
) -> Result<Action> {
    if !matches!(kind, "image" | "file" | "video" | "audio") {
        return Err(ModelError::Unavailable("unsupported media block"));
    }
    let current = block(map, ctx, id)?;
    let mut title = editable_text(map, current)?;
    let replace = range.start == 0 && range.end == title.len();
    let mut ops = Operation::texts(&ctx.block(id), "deleteText", title.delete_text(range)?);
    let target = if replace {
        ops.push(Operation::update(ctx.block(id), json!({"type": kind})));
        id.to_owned()
    } else {
        let parent = parent(map, ctx, current)?;
        let target = ctx.new_block_id()?;
        ops.extend([
            create_block(
                ctx,
                &target,
                kind,
                &CrdtText::for_block_property(&target, "title"),
                None,
                false,
            ),
            set_parent(ctx, &target, parent.id),
            list(ctx, parent.id, "listAfter", &target, Some(id)),
        ]);
        target
    };
    build(
        map,
        ctx,
        "SlashMenu.handleAccept",
        ops,
        &[id, &target],
        CaretHint::Blocks(vec![target.clone()]),
    )
}

/// Start an upload into an empty image/file block (or retry its failed upload).
pub fn prepare_attachment(
    map: &RecordMap,
    ctx: &EditContext,
    id: &str,
    name: &str,
) -> Result<Action> {
    let current = block(map, ctx, id)?;
    if !current.alive()
        || !matches!(current.block_type(), "image" | "file" | "pdf" | "video" | "audio")
        || current.properties()["source"][0][0]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        || current.format()["display_source"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        || current.format()["rotion_upload_status"].as_str() == Some("pending")
    {
        return Err(ModelError::Unavailable("block cannot accept an upload"));
    }
    let mut title = if current.crdt_data().is_some() {
        editable_text(map, current)?
    } else {
        CrdtText::for_block_property(id, "title")
    };
    let mut ops = Vec::new();
    if !title.is_empty() {
        ops.extend(Operation::texts(
            &ctx.block(id),
            "deleteText",
            title.delete_text(0..title.len())?,
        ));
    }
    ops.push(Operation::text(
        ctx.block(id),
        "insertText",
        title.insert_text(&ctx.client_id, 0, name)?,
    ));
    ops.push(Operation::new(
        ctx.block(id),
        &["format"],
        "update",
        json!({"rotion_upload_status": "pending"}),
    ));
    build(map, ctx, "uploadActions.start", ops, &[id], CaretHint::Keep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Record, Pointer};

    fn page_map() -> (RecordMap, EditContext) {
        let mut map = RecordMap::default();
        let ctx = EditContext::new("space", "user", ClientId::new(), 42);
        map.insert(
            Pointer::block("page", "space"),
            Record::new(
                json!({
                    "id": "page", "type": "page", "version": 1, "alive": true, "space_id": "space",
                    "parent_id": "space", "parent_table": "space",
                    "properties": {"title": [["Documents"]]},
                    "crdt_data": CrdtText::empty().to_data(),
                }),
                Some("editor".into()),
            ),
        );
        (map, ctx)
    }

    fn finished_shape(kind: &str) -> Value {
        let (mut map, ctx) = page_map();
        let (action, id) = create_attachment(&map, &ctx, "page", None, "file").unwrap();
        action.apply(&mut map).unwrap();
        let finish = finish_attachment(&map, &ctx, &id, "attachment:file-1:file", kind, 2048).unwrap();
        finish.apply(&mut map).unwrap();
        serde_json::to_value(map.block(&id).unwrap().value()).unwrap()
    }

    #[test]
    fn finalised_media_blocks_match_notion_shapes() {
        for kind in ["pdf", "video"] {
            let block = finished_shape(kind);
            assert_eq!(block["type"], kind);
            assert_eq!(block["properties"]["source"][0][0], "attachment:file-1:file");
            assert_eq!(block["properties"]["size"][0][0], "2048 B");
            assert_eq!(block["properties"]["title"][0][0], "file");
            assert_eq!(block["format"]["display_source"], "attachment:file-1:file");
            assert_eq!(block["format"]["block_width"], 708);
            assert_eq!(block["format"]["block_height"], 320);
            assert_eq!(block["format"]["block_full_width"], false);
            assert_eq!(block["format"]["block_page_width"], false);
            assert_eq!(block["format"]["block_preserve_scale"], false);
            assert_eq!(block["format"]["rotion_upload_status"], "");
        }
        let audio = finished_shape("audio");
        assert_eq!(audio["type"], "audio");
        assert_eq!(audio["format"]["block_full_width"], false);
        assert_eq!(audio["format"]["block_page_width"], true);
        assert_eq!(audio["format"]["block_preserve_scale"], false);
        assert!(audio["format"].get("block_width").is_none());
        let file = finished_shape("file");
        assert_eq!(file["type"], "file");
        assert!(file["format"].get("block_width").is_none());
        assert!(file["format"].get("block_page_width").is_none());
    }

    #[test]
    fn slash_media_blocks_accept_video_and_audio() {
        for kind in ["video", "audio"] {
            let (map, ctx) = page_map();
            let mut block = map.block("page").unwrap().value().clone();
            block["id"] = json!("block");
            block["type"] = json!("text");
            block["crdt_data"] = CrdtText::empty().to_data();
            let mut map = map;
            map.insert(Pointer::block("block", "space"), Record::new(block, None));
            let action = create_media_block(&map, &ctx, "block", 0..0, kind).unwrap();
            action.apply(&mut map).unwrap();
            assert_eq!(map.block("block").unwrap().block_type(), kind);
            let prepared = prepare_attachment(&map, &ctx, "block", "Clip.mp4").unwrap();
            prepared.apply(&mut map).unwrap();
            assert_eq!(map.block("block").unwrap().format()["rotion_upload_status"], "pending");
        }
    }
}
