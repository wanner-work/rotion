//! Local structural action builders for gutter affordances.
//! The model has no insert-after-empty or arbitrary drop-placement builder.
use crate::{EditorEffect, EditorMut};
use notion_model::{
    Action, CaretHint, ClientId, Operation, Pointer, RecordMap, Transaction, actions,
};
use serde_json::json;

#[derive(Clone, Debug)]
pub(crate) struct BlockMenu {
    pub id: String,
    pub section: MenuSection,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuSection {
    Main,
    TurnInto,
    Color,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropSide {
    Before,
    After,
    Child,
}
#[derive(Clone, Debug)]
pub(crate) struct BlockDrag {
    pub source: String,
    pub target: String,
    pub side: DropSide,
}

fn action(
    map: &RecordMap,
    ctx: &notion_model::EditContext,
    name: &str,
    ops: Vec<Operation>,
    caret: CaretHint,
) -> notion_model::Result<Action> {
    if ops
        .iter()
        .filter_map(|op| map.record(&op.pointer))
        .any(|record| record.space_id().is_some_and(|space| space != ctx.space_id))
    {
        return Err(notion_model::ModelError::Unavailable(
            "cross-workspace edit",
        ));
    }
    let transaction = Transaction::new(&ctx.space_id, name, ctx.time_ms, ops);
    let inverse = map.inverse_transactions(std::iter::once(&transaction), &ClientId::new())?;
    Ok(Action {
        transaction,
        follow_up: Vec::new(),
        inverse,
        caret,
    })
}

pub(crate) fn insert_below(mut state: EditorMut<'_>, id: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    let result = insert_after_action(state.records, &state.env.ctx, id);
    match result {
        Ok((action, new_id)) => {
            if crate::input::apply(&mut state, action, true, now) {
                crate::input::open_slash(&mut state, &new_id, now);
            }
        }
        Err(error) => state
            .editor
            .effects
            .push(EditorEffect::Toast(error.to_string())),
    }
}
pub(crate) fn insert_after_action(
    map: &RecordMap,
    ctx: &notion_model::EditContext,
    id: &str,
) -> notion_model::Result<(Action, String)> {
    let block = map
        .block(id)
        .ok_or(notion_model::ModelError::Unavailable("missing block"))?;
    let parent = block
        .parent_id()
        .filter(|_| block.parent_table() == Some("block"))
        .ok_or(notion_model::ModelError::Unavailable("block has no parent"))?;
    let new_id = ctx.new_block_id()?;
    let pointer = Pointer::block(&new_id, &ctx.space_id);
    let value = json!({"id":new_id,"type":"text","space_id":ctx.space_id,
        "created_time":ctx.time_ms,"created_by_table":"notion_user","created_by_id":ctx.user_id,
        "last_edited_time":ctx.time_ms});
    let operations = vec![
        Operation::new(pointer.clone(), &[], "set", value),
        Operation::update(
            pointer.clone(),
            json!({"parent_id":parent,"parent_table":"block","alive":true}),
        ),
        Operation::new(
            Pointer::block(parent, &ctx.space_id),
            &["content"],
            "listAfter",
            json!({"after":id,"id":new_id}),
        ),
        Operation::touch(pointer, &ctx.user_id, ctx.time_ms),
    ];
    let action = action(
        map,
        ctx,
        "Text.handleEnter",
        operations,
        CaretHint::text(&new_id, 0),
    )?;
    Ok((action, new_id))
}

pub(crate) fn duplicate(mut state: EditorMut<'_>, id: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    match actions::duplicate(state.records, &state.env.ctx, &[id]) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}
pub(crate) fn delete(mut state: EditorMut<'_>, id: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    match actions::delete_blocks(state.records, &state.env.ctx, &[id]) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}
pub(crate) fn turn(mut state: EditorMut<'_>, id: &str, kind: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    match actions::turn_into(state.records, &state.env.ctx, id, kind) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}
pub(crate) fn color(mut state: EditorMut<'_>, id: &str, color: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    let ctx = &state.env.ctx;
    let pointer = Pointer::block(id, &ctx.space_id);
    let operations = vec![
        Operation::new(
            pointer.clone(),
            &["format"],
            "update",
            json!({"block_color":color}),
        ),
        Operation::touch(pointer, &ctx.user_id, ctx.time_ms),
    ];
    match action(
        state.records,
        &state.env.ctx,
        "blockActions.setColor",
        operations,
        CaretHint::Keep,
    ) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}

pub(crate) fn relocate(mut state: EditorMut<'_>, drag: &BlockDrag, now: f64) {
    if state.env.read_only || drag.source == drag.target {
        return;
    }
    let Some(source) = state.records.block(&drag.source) else {
        return;
    };
    let Some(target) = state.records.block(&drag.target) else {
        return;
    };
    let Some(old_parent) = source
        .parent_id()
        .filter(|_| source.parent_table() == Some("block"))
    else {
        return;
    };
    let destination = if drag.side == DropSide::Child {
        target.id
    } else {
        let Some(parent) = target
            .parent_id()
            .filter(|_| target.parent_table() == Some("block"))
        else {
            return;
        };
        parent
    };
    // Never move a block into its own subtree.
    let mut parent = Some(destination);
    let mut seen = rustc_hash::FxHashSet::default();
    while let Some(id) = parent {
        if id == source.id {
            return;
        }
        if !seen.insert(id.to_owned()) {
            break;
        }
        parent = state
            .records
            .block(id)
            .and_then(|b| b.parent_id().filter(|_| b.parent_table() == Some("block")));
    }
    let ctx = &state.env.ctx;
    let pointer = Pointer::block(&drag.source, &ctx.space_id);
    let dest = Pointer::block(destination, &ctx.space_id);
    let (command, args) = match drag.side {
        DropSide::Before => ("listBefore", json!({"id":drag.source,"before":drag.target})),
        DropSide::After => ("listAfter", json!({"id":drag.source,"after":drag.target})),
        // Nested right under the target's line: its first child, where the drop line shows.
        DropSide::Child => ("listBefore", json!({"id":drag.source})),
    };
    let operations = vec![
        Operation::update(pointer.clone(), json!({"alive":false})),
        Operation::new(
            Pointer::block(old_parent, &ctx.space_id),
            &["content"],
            "listRemove",
            json!({"id":drag.source}),
        ),
        Operation::update(
            pointer.clone(),
            json!({"parent_id":destination,"parent_table":"block","alive":true}),
        ),
        Operation::new(dest, &["content"], command, args),
        Operation::touch(pointer, &ctx.user_id, ctx.time_ms),
    ];
    match action(
        state.records,
        &state.env.ctx,
        "selectableBlockActions.moveBlocks",
        operations,
        CaretHint::Keep,
    ) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
}
