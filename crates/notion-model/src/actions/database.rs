//! Collection membership is setParent; page_sort is positional history, not membership.
use super::*;

pub fn create_database_page(
    map: &RecordMap,
    ctx: &EditContext,
    collection: &str,
    view: &str,
    db: &str,
    at_end: bool,
    rows: &[String],
) -> Result<Action> {
    let mut action = create_page(
        map,
        ctx,
        PageDestination::Collection {
            collection_id: collection,
            view_id: view,
        },
        "",
    )?;
    let id = action.transaction.operations[0].pointer.id.clone();
    action.transaction.operations[0].args["crdt_data"] =
        CrdtText::for_block_property(&id, "title").to_data();
    action.transaction.operations[0].args["crdt_format_version"] = json!(1);
    action.transaction.debug.user_action = if at_end {
        "TableGroupResults.handleAddRowClick"
    } else {
        "CollectionViewBlock.handleAddItemClick"
    }
    .into();
    let order = map
        .get("collection_view", view)
        .and_then(|r| r.value["page_sort"].as_array());
    let mut base: Vec<String> = order
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let mut normalization = Vec::new();
    for row in rows {
        if base.contains(row) {
            continue;
        }
        let mut args = json!({"id": row});
        if let Some(last) = base.last() {
            args["after"] = json!(last);
        }
        normalization.push(Operation::new(
            Pointer::new("collection_view", view, Some(ctx.space_id.clone())),
            &["page_sort"],
            "listAfter",
            args,
        ));
        base.push(row.clone());
    }
    if let Some(op) = action
        .transaction
        .operations
        .iter_mut()
        .find(|op| op.pointer.table == "collection_view")
    {
        if at_end {
            if let Some(last) = rows.last().or_else(|| base.last()) {
                op.args["after"] = json!(last);
            }
        } else {
            op.command = "listBefore".into();
            if let Some(first) = rows.first().or_else(|| base.first()) {
                op.args["before"] = json!(first);
            }
        }
    }
    action.transaction.operations.splice(2..2, normalization);
    let mut metadata = json!({"last_edited_time": ctx.time_ms});
    if let Some(record) = map.get("collection_view", view) {
        if record.value["created_time"].is_null() {
            metadata["created_time"] = json!(ctx.time_ms);
            metadata["created_by_id"] = json!(ctx.user_id);
            metadata["created_by_table"] = json!("notion_user");
        }
    }
    action.transaction.operations.push(Operation::update(
        Pointer::new("collection_view", view, Some(ctx.space_id.clone())),
        metadata,
    ));
    if !db.is_empty() {
        action.transaction.operations.push(Operation::touch(
            ctx.block(db),
            &ctx.user_id,
            ctx.time_ms,
        ));
    }
    // Captured L8: a simple/AND title-contains filter seeds creation, but stays untouched.
    fn title_default(filter: &Value) -> Option<&str> {
        if filter["operator"] == "and" {
            return filter["filters"].as_array()?.iter().find_map(title_default);
        }
        if filter["property"] == "title"
            && filter["filter"]["operator"] == "string_contains"
            && filter["filter"]["value"]["type"] == "exact"
        {
            return filter["filter"]["value"]["value"].as_str();
        }
        None
    }
    let default = map.get("collection_view", view).and_then(|v| {
        title_default(&v.value["query2"]["filter"]).or_else(|| {
            v.value["format"]["property_filters"]
                .as_array()?
                .iter()
                .find_map(|f| title_default(&f["filter"]))
        })
    });
    if let Some(title) = default.filter(|s| !s.is_empty()) {
        let mut local = map.clone();
        action.apply(&mut local)?;
        action
            .follow_up
            .extend(type_text(&local, ctx, &id, 0, title)?.into_transactions());
    }
    // Recompute inverse after adding positional and metadata ops.
    action.inverse = map.inverse_transactions(action.transactions(), &ClientId::new())?;
    Ok(action)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn map() -> RecordMap {
        let mut m = RecordMap::new();
        m.merge_response(&json!({"collection_view":{"v":{"value":{"id":"v","page_sort":["alpha","beta"],"query2":{"sort":[{"property":"d","direction":"descending"}]},"format":{"property_filters":[{"id":"filter"}]}}}},"collection":{"c":{"value":{"id":"c"}}}}));
        m.merge_response(
            &json!({"block":{"db":{"value":{"id":"db","type":"collection_view","space_id":"s"}}}}),
        );
        m
    }
    #[test]
    fn create_matches_l1_l2_membership_and_position() {
        let map = map();
        let ctx = EditContext::new("s", "u", ClientId::new(), 123);
        for at_end in [false, true] {
            let action = create_database_page(&map, &ctx, "c", "v", "db", at_end, &[]).unwrap();
            let ops = &action.transaction.operations;
            assert_eq!(
                action.transaction.debug.user_action,
                if at_end {
                    "TableGroupResults.handleAddRowClick"
                } else {
                    "CollectionViewBlock.handleAddItemClick"
                }
            );
            assert_eq!(ops[0].command, "set");
            assert_eq!(ops[0].args["type"], "page");
            assert_eq!(ops[0].args["crdt_format_version"], 1);
            assert!(
                CrdtText::from_data(&ops[0].args["crdt_data"])
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(ops[1].command, "setParent");
            assert_eq!(
                ops[1].args,
                json!({"parentId":"c","parentTable":"collection"})
            );
            assert_eq!(
                ops[1].additional_updated_pointers,
                vec![ops[1].pointer.clone()]
            );
            assert_eq!(ops[2].pointer.table, "collection_view");
            assert_eq!(ops[2].path, ["page_sort"]);
            assert_eq!(
                ops[2].command,
                if at_end { "listAfter" } else { "listBefore" }
            );
            assert_eq!(
                ops[2].args[if at_end { "after" } else { "before" }],
                if at_end { "beta" } else { "alpha" }
            );
            assert!(!ops.iter().any(|op| {
                op.path
                    .iter()
                    .any(|p| p == "query2" || p == "property_filters" || p == "content")
            }));
            let mut local = map.clone();
            action.apply(&mut local).unwrap();
            assert_eq!(
                local.block(&ops[0].pointer.id).unwrap().parent_table(),
                Some("collection")
            );
        }
    }
    #[test]
    fn deleting_collection_page_keeps_page_sort_and_undo_same_id() {
        let mut map = map();
        let ctx = EditContext::new("s", "u", ClientId::new(), 123);
        let create = create_database_page(&map, &ctx, "c", "v", "db", true, &[]).unwrap();
        let id = create.transaction.operations[0].pointer.id.clone();
        create.apply(&mut map).unwrap();
        let order = map.get("collection_view", "v").unwrap().value["page_sort"].clone();
        let delete = delete_blocks(&map, &ctx, &[&id]).unwrap();
        assert_eq!(
            delete.transaction.debug.user_action,
            "selectableBlockActions.removeBlocksWithMaybeConfirmation"
        );
        assert_eq!(delete.transaction.operations.len(), 2);
        assert_eq!(
            delete.transaction.operations[0].args,
            json!({"alive":false})
        );
        assert!(
            delete
                .transaction
                .operations
                .iter()
                .all(|op| op.pointer.table == "block" && op.path.is_empty())
        );
        delete.apply(&mut map).unwrap();
        assert_eq!(
            map.get("collection_view", "v").unwrap().value["page_sort"],
            order
        );
        map.apply_operations(&delete.inverse).unwrap();
        assert_eq!(map.get("block", &id).unwrap().value["alive"], true);
    }
    #[test]
    fn title_contains_default_and_sort_filter_configuration_are_preserved() {
        let mut map = map();
        let config = json!({"format":{"property_filters":[{"id":"f","filter":{"property":"title","filter":{"operator":"string_contains","value":{"type":"exact","value":"sorted"}}}}]}});
        map.apply_operations(&[Operation::update(
            Pointer::new("collection_view", "v", None),
            config,
        )])
        .unwrap();
        let before = map.get("collection_view", "v").unwrap().value.clone();
        let ctx = EditContext::new("s", "u", ClientId::new(), 123);
        let create = create_database_page(
            &map,
            &ctx,
            "c",
            "v",
            "db",
            true,
            &["alpha".into(), "beta".into(), "gamma".into()],
        )
        .unwrap();
        let id = create.transaction.operations[0].pointer.id.clone();
        create.apply(&mut map).unwrap();
        assert_eq!(map.block(&id).unwrap().title(), "sorted");
        assert_eq!(
            map.get("collection_view", "v").unwrap().value["query2"],
            before["query2"]
        );
        assert_eq!(
            map.get("collection_view", "v").unwrap().value["format"],
            before["format"]
        );
        assert_eq!(
            map.get("collection_view", "v").unwrap().value["page_sort"],
            json!(["alpha", "beta", "gamma", id])
        );
    }
}

/// Edit a value of an existing, editable schema field. Option creation is the
/// only permitted schema mutation (M1/L6); property definitions stay untouched.
pub fn edit_database_property(
    map: &RecordMap, ctx: &EditContext, page: &str, property: &str,
    primitive: &str, args: Value, new_option: Option<Value>,
) -> Result<Action> {
    let b = block(map, ctx, page)?;
    if b.parent_table() != Some("collection") { return Err(ModelError::Unavailable("not a database row")); }
    let collection = b.parent_id().ok_or(ModelError::Unavailable("missing collection"))?;
    let record = map.get("collection", collection).ok_or(ModelError::Unavailable("missing schema"))?;
    let kind = record.value["schema"][property]["type"].as_str().unwrap_or_default();
    let suffix = match kind {
        "text" => "Text.handleMutation",
        "number" => "BlockPropertyValueOverlay.handleNumberValueChange",
        "url" => "BlockPropertyValueOverlay.handleURLValueChange",
        "checkbox" => "BlockPropertyValue.handleEditButtonClick",
        "select" | "multi_select" | "status" => "BlockPropertyValueOverlay.handleSelectPropertyMenuUpdate",
        "date" => "BlockPropertyValueOverlay.handleDatePropertyValueChange",
        "person" => "BlockPropertyValueOverlay.handlePersonPropertyMenuUpdate",
        _ => return Err(ModelError::Unavailable("read-only property")),
    };
    let allowed = match kind {
        "select" | "status" => matches!(primitive, "set" | "removeSelectOption"),
        "multi_select" => matches!(primitive, "addSelectOptionAfter" | "removeSelectOption"),
        "person" => matches!(primitive, "addPersonAfter" | "removePerson"),
        _ => primitive == "set",
    };
    if !allowed { return Err(ModelError::Unavailable("invalid value operation")); }
    let mut ops = Vec::new();
    if let Some(option) = new_option.as_ref() {
        if !matches!(kind, "select" | "multi_select") || option["value"].as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err(ModelError::Unavailable("invalid option"));
        }
        let pointer = Pointer::new("collection", collection, Some(ctx.space_id.clone()));
        let mut op = Operation::new(pointer.clone(), &["schema", property, "options"], "updateCollectionPropertySchema",
            json!({"primitiveOp":{"command":"keyedObjectListAfter","args":{"value":option}}}));
        op.additional_updated_pointers.push(pointer);
        ops.push(op);
    }
    let mut op = Operation::new(ctx.block(page), &["properties", property], "updateBlockPropertyValue",
        json!({"primitiveOp":{"command":primitive,"args":args}}));
    op.block_property_value_expected_versions = Some(json!({}));
    op.additional_updated_pointers.push(ctx.block(page));
    ops.push(op);
    if new_option.is_some() {
        ops.push(Operation::touch(Pointer::new("collection", collection, Some(ctx.space_id.clone())), &ctx.user_id, ctx.time_ms));
        if let Some(db) = record.value["parent_id"].as_str().filter(|id| map.get("block", id).is_some()) {
            ops.push(Operation::touch(ctx.block(db), &ctx.user_id, ctx.time_ms));
        }
    }
    let mut action = build(map, ctx, suffix, ops, &[page], CaretHint::Keep)?;
    for op in &mut action.inverse {
        if op.command == "updateBlockPropertyValue" && op.args["primitiveOp"]["args"].is_null() {
            op.args["primitiveOp"]["args"] = json!([]);
        }
    }
    Ok(action)
}

