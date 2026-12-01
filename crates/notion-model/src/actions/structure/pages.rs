use rustc_hash::FxHashSet;

use super::*;

#[derive(Clone, Debug)]
pub enum PageDestination<'a> {
    Child {
        parent_id: &'a str,
    },
    Private {
        space_view_id: &'a str,
    },
    Collection {
        collection_id: &'a str,
        view_id: &'a str,
    },
}

pub fn create_page(
    map: &RecordMap,
    context: &EditContext,
    destination: PageDestination<'_>,
    title: &str,
) -> Result<Action> {
    let id = context.new_block_id()?;
    let mut text = CrdtText::for_block_property(&id, "title");
    let mut ops = vec![create_block(context, &id, "page", &text, None, false)];
    let action = match destination {
        PageDestination::Child { parent_id } => {
            block(map, context, parent_id)?;
            ops.push(set_parent(context, &id, parent_id));
            ops.push(list(context, parent_id, "listAfter", &id, None));
            "sidebarActions.quickAddPage.directMoveToAdd"
        }
        PageDestination::Private { space_view_id } => {
            ops.push(Operation::update(context.block(&id), json!({
                "permissions": [{"type": "user_permission", "role": "editor", "user_id": context.user_id}]
            })));
            ops.push(Operation::update(
                context.block(&id),
                json!({
                    "parent_id": context.space_id, "parent_table": "space", "alive": true
                }),
            ));
            let view = Pointer::new("space_view", space_view_id, Some(context.space_id.clone()));
            ops.push(Operation::new(
                view,
                &["private_pages"],
                "listAfter",
                json!({"id": id}),
            ));
            "outlinerActions.createPageInSection"
        }
        PageDestination::Collection {
            collection_id,
            view_id,
        } => {
            let mut op = Operation::new(
                context.block(&id),
                &[],
                "setParent",
                json!({
                    "parentId": collection_id, "parentTable": "collection",
                }),
            );
            op.additional_updated_pointers.push(op.pointer.clone());
            ops.push(op);
            let view = Pointer::new("collection_view", view_id, Some(context.space_id.clone()));
            ops.push(Operation::new(
                view,
                &["page_sort"],
                "listAfter",
                json!({ "id": id }),
            ));
            "TableGroupResults.handleAddRowClick"
        }
    };
    let first = transaction(context, action, ops, &[&id]);
    let follow_up = if title.is_empty() {
        Vec::new()
    } else {
        let insert = Operation::text(
            context.block(&id),
            "insertText",
            text.insert_text(&context.client_id, 0, title)?,
        );
        vec![transaction(
            context,
            "Text.handleMutation",
            vec![insert],
            &[&id],
        )]
    };
    Action::finish(map, first, follow_up, CaretHint::Page(id.clone()))
}

pub fn duplicate(map: &RecordMap, context: &EditContext, ids: &[&str]) -> Result<Action> {
    let blocks = super::navigation::selected_roots(map, context, ids)?;
    if blocks.is_empty() {
        return Err(ModelError::Unavailable("no blocks selected"));
    }
    let mut ops = Vec::new();
    let mut edited = Vec::new();
    let copy_client = ClientId::new();
    let mut seen = FxHashSet::default();
    let mut index = 0;
    while index < blocks.len() {
        let parent = parent(map, context, blocks[index])?;
        let count = blocks[index..]
            .iter()
            .take_while(|block| block.parent_id() == Some(parent.id))
            .count();
        let group = &blocks[index..index + count];
        copy_group(
            map,
            context,
            &copy_client,
            group,
            parent.id,
            group.last().map(|block| block.id),
            &mut ops,
            &mut edited,
            &mut seen,
        )?;
        index += count;
    }
    let caret = CaretHint::Blocks(edited.clone());
    let touched: Vec<_> = edited.iter().map(String::as_str).collect();
    build(
        map,
        context,
        "selectableBlockActions.duplicateBlocksSynchronous",
        ops,
        &touched,
        caret,
    )
}

