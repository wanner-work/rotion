//! Sidebar drops. Wire shapes observed in Notion web (2026-12-02) using
//! scratch pages: favorite reorder is a whole-list update; page nesting uses
//! insertChildrenAfter (which sets parent/alive), not a plain list insertion.
use super::*;
use rustc_hash::FxHashSet;

pub const SIDEBAR_DROP_ACTION: &str = "outlinerActions.confirmAndHandleDrop";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarParent {
    Page(String),
    Private(String), // space_view id
    Team(String),
}

/// Position in the destination's actual list, not in the flattened sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarPosition {
    First,
    Last,
    Before(String),
    After(String),
}

pub fn reorder_favorite(
    map: &RecordMap,
    context: &EditContext,
    view: &str,
    page: &str,
    position: SidebarPosition,
) -> Result<Action> {
    let mut order: Vec<String> = map
        .space_view(view)
        .ok_or(ModelError::Unavailable("favorites not loaded"))?
        .bookmarked_pages()
        .map(str::to_owned)
        .collect();
    if !order.iter().any(|id| id == page) {
        return Err(ModelError::Unavailable("not a favorite"));
    }
    order.retain(|id| id != page);
    let index = position_index(&order, &position)?;
    order.insert(index, page.into());
    build(
        map,
        context,
        SIDEBAR_DROP_ACTION,
        vec![Operation::update(
            Pointer::new("space_view", view, Some(context.space_id.clone())),
            json!({"bookmarked_pages": order}),
        )],
        &[],
        CaretHint::Keep,
    )
}

fn position_index(order: &[String], position: &SidebarPosition) -> Result<usize> {
    Ok(match position {
        SidebarPosition::First => 0,
        SidebarPosition::Last => order.len(),
        SidebarPosition::Before(id) | SidebarPosition::After(id) => {
            order
                .iter()
                .position(|v| v == id)
                .ok_or(ModelError::Unavailable("drop anchor not in destination"))?
                + usize::from(matches!(position, SidebarPosition::After(_)))
        }
    })
}

fn parent_list(context: &EditContext, parent: &SidebarParent) -> (Pointer, &'static str) {
    let (table, id, field) = match parent {
        SidebarParent::Page(id) => ("block", id, "content"),
        SidebarParent::Private(id) => ("space_view", id, "private_pages"),
        SidebarParent::Team(id) => ("team", id, "team_pages"),
    };
    (
        Pointer::new(table, id, Some(context.space_id.clone())),
        field,
    )
}

pub fn sidebar_parent(map: &RecordMap, page: &str, view: &str) -> Result<SidebarParent> {
    let b = map
        .block(page)
        .ok_or(ModelError::Unavailable("page not loaded"))?;
    let id = b
        .parent_id()
        .ok_or(ModelError::Unavailable("parent not loaded"))?;
    Ok(match b.parent_table() {
        Some("block") => SidebarParent::Page(id.into()),
        Some("space") => SidebarParent::Private(view.into()),
        Some("team") => SidebarParent::Team(id.into()),
        _ => return Err(ModelError::Unavailable("unsupported page parent")),
    })
}