#[cfg(test)]
mod value_tests {
    use super::*;
    const PAGE: &str = "42afd86d-e1ea-802b-8024-f82dd2beea20";
    const COLLECTION: &str = "42afd86d-e1ea-803b-b973-000b99e359f6";
    const DB: &str = "42afd86d-e1ea-80ed-80a9-f9f2529355ee";
    fn fixture() -> RecordMap {
        let mut map = RecordMap::new();
        let mut schema = serde_json::Map::new();
        for (id, kind) in [("<r[j","checkbox"),("?kJ^","number"),("hVNa","url"),("Vdd{","select"),("JvY@","status"),(":[`z","multi_select"),("d~yZ","person"),("Wj>}","date"),("text","text"),("computed","formula")] {
            schema.insert(id.into(), json!({"name":id,"type":kind,"options":[]}));
        }
        map.merge_response(&json!({
            "collection": {COLLECTION:{"value":{"id":COLLECTION,"space_id":"<SPACE_ID>","parent_id":DB,"schema":schema}}},
            "block": {
                PAGE:{"value":{"id":PAGE,"space_id":"<SPACE_ID>","type":"page","alive":true,"parent_id":COLLECTION,"parent_table":"collection","properties":{}}},
                DB:{"value":{"id":DB,"space_id":"<SPACE_ID>","type":"collection_view","alive":true}}
            }
        }));
        map
    }
    #[test]
    fn builders_match_all_m1_captured_operations_and_apply_undo() {
        let captures: Value = serde_json::from_str(include_str!("../../../../fixtures/notion-capture/M1-property-values.json")).unwrap();
        let mut map = fixture();
        let ctx = EditContext::new("<SPACE_ID>","<R>",ClientId::new(),123);
        let mut count = 0;
        for request in captures.as_array().unwrap() {
            for txn in request["body"]["transactions"].as_array().unwrap() {
                let ops = txn["operations"].as_array().unwrap();
                let value = ops.iter().find(|op| op["command"] == "updateBlockPropertyValue").unwrap();
                let option = ops.iter().find(|op| op["command"] == "updateCollectionPropertySchema")
                    .map(|op| op["args"]["primitiveOp"]["args"]["value"].clone());
                let action = edit_database_property(&map, &ctx, PAGE, value["path"][1].as_str().unwrap(),
                    value["args"]["primitiveOp"]["command"].as_str().unwrap(),value["args"]["primitiveOp"]["args"].clone(),option).unwrap();
                assert_eq!(action.transaction.debug.user_action, txn["debug"]["userAction"]);
                let emitted: Vec<_> = action.transaction.operations.iter().filter(|op| !op.path.is_empty()).collect();
                let captured: Vec<_> = ops.iter().filter(|op| !op["path"].as_array().unwrap().is_empty()).collect();
                assert_eq!(emitted.len(),captured.len());
                for (a,b) in emitted.iter().zip(captured) {
                    assert_eq!(a.command,b["command"]);
                    assert_eq!(serde_json::to_value(&a.path).unwrap(),b["path"]);
                    assert_eq!(a.args,b["args"]);
                    assert_eq!(serde_json::to_value(&a.additional_updated_pointers).unwrap(), b["additionalUpdatedPointers"]);
                    if a.command == "updateBlockPropertyValue" { assert_eq!(a.block_property_value_expected_versions,Some(json!({}))); }
                }
                let before = map.get("block",PAGE).unwrap().value["properties"].clone();
                let mut undone = map.clone();
                action.apply(&mut undone).unwrap();
                undone.apply_operations(&action.inverse).unwrap();
                let prop = value["path"][1].as_str().unwrap();
                let restored = &undone.get("block",PAGE).unwrap().value["properties"][prop];
                assert!(restored == &before[prop] || (before[prop].is_null() && restored == &json!([])));
                action.apply(&mut map).unwrap();
                count += 1;
            }
        }
        assert!(count >= 16);
    }
    #[test]
    fn read_only_unknown_and_invalid_primitives_cannot_mutate_schema() {
        let map = fixture();
        let ctx = EditContext::new("<SPACE_ID>","<R>",ClientId::new(),123);
        for prop in ["computed","missing"] {
            assert!(edit_database_property(&map,&ctx,PAGE,prop,"set",json!([["x"]]),None).is_err());
        }
        assert!(edit_database_property(&map,&ctx,PAGE,"JvY@","set",json!([["New"]]),Some(json!({"value":"New"}))).is_err());
        assert!(edit_database_property(&map,&ctx,PAGE,"d~yZ","set",json!([]),None).is_err());
    }
}

