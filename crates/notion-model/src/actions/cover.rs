//! Page covers (`format.page_cover`, `format.page_cover_position`): set a gallery path,
//! uploaded attachment or image URL, move the crop and remove the cover.
use super::*;

/// Set (or with `None` remove) the page's cover, undoable. Removing also clears the stored
/// position, like Notion; a new cover keeps the position until it is repositioned or reset.
pub fn set_page_cover(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    cover: Option<&str>,
) -> Result<Action> {
    let current = block(map, context, id)?;
    if !current.alive() {
        return Err(ModelError::Unavailable("page is deleted"));
    }
    let cover = cover.map(str::trim).filter(|cover| !cover.is_empty());
    if current.cover() == cover {
        return Err(ModelError::Unavailable(if cover.is_some() {
            "cover unchanged"
        } else {
            "page has no cover"
        }));
    }
    let (action, args) = match cover {
        Some(cover) => ("pageActions.setCover", json!({ "page_cover": cover })),
        None => (
            "pageActions.removeCover",
            json!({ "page_cover": null, "page_cover_position": null }),
        ),
    };
    let update = Operation::new(context.block(id), &["format"], "update", args);
    build(map, context, action, vec![update], &[id], CaretHint::Keep)
}

/// Set the vertical crop of the cover: `0` shows the bottom of the picture, `1` the top
/// (Notion draws it as CSS object-position `50% {(1 - position) * 100}%`).
pub fn set_page_cover_position(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    position: f64,
) -> Result<Action> {
    let current = block(map, context, id)?;
    if !current.alive() {
        return Err(ModelError::Unavailable("page is deleted"));
    }
    if current.cover().is_none() {
        return Err(ModelError::Unavailable("page has no cover"));
    }
    if !position.is_finite() {
        return Err(ModelError::Unavailable("invalid cover position"));
    }
    let position = position.clamp(0.0, 1.0);
    if current.format()["page_cover_position"]
        .as_f64()
        .is_some_and(|old| (old - position).abs() < 1e-9)
    {
        return Err(ModelError::Unavailable("cover position unchanged"));
    }
    let update = Operation::new(
        context.block(id),
        &["format"],
        "update",
        json!({ "page_cover_position": position }),
    );
    build(
        map,
        context,
        "pageActions.setCoverPosition",
        vec![update],
        &[id],
        CaretHint::Keep,
    )
}

/// A freshly uploaded cover: the attachment becomes the cover at the centred position
/// (`0.5`), like Notion's upload.
pub fn set_uploaded_cover(
    map: &RecordMap,
    context: &EditContext,
    id: &str,
    source: &str,
) -> Result<Action> {
    let current = block(map, context, id)?;
    if !current.alive() {
        return Err(ModelError::Unavailable("page is deleted"));
    }
    let source = source.trim();
    if source.is_empty() {
        return Err(ModelError::Unavailable("empty cover source"));
    }
    if current.cover() == Some(source)
        && current.format()["page_cover_position"].as_f64() == Some(0.5)
    {
        return Err(ModelError::Unavailable("cover unchanged"));
    }
    let update = Operation::new(
        context.block(id),
        &["format"],
        "update",
        json!({ "page_cover": source, "page_cover_position": 0.5 }),
    );
    build(
        map,
        context,
        "pageActions.setCover",
        vec![update],
        &[id],
        CaretHint::Keep,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientId, Pointer, Record};

    fn page_record(format: Value) -> Record {
        Record::new(
            json!({
                "id": "page", "type": "page", "version": 1, "alive": true, "space_id": "space",
                "parent_id": "space", "parent_table": "space", "properties": { "title": [["Title"]] },
                "content": [], "format": format,
            }),
            None,
        )
    }
    fn map_with(format: Value) -> RecordMap {
        let mut map = RecordMap::new();
        map.insert(Pointer::block("page", "space"), page_record(format));
        map
    }
    fn context() -> EditContext {
        EditContext::new("space", "user", ClientId::new(), 0)
    }

    #[test]
    fn cover_set_change_remove_and_undo() {
        let mut map = map_with(json!({}));
        let set = set_page_cover(&map, &context(), "page", Some(" /images/page-cover/gradients_2.png "))
            .unwrap();
        let op = &set.transaction.operations[0];
        assert_eq!((op.command.as_str(), op.path.as_slice()), ("update", &["format".to_owned()][..]));
        assert_eq!(op.args, json!({"page_cover": "/images/page-cover/gradients_2.png"}));
        assert_eq!(set.transaction.debug.user_action, "pageActions.setCover");
        set.apply(&mut map).unwrap();
        assert_eq!(map.block("page").unwrap().cover(), Some("/images/page-cover/gradients_2.png"));
        assert!(set_page_cover(&map, &context(), "page", Some("/images/page-cover/gradients_2.png")).is_err(), "unchanged cover is a no-op");

        // Repositioning stores the clamped fraction.
        let moved = set_page_cover_position(&map, &context(), "page", 0.75).unwrap();
        assert_eq!(moved.transaction.operations[0].args, json!({"page_cover_position": 0.75}));
        moved.apply(&mut map).unwrap();
        assert_eq!(map.block("page").unwrap().format()["page_cover_position"], json!(0.75));
        assert!(set_page_cover_position(&map, &context(), "page", 0.75).is_err());
        let clamped = set_page_cover_position(&map, &context(), "page", 4.0).unwrap();
        assert_eq!(clamped.transaction.operations[0].args, json!({"page_cover_position": 1.0}));
        map.apply_with_inverse(&clamped.inverse, &ClientId::new()).unwrap();
        assert_eq!(map.block("page").unwrap().format()["page_cover_position"], json!(0.75));

        // Uploaded covers reset the position to 0.5 in the same format update.
        let upload = set_uploaded_cover(&map, &context(), "page", "attachment:file-1:cover.png").unwrap();
        assert_eq!(
            upload.transaction.operations[0].args,
            json!({"page_cover": "attachment:file-1:cover.png", "page_cover_position": 0.5})
        );
        upload.apply(&mut map).unwrap();
        assert_eq!(map.block("page").unwrap().cover(), Some("attachment:file-1:cover.png"));
        map.apply_with_inverse(&upload.inverse, &ClientId::new()).unwrap();
        assert_eq!(map.block("page").unwrap().cover(), Some("/images/page-cover/gradients_2.png"));
        assert_eq!(map.block("page").unwrap().format()["page_cover_position"], json!(0.75), "undo restores the cover and position");

        // Removing clears the cover and its position; undo brings both back.
        let remove = set_page_cover(&map, &context(), "page", None).unwrap();
        assert_eq!(remove.transaction.debug.user_action, "pageActions.removeCover");
        assert_eq!(
            remove.transaction.operations[0].args,
            json!({"page_cover": null, "page_cover_position": null})
        );
        remove.apply(&mut map).unwrap();
        let page = map.block("page").unwrap();
        assert_eq!(page.cover(), None);
        assert_eq!(page.format()["page_cover_position"], Value::Null);
        assert!(set_page_cover(&map, &context(), "page", None).is_err());
        assert!(set_page_cover_position(&map, &context(), "page", 0.5).is_err());
        map.apply_with_inverse(&remove.inverse, &ClientId::new()).unwrap();
        let page = map.block("page").unwrap();
        assert_eq!(page.cover(), Some("/images/page-cover/gradients_2.png"));
        assert_eq!(page.format()["page_cover_position"], json!(0.75));
    }
}
