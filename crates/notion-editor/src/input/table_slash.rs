//! Slash insertion of a captured legacy simple table.
use super::*;
pub(super) fn create(mut state: EditorMut<'_>, menu: &crate::menus::Slash, body: &str, now: f64) {
    if menu.start != 0 || menu.end != body.len() {
        state.editor.effects.push(EditorEffect::Toast("Insert a table from an empty block".into()));
        return;
    }
    match actions::table_create(state.records, &state.env.ctx, &menu.block) {
        Ok(action) => {
            let id = match &action.caret { CaretHint::Blocks(ids) => ids.first().cloned(), _ => None };
            if apply(&mut state, action, true, now) {
                if let Some(id) = id {
                    let first = state.records.block(&id).and_then(|b| Some((b.content_ids().next()?.to_owned(), b.format()["table_block_column_order"][0].as_str()?.to_owned())));
                    if let Some((row,col)) = first { crate::table::open(state, &id, &row, &col); }
                }
            }
        }
        Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}