/// Update one view-specific column width without disturbing order or hidden properties.
pub fn resize_database_column(
    map: &RecordMap,
    ctx: &EditContext,
    view: &str,
    property: &str,
    width: f32,
) -> Result<Action> {
    let pointer = Pointer::new("collection_view", view, Some(ctx.space_id.clone()));
    let record = map.get("collection_view", view)
        .ok_or_else(|| ModelError::MissingRecord(pointer.clone()))?;
    if record.space_id().is_some_and(|space| space != ctx.space_id) {
        return Err(ModelError::Unavailable("cross-workspace edit"));
    }
    if !width.is_finite() || property.is_empty() {
        return Err(ModelError::Unavailable("invalid database column width"));
    }
    let mut properties = record.value["format"]["table_properties"].as_array().cloned().unwrap_or_default();
    let width = width.clamp(60.0, 2000.0);
    if let Some(entry) = properties.iter_mut().find(|entry| entry["property"] == property) {
        entry["width"] = json!(width);
    } else {
        let title = map.table("collection").any(|(_, collection)| collection.value["schema"][property]["type"] == "title");
        let entry = json!({"property":property, "visible":true, "width":width});
        if title {
            properties.insert(0, entry);
        } else {
            properties.push(entry);
        }
    }
    build(map, ctx, "CollectionView.resizeColumn", vec![
        Operation::new(pointer, &["format"], "update", json!({"table_properties":properties})),
    ], &[], CaretHint::Keep)
}