#[allow(clippy::too_many_arguments)]
fn copy_group<'a>(
    map: &'a RecordMap,
    context: &EditContext,
    client: &ClientId,
    blocks: &[Block<'a>],
    parent: &str,
    after: Option<&str>,
    ops: &mut Vec<Operation>,
    edited: &mut Vec<String>,
    seen: &mut FxHashSet<&'a str>,
) -> Result<()> {
    let copies: Vec<_> = blocks.iter().map(|block| -> Result<_> {
        let id = context.new_block_id()?;
        let text = CrdtText::for_block_property(&id, "title");
        ops.push(create_block(context, &id, "copy_indicator", &text, Some(json!({
            "copy_indicator_navigability": "non_nav", "copy_indicator_expected_type": block.block_type(),
        })), false));
        Ok((id, text))
    }).collect::<Result<_>>()?;
    let mut args = json!({ "ids": copies.iter().map(|(id, _)| id).collect::<Vec<_>>() });
    if let Some(after) = after {
        args["after"] = json!(after);
    }
    let mut insert = Operation::new(
        context.block(parent),
        &["content"],
        "insertChildrenAfter",
        args,
    );
    insert
        .additional_updated_pointers
        .push(context.block(parent));
    insert
        .additional_updated_pointers
        .extend(copies.iter().map(|(id, _)| context.block(id)));
    ops.push(insert);

    for (&source, (id, mut text)) in blocks.iter().zip(copies) {
        if !seen.insert(source.id) {
            return Err(ModelError::Unavailable("cycle in copied block tree"));
        }
        edited.push(id.clone());

        let pointer = context.block(&id);
        let mut fields = json!({
            "id": id, "type": source.block_type(), "space_id": context.space_id, "copied_from": source.id,
            "version": source.version(), "last_edited_time": context.time_ms,
            "last_edited_by_id": context.user_id, "last_edited_by_table": "notion_user",
        });
        if let Some(properties) = source.properties().as_object() {
            let mut properties = properties.clone();
            properties.remove("title");
            if !properties.is_empty() {
                fields["properties"] = Value::Object(properties);
            }
        }
        ops.push(Operation::update(pointer.clone(), fields));
        let mut format = source.format().as_object().cloned().unwrap_or_default();
        format.insert(
            "copied_from_pointer".into(),
            json!(context.block(source.id)),
        );
        ops.push(Operation::new(
            pointer.clone(),
            &["format"],
            "update",
            Value::Object(format),
        ));

        let (content, spans) = if let Ok(source_text) = source.crdt() {
            (source_text.visible_text(), source_text.spans())
        } else {
            let mut text = String::new();
            let mut spans = Vec::new();
            for segment in source.title_segments() {
                let start = text.len();
                text.push_str(&segment.text);
                spans.extend(segment.marks.into_iter().map(|mark| crate::Span {
                    range: start..text.len(),
                    mark,
                }));
            }
            (text, spans)
        };
        if !content.is_empty() {
            ops.push(Operation::text(
                pointer.clone(),
                "insertText",
                text.insert_copy(client, 0, &content)?,
            ));
            for span in spans.into_iter().filter(|span| !span.range.is_empty()) {
                ops.push(Operation::text(
                    pointer.clone(),
                    "addAnnotation",
                    text.add_annotation(client, span.range, &span.mark)?,
                ));
            }
        }
        ops.push(Operation::new(
            pointer,
            &["format"],
            "update",
            json!({
                "copy_indicator_navigability": null, "copy_indicator_expected_type": null,
            }),
        ));

        let children: Vec<_> = source
            .content_ids()
            .map(|id| block(map, context, id))
            .collect::<Result<_>>()?;
        if !children.is_empty() {
            copy_group(
                map, context, client, &children, &id, None, ops, edited, seen,
            )?;
        }
        seen.remove(source.id);
    }
    Ok(())
}
