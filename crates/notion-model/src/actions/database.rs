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