pub fn move_sidebar_page(
    map: &RecordMap,
    context: &EditContext,
    view: &str,
    page: &str,
    destination: SidebarParent,
    position: SidebarPosition,
) -> Result<Action> {
    let source = block(map, context, page)?;
    if !source.alive() || !matches!(source.block_type(), "page" | "collection_view_page") {
        return Err(ModelError::Unavailable("not a movable page"));
    }
    let old = sidebar_parent(map, page, view)?;
    if let SidebarParent::Page(id) = &destination {
        // Refuse missing ancestors, cycles and cross-workspace moves. Never infer that
        // an unloaded subtree is safe to move into.
        let mut current = id.as_str();
        let mut seen = FxHashSet::default();
        loop {
            if current == page || !seen.insert(current) {
                return Err(ModelError::Unavailable("drop would create a cycle"));
            }
            let b = block(map, context, current)?;
            if b.parent_table() != Some("block") {
                break;
            }
            current = b
                .parent_id()
                .ok_or(ModelError::Unavailable("missing ancestor"))?;
        }
    }
    let (target, field) = parent_list(context, &destination);
    let record = map
        .record(&target)
        .ok_or_else(|| ModelError::MissingRecord(target.clone()))?;
    let value = &record.value[field];
    if !value.is_null() && !value.is_array() {
        return Err(ModelError::Unavailable("invalid destination list"));
    }
    // Empty Notion pages commonly omit content altogether. List operations create
    // the missing list; an unanchored append is safe even for a partial record.
    let order: Vec<String> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| *id != page)
        .map(str::to_owned)
        .collect();
    let index = position_index(&order, &position)?;
    let (old_pointer, old_field) = parent_list(context, &old);
    if map.record(&old_pointer).is_none() {
        return Err(ModelError::MissingRecord(old_pointer));
    }
    let mut ops = vec![
        Operation::update(context.block(page), json!({"alive": false})),
        Operation::new(
            old_pointer.clone(),
            &[old_field],
            "listRemove",
            json!({"id":page}),
        ),
    ];
    match &destination {
        SidebarParent::Page(_) => {
            let mut args = json!({"ids":[page]});
            if index > 0 && !matches!(position, SidebarPosition::Last) {
                args["after"] = json!(order[index - 1]);
            }
            // insertChildrenAfter without an anchor appends; use listBefore only for
            // the first position in a nonempty page, then set the parent explicitly.
            if index == 0 && !order.is_empty() {
                ops.push(Operation::update(
                    context.block(page),
                    json!({"alive":true,"parent_id":target.id,"parent_table":"block"}),
                ));
                ops.push(Operation::new(
                    target.clone(),
                    &[field],
                    "listBefore",
                    json!({"id":page,"before":order[0]}),
                ));
            } else {
                let mut op = Operation::new(target.clone(), &[field], "insertChildrenAfter", args);
                op.additional_updated_pointers = vec![target.clone(), context.block(page)];
                ops.push(op);
            }
        }
        SidebarParent::Private(_) | SidebarParent::Team(_) => {
            // Notion redundantly removes team membership on a team → Private move.
            if matches!(old, SidebarParent::Team(_))
                && matches!(destination, SidebarParent::Private(_))
            {
                ops.push(Operation::new(
                    old_pointer,
                    &[old_field],
                    "listRemove",
                    json!({"id":page}),
                ));
            }
            let (parent, table) = match &destination {
                SidebarParent::Private(_) => (context.space_id.as_str(), "space"),
                SidebarParent::Team(id) => (id.as_str(), "team"),
                _ => unreachable!(),
            };
            ops.push(Operation::update(
                context.block(page),
                json!({"alive":true,"parent_id":parent,"parent_table":table}),
            ));
            let (command, args) = if index == 0 {
                ("listBefore", json!({"id":page}))
            } else {
                ("listAfter", json!({"id":page,"after":order[index-1]}))
            };
            // Team header drops append, including an empty team (listAfter, no anchor).
            let (command, args) = if matches!(position, SidebarPosition::Last) {
                ("listAfter", json!({"id":page}))
            } else {
                (command, args)
            };
            ops.push(Operation::new(target, &[field], command, args));
            if matches!(destination, SidebarParent::Private(_)) && old != destination {
                ops.push(Operation::update(
                    context.block(page),
                    json!({"permissions":null}),
                ));
                ops.push(Operation::update(context.block(page), json!({"permissions":[{"role":"editor","type":"user_permission","user_id":context.user_id}]})));
            }
        }
    }
    let mut edited = vec![page];
    if let SidebarParent::Page(id) = &old {
        edited.push(id);
    }
    if let SidebarParent::Page(id) = &destination {
        edited.push(id);
    }
    build(
        map,
        context,
        SIDEBAR_DROP_ACTION,
        ops,
        &edited,
        CaretHint::Keep,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Record;
    fn fixture() -> (RecordMap, EditContext) {
        let ctx = EditContext::new("space", "user", ClientId::new(), 1000);
        let mut map = RecordMap::new();
        for (table, id, value) in [
            (
                "space_view",
                "view",
                json!({"id":"view","bookmarked_pages":["a","b","c"],"private_pages":["a","b" ]}),
            ),
            ("team", "team", json!({"id":"team","team_pages":[]})),
            (
                "block",
                "a",
                json!({"id":"a","type":"page","alive":true,"space_id":"space","parent_id":"space","parent_table":"space","content":["child"]}),
            ),
            (
                "block",
                "b",
                json!({"id":"b","type":"page","alive":true,"space_id":"space","parent_id":"space","parent_table":"space","content":[]}),
            ),
            (
                "block",
                "child",
                json!({"id":"child","type":"page","alive":true,"space_id":"space","parent_id":"a","parent_table":"block","content":[]}),
            ),
        ] {
            map.insert(
                Pointer::new(table, id, Some("space".into())),
                Record::new(value, None),
            );
        }
        (map, ctx)
    }
    #[test]
    fn favorite_reorder_matches_captured_whole_list_update_and_undo() {
        let (mut map, ctx) = fixture();
        let action =
            reorder_favorite(&map, &ctx, "view", "a", SidebarPosition::After("b".into())).unwrap();
        assert_eq!(action.transaction.operations.len(), 1);
        let op = &action.transaction.operations[0];
        assert_eq!(op.command, "update");
        assert!(op.path.is_empty());
        assert_eq!(op.args, json!({"bookmarked_pages":["b","a","c"]}));
        action.apply(&mut map).unwrap();
        assert_eq!(
            map.space_view("view")
                .unwrap()
                .bookmarked_pages()
                .collect::<Vec<_>>(),
            ["b", "a", "c"]
        );
        map.apply_operations(&action.inverse).unwrap();
        assert_eq!(
            map.space_view("view")
                .unwrap()
                .bookmarked_pages()
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }
    #[test]
    fn nesting_matches_capture_and_restores_parent_on_undo() {
        let (mut map, ctx) = fixture();
        let action = move_sidebar_page(
            &map,
            &ctx,
            "view",
            "b",
            SidebarParent::Page("a".into()),
            SidebarPosition::Last,
        )
        .unwrap();
        let ops = &action.transaction.operations;
        assert_eq!(ops[0].args, json!({"alive":false}));
        assert_eq!(ops[1].command, "listRemove");
        assert_eq!(ops[1].path, ["private_pages"]);
        assert_eq!(ops[2].command, "insertChildrenAfter");
        assert_eq!(ops[2].args, json!({"ids":["b"]}));
        assert_eq!(ops[2].additional_updated_pointers.len(), 2);
        action.apply(&mut map).unwrap();
        assert_eq!(
            map.block("a").unwrap().content_ids().collect::<Vec<_>>(),
            ["child", "b"]
        );
        assert_eq!(map.block("b").unwrap().parent_id(), Some("a"));
        assert!(map.block("b").unwrap().alive());
        map.apply_operations(&action.inverse).unwrap();
        assert_eq!(
            map.block("a").unwrap().content_ids().collect::<Vec<_>>(),
            ["child"]
        );
        assert_eq!(map.block("b").unwrap().parent_table(), Some("space"));
        assert_eq!(
            map.space_view("view")
                .unwrap()
                .private_pages()
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
    }
    #[test]
    fn team_and_private_wire_membership_permissions_and_rollback() {
        let (mut map, ctx) = fixture();
        let team = move_sidebar_page(
            &map,
            &ctx,
            "view",
            "child",
            SidebarParent::Team("team".into()),
            SidebarPosition::Last,
        )
        .unwrap();
        assert_eq!(team.transaction.operations[1].path, ["content"]);
        assert_eq!(
            team.transaction.operations[2].args,
            json!({"alive":true,"parent_id":"team","parent_table":"team"})
        );
        assert_eq!(team.transaction.operations[3].path, ["team_pages"]);
        team.apply(&mut map).unwrap();
        assert_eq!(
            map.team("team").unwrap().pages().collect::<Vec<_>>(),
            ["child"]
        );
        let private = move_sidebar_page(
            &map,
            &ctx,
            "view",
            "child",
            SidebarParent::Private("view".into()),
            SidebarPosition::First,
        )
        .unwrap();
        let ops = &private.transaction.operations;
        assert_eq!(ops[1].path, ["team_pages"]);
        assert_eq!(ops[2].path, ["team_pages"]); // duplicate removal is in the capture
        assert_eq!(
            ops[3].args,
            json!({"alive":true,"parent_id":"space","parent_table":"space"})
        );
        assert_eq!(ops[4].command, "listBefore");
        assert_eq!(ops[5].args, json!({"permissions":null}));
        assert_eq!(ops[6].args["permissions"][0]["user_id"], "user");
        private.apply(&mut map).unwrap();
        assert_eq!(
            map.space_view("view").unwrap().private_pages().next(),
            Some("child")
        );
        map.apply_operations(&private.inverse).unwrap();
        assert_eq!(
            map.team("team").unwrap().pages().collect::<Vec<_>>(),
            ["child"]
        );
        assert_eq!(map.block("child").unwrap().parent_table(), Some("team"));
        map.apply_operations(&team.inverse).unwrap();
        assert_eq!(map.block("child").unwrap().parent_id(), Some("a"));
    }
    #[test]
    fn sibling_reorder_preserves_parent_and_undo_order() {
        let (mut map, ctx) = fixture();
        let action = move_sidebar_page(
            &map,
            &ctx,
            "view",
            "b",
            SidebarParent::Private("view".into()),
            SidebarPosition::Before("a".into()),
        )
        .unwrap();
        action.apply(&mut map).unwrap();
        assert_eq!(
            map.space_view("view")
                .unwrap()
                .private_pages()
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert!(
            !action
                .transaction
                .operations
                .iter()
                .any(|op| op.args.get("permissions").is_some())
        );
        map.apply_operations(&action.inverse).unwrap();
        assert_eq!(
            map.space_view("view")
                .unwrap()
                .private_pages()
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
    }
    #[test]
    fn refuses_self_descendants_missing_destinations_and_anchors() {
        let (map, ctx) = fixture();
        for parent in ["a", "child", "missing"] {
            assert!(
                move_sidebar_page(
                    &map,
                    &ctx,
                    "view",
                    "a",
                    SidebarParent::Page(parent.into()),
                    SidebarPosition::Last
                )
                .is_err()
            );
        }
        assert!(
            move_sidebar_page(
                &map,
                &ctx,
                "view",
                "a",
                SidebarParent::Team("team".into()),
                SidebarPosition::After("child".into())
            )
            .is_err()
        );
        assert!(reorder_favorite(&map, &ctx, "view", "unknown", SidebarPosition::First).is_err());
        assert!(
            reorder_favorite(&map, &ctx, "view", "a", SidebarPosition::Before("a".into())).is_err()
        );
    }
}
