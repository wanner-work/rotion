//! Click below the document to continue writing.
use super::*;
use serde_json::json;

pub(crate) fn click_below(mut state: EditorMut<'_>, now: f64) {
    if state.env.read_only { return; }
    state.editor.table_cell = None;
    state.editor.table_range = None;
    let page = state.editor.page_id().to_owned();
    let last = state.records.block(&page).and_then(|p| p.content_ids().last().map(str::to_owned));
    if let Some(id) = last {
        let is_empty_text = state.records.block(&id).is_some_and(|b| b.block_type() == "text" && b.crdt().is_ok_and(|t| t.visible_text().is_empty()));
        if is_empty_text {
            state.editor.selection = Some(Selection::caret(id, 0));
        } else {
            match crate::gutter::insert_after_action(state.records, &state.env.ctx, &id) {
                Ok((action, _)) => { apply(&mut state, action, true, now); }
                Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
            }
        }
    } else {
        let ctx = &state.env.ctx;
        let Ok(id) = ctx.new_block_id() else { return; };
        let pointer = notion_model::Pointer::block(&id, &ctx.space_id);
        let operations = vec![
            Operation::new(pointer.clone(), &[], "set", json!({"id":id,"type":"text","space_id":ctx.space_id,"created_time":ctx.time_ms,"created_by_table":"notion_user","created_by_id":ctx.user_id,"last_edited_time":ctx.time_ms})),
            Operation::update(pointer.clone(), json!({"parent_id":page,"parent_table":"block","alive":true})),
            Operation::new(notion_model::Pointer::block(&page,&ctx.space_id), &["content"], "listAfter", json!({"id":id})),
            Operation::touch(pointer, &ctx.user_id, ctx.time_ms),
        ];
        let transaction = Transaction::new(&ctx.space_id, "Text.handleEnter", ctx.time_ms, operations);
        match state.records.inverse_transactions(std::iter::once(&transaction), &ClientId::new()) {
            Ok(inverse) => { apply(&mut state, Action { transaction, follow_up: vec![], inverse, caret: CaretHint::text(id,0) }, true, now); }
            Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
        }
    }
}
