//! Input, local action application and per-editor undo history.
mod clipboard;
mod bottom;
mod table_slash;
pub(crate) use bottom::click_below;
mod filter;
pub(crate) use clipboard::{copy_selection, copy_synced, paste};
mod format;
pub(crate) use format::{LinkPrompt, annotate, clear_background, commit_link, open_link};
mod history;
pub(crate) use history::apply;
pub(crate) use history::toggle_todo;
pub(crate) use history::history;
pub(crate) use history::stop_typing;
use history::run;
/// A structural, undoable edit from outside the input module (e.g. the page icon).
pub(crate) fn run_action(state: &mut EditorMut<'_>, action: notion_model::Result<Action>, now: f64) -> bool {
    run(state, action, true, now)
}
mod selection;
mod code;
pub(crate) use code::{add_first_child, set_code_language};
pub(crate) use selection::{TextDrag, begin_text_drag, extend_text_drag};
use crate::{EditorEffect, EditorMut};
use notion_model::{Action, CaretHint, ClientId, Mark, Operation, Transaction, actions};
use rune::{Key, KeyEvent};
use selection::{enter_cross, enter_selection, replace_blocks, replace_cross};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Text {
        block: String,
        anchor: usize,
        focus: usize,
    },
    Cross {
        anchor_block: String,
        anchor: usize,
        focus_block: String,
        focus: usize,
    },
    Blocks(Vec<String>),
}
impl Selection {
    pub fn caret(block: String, at: usize) -> Self {
        Self::Text {
            block,
            anchor: at,
            focus: at,
        }
    }
}
#[derive(Clone)]
pub(crate) struct History {
    ops: Vec<Operation>,
    before: Option<Selection>,
    after: Option<Selection>,
    time: f64,
    typing: bool,
}
fn insert(state: &mut EditorMut<'_>, id: &str, a: usize, b: usize, value: &str, now: f64) {
    let action = if a == b {
        actions::type_text(state.records, &state.env.ctx, id, a, value)
    } else {
        actions::replace_text(state.records, &state.env.ctx, id, a.min(b)..a.max(b), value)
    };
    if run(state, action, false, now) {
        let marks = state.editor.typing_marks.clone();
        for mark in marks {
            let start = a.min(b);
            if !value.is_empty() {
                let action = actions::annotate_selection(
                    state.records,
                    &state.env.ctx,
                    id,
                    start..start + value.len(),
                    &mark,
                );
                run(state, action, false, now);
            }
        }
        let body = text(state, id);
        let caret_at_end = matches!(&state.editor.selection, Some(Selection::Text { block, focus, .. }) if block == id && *focus == body.len());
        let maybe_unfinished_bold = body.ends_with('*')
            && !body.ends_with("**")
            && body[..body.len() - 1]
                .rfind("**")
                .is_some_and(|i| i + 2 < body.len() - 1);
        if caret_at_end && !maybe_unfinished_bold {
            if let Ok(Some(filter)) = actions::markdown_shortcut(state.records, &state.env.ctx, id)
            {
                let is_inline = filter
                    .transactions()
                    .flat_map(|tx| &tx.operations)
                    .any(|op| op.command == "addAnnotation");
                let prior = is_inline
                    .then(|| state.records.block(id).and_then(|block| block.crdt().ok()))
                    .flatten();
                let opens_toggle = filter.transactions().flat_map(|tx| &tx.operations)
                    .any(|op| op.args["toggleable"].as_bool() == Some(true));
                if apply(state, filter, true, now) {
                    if opens_toggle { state.editor.set_toggle(id.to_owned(), true); }
                    if let Some(prior) = prior {
                        match self::filter::inline_inverse(
                            state.records,
                            &state.env.ctx,
                            id,
                            &prior,
                        ) {
                            Ok(ops) => {
                                if let Some(step) = state.editor.undo.last_mut() {
                                    step.ops = ops;
                                }
                            }
                            Err(error) => state
                                .editor
                                .effects
                                .push(EditorEffect::Toast(error.to_string())),
                        }
                    }
                }
            }
        } else if !caret_at_end {
            if let Some(Selection::Text { focus, .. }) = state.editor.selection.clone() {
                // `# `, `- `, `1. ` or `[]` typed at the start of an existing paragraph turns it into a
                // heading or list item.
                if let Ok(Some(filter)) =
                    actions::markdown_prefix_shortcut(state.records, &state.env.ctx, id, focus)
                {
                    apply(state, filter, true, now);
                } else {
                    self::filter::inline_at_cursor(state, id, focus, now);
                }
            }
        }
        update_slash(state);
        crate::mention::update(state);
    }
}
pub(crate) fn open_slash(state: &mut EditorMut<'_>, id: &str, now: f64) {
    insert(state, id, 0, 0, "/", now);
}
fn update_slash(state: &mut EditorMut<'_>) {
    let Some(Selection::Text {
        block,
        anchor,
        focus,
    }) = state.editor.selection.clone()
    else {
        state.editor.slash = None;
        return;
    };
    if anchor != focus {
        state.editor.slash = None;
        return;
    }
    let body = text(state, &block);
    let Some(prefix) = body.get(..focus) else {
        state.editor.slash = None;
        return;
    };
    let Some(start) = prefix.rfind('/') else {
        state.editor.slash = None;
        return;
    };
    let query = &prefix[start + 1..];
    if query.contains('\n')
        || (start > 0
            && !prefix[..start]
                .chars()
                .last()
                .is_some_and(char::is_whitespace))
    {
        state.editor.slash = None;
        return;
    }
    let found = crate::menus::matches(query);
    if found.is_empty() && query.chars().count() >= 3 {
        state.editor.slash = None;
        return;
    }
    let selected = state
        .editor
        .slash
        .as_ref()
        .filter(|menu| menu.block == block && menu.start == start)
        .map_or(0, |m| m.selected.min(found.len().saturating_sub(1)));
    state.editor.slash = Some(crate::menus::Slash {
        block,
        start,
        end: focus,
        query: query.to_owned(),
        selected,
    });
}
pub(crate) fn accept_slash(mut state: EditorMut<'_>, index: usize, now: f64) {
    let Some(menu) = state.editor.slash.clone() else {
        return;
    };
    let Some(command) = crate::menus::matches(&menu.query).get(index).copied() else {
        return;
    };
    let body = text(&state, &menu.block);
    state.editor.slash = None;
    let place = caret_place(&state);
    state.editor.note_activity(format!("Chose \"{}\" in the slash menu{place}", command.kind));
    if matches!(command.kind, "image" | "file" | "video" | "audio") {
        let action = actions::create_media_block(state.records, &state.env.ctx, &menu.block, menu.start..menu.end, command.kind);
        run(&mut state, action, true, now);
        return;
    }
    if command.kind == "table" { table_slash::create(state, &menu, &body, now); return; }
    if let Some(count) = command.kind.strip_prefix("columns_").and_then(|n| n.parse::<usize>().ok()) {
        if menu.start != 0 || menu.end != body.len() {
            state.editor.effects.push(EditorEffect::Toast("Insert columns from an empty block".into()));
            return;
        }
        let action = actions::create_columns(state.records, &state.env.ctx, &menu.block, count);
        run(&mut state, action, true, now);
        return;
    }
    if menu.start == 0 && menu.end == body.len() {
        let action = actions::slash_replace(
            state.records,
            &state.env.ctx,
            &menu.block,
            menu.start..menu.end,
            command.kind,
        );
        run(&mut state, action, true, now);
    } else {
        let mut staged = state.records.clone();
        let mut transactions = Vec::new();
        let mut inverse = Vec::new();
        let result: notion_model::Result<()> = (|| {
            let del =
                actions::delete_range(&staged, &state.env.ctx, &menu.block, menu.start..menu.end)?;
            stage_action(&mut staged, del, &mut transactions, &mut inverse)?;
            let turn = actions::turn_into(&staged, &state.env.ctx, &menu.block, command.kind)?;
            stage_action(&mut staged, turn, &mut transactions, &mut inverse)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                *state.records = staged;
                state.editor.invalidate_structure();
                let after = Some(Selection::caret(menu.block.clone(), menu.start));
                state.editor.undo.push(History {
                    ops: inverse,
                    before: state.editor.selection.clone(),
                    after: after.clone(),
                    time: now,
                    typing: false,
                });
                state.editor.redo.clear();
                state.editor.selection = after;
                state.editor.effects.push(EditorEffect::Commit {
                    transactions,
                    flush_now: true,
                });
            }
            Err(e) => state
                .editor
                .effects
                .push(EditorEffect::Toast(e.to_string())),
        }
    }
}
fn text(state: &EditorMut<'_>, id: &str) -> String {
    state
        .records
        .block(id)
        .and_then(|b| b.crdt().ok())
        .map(|t| t.visible_text())
        .unwrap_or_default()
}
pub(crate) fn boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}
/// Structural block range from `a` to `b` (either order), inclusive.
///
/// Across nesting levels the range is lifted to the closest common parent, like
/// Notion: from a toggle's child to a block after the toggle selects the toggle (with
/// its children) and the following siblings; from a block into its own child selects
/// just that block.
pub(crate) fn block_range(state: &EditorMut<'_>, a: &str, b: &str) -> Option<Vec<String>> {
    if a == state.editor.page_id() || b == state.editor.page_id() {
        return None;
    }
    if let Some(range) = sibling_range(state, a, b) {
        return Some(range);
    }
    let ids = crate::render::block_ids(state.records, state.editor.page_id(), &state.env.toggles_open);
    let start = ids.iter().position(|x| x == a)?;
    let end = ids.iter().position(|x| x == b)?;
    Some(ids[start.min(end)..=start.max(end)].to_vec())
}
/// `id` and its parents up to the page (None if the chain does not reach the page,
/// e.g. the shared content of a synced block living elsewhere).
pub(crate) fn ancestry(state: &EditorMut<'_>, id: &str) -> Option<Vec<String>> {
    let page = state.editor.page_id();
    let mut chain = vec![id.to_owned()];
    let mut at = id.to_owned();
    while at != page {
        let block = state.records.block(&at)?;
        if block.parent_table() != Some("block") {
            return None;
        }
        at = block.parent_id()?.to_owned();
        if chain.contains(&at) || chain.len() > 64 {
            return None;
        }
        chain.push(at.clone());
    }
    Some(chain)
}
fn sibling_range(state: &EditorMut<'_>, a: &str, b: &str) -> Option<Vec<String>> {
    let chain_a = ancestry(state, a)?;
    let chain_b = ancestry(state, b)?;
    let common = chain_a.iter().position(|id| chain_b.contains(id))?;
    let parent = &chain_a[common];
    if common == 0 {
        return Some(vec![a.to_owned()]);
    }
    let in_b = chain_b.iter().position(|id| id == parent)?;
    if in_b == 0 {
        return Some(vec![b.to_owned()]);
    }
    let (child_a, child_b) = (&chain_a[common - 1], &chain_b[in_b - 1]);
    let siblings: Vec<String> = state
        .records
        .block(parent)?
        .content_ids()
        .filter(|id| state.records.block(id).is_some_and(|b| b.alive()))
        .map(str::to_owned)
        .collect();
    let i = siblings.iter().position(|id| id == child_a)?;
    let j = siblings.iter().position(|id| id == child_b)?;
    Some(siblings[i.min(j)..=i.max(j)].to_vec())
}
/// Text gestures keep their precise endpoints. Escape promotes the span
/// to a structural range, including any enclosing blocks at its edges.
fn extended(anchor_block: String, anchor: usize, focus_block: String, focus: usize) -> Selection {
    if anchor_block == focus_block {
        Selection::Text { block: focus_block, anchor, focus }
    } else {
        Selection::Cross { anchor_block, anchor, focus_block, focus }
    }
}

pub(crate) fn select_range(state: &mut EditorMut<'_>, from: &str, to: &str) {
    let ids = block_range(state, from, to).unwrap_or_else(|| vec![to.to_owned()]);
    let chain = ancestry(state, from).unwrap_or_default();
    state.editor.block_anchor = ids.iter().find(|id| **id == from || chain.contains(id)).cloned();
    state.editor.selection = Some(Selection::Blocks(ids));
}

/// Shift selects a range; Cmd-Shift toggles a subtree in document order.
pub(crate) fn select_click(mut state: EditorMut<'_>, id: &str, toggle: bool) -> bool {
    if id == state.editor.page_id() { return false; }
    let mut ids = match &state.editor.selection {
        Some(Selection::Blocks(ids)) => ids.clone(),
        Some(Selection::Text { block, .. }) if block != state.editor.page_id() => vec![block.clone()],
        _ => Vec::new(),
    };
    state.editor.table_cell = None;
    state.editor.table_range = None;
    if toggle {
        state.editor.block_anchor = None;
        if let Some(i) = ids.iter().position(|x| x == id) {
            ids.remove(i);
        } else {
            ids.push(id.to_owned());
            let order = crate::render::block_ids(state.records, state.editor.page_id(), &state.env.toggles_open);
            let selected: rustc_hash::FxHashSet<_> = ids.iter().map(String::as_str).collect();
            ids = order.into_iter().filter(|x| selected.contains(x.as_str()) &&
                !ancestry(&state, x).is_some_and(|chain| chain.iter().skip(1).any(|p| selected.contains(p.as_str())))).collect();
        }
    } else {
        if ids.len() == 1 && ids[0] == id && matches!(state.editor.selection, Some(Selection::Text { .. })) {
            return false;
        }
        let anchor = state.editor.block_anchor.as_ref().filter(|a| ids.contains(a))
            .or(ids.first()).cloned().unwrap_or_else(|| id.to_owned());
        select_range(&mut state, &anchor, id);
        state.editor.block_menu = None;
        return true;
    }
    state.editor.selection = (!ids.is_empty()).then_some(Selection::Blocks(ids));
    state.editor.block_menu = None;
    true
}
/// The first visible block below `id` that is not one of its descendants.
fn after_subtree(state: &EditorMut<'_>, id: &str) -> Option<String> {
    let ids = crate::render::block_ids(
        state.records,
        state.editor.page_id(),
        &state.env.toggles_open,
    );
    let i = ids.iter().position(|x| x == id)?;
    ids[i + 1..]
        .iter()
        .find(|next| !ancestry(state, next).is_some_and(|chain| chain[1..].iter().any(|p| p == id)))
        .cloned()
}
/// Plain arrows walk visible blocks, including the lines inside a callout.
fn block_neighbor(state: &EditorMut<'_>, id: &str, down: bool) -> Option<String> {
    let ids = crate::render::block_ids(state.records, state.editor.page_id(), &state.env.toggles_open);
    let i = ids.iter().position(|x| x == id)?;
    ids.get(if down { i + 1 } else { i.checked_sub(1)? }).cloned()
}
fn adjacent(state: &EditorMut<'_>, id: &str, down: bool) -> Option<String> {
    let ids = crate::render::visible_ids(
        state.records,
        state.editor.page_id(),
        &state.env.toggles_open,
    );
    let i = ids.iter().position(|x| x == id)?;
    let target = if down {
        i.checked_add(1)?
    } else {
        i.checked_sub(1)?
    };
    ids.get(target).cloned()
}
fn stage_action(
    map: &mut notion_model::RecordMap,
    action: Action,
    txs: &mut Vec<Transaction>,
    inverse: &mut Vec<Operation>,
) -> notion_model::Result<()> {
    action.apply(map)?;
    txs.extend(action.transactions().cloned());
    let mut ops = action.inverse;
    ops.append(inverse);
    *inverse = ops;
    Ok(())
}
pub(crate) fn key(mut state: EditorMut<'_>, ev: &KeyEvent, now: f64) -> bool {
    log_input(&mut state, ev);
    if matches!(ev.key, Key::Escape) && state.editor.block_drag.take().is_some() {
        state.editor.drag_point = None;
        return true;
    }
    if state.editor.code_menu.take().is_some() && matches!(ev.key, Key::Escape) {
        return true;
    }
    if state.editor.block_menu.is_some() && matches!(ev.key, Key::Escape) {
        state.editor.block_menu = None;
        return true;
    }
    if state.editor.mention.is_some() {
        match ev.key {
            Key::Escape => {
                state.editor.mention = None;
                return true;
            }
            Key::Up | Key::Down => {
                let menu = state.editor.mention.as_mut().unwrap();
                let len = menu.results.len();
                if len > 0 {
                    menu.selected = if matches!(ev.key, Key::Down) {
                        (menu.selected + 1) % len
                    } else {
                        (menu.selected + len - 1) % len
                    };
                }
                return true;
            }
            Key::Enter | Key::Tab if !state.env.read_only => {
                let index = state.editor.mention.as_ref().unwrap().selected;
                crate::mention::accept(state, index, now);
                return true;
            }
            _ => {}
        }
    }
    // Undo also works without a caret, e.g. right after picking a page icon.
    if state.editor.selection.is_none() && ev.is_command('z') && !state.env.read_only {
        let stack = if ev.mods.shift { &state.editor.redo } else { &state.editor.undo };
        if stack.is_empty() {
            return false;
        }
        history(&mut state, ev.mods.shift, now);
        return true;
    }
    let Some(selection) = state.editor.selection.clone() else {
        return false;
    };
    if !ev.is_command('a') {
        state.editor.select_all_armed = false;
    }
    if !matches!(ev.key, Key::Up | Key::Down) {
        state.editor.goal_x = None;
    }
    if matches!(
        ev.key,
        Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::Enter
            | Key::Tab
            | Key::Escape
    ) {
        state.editor.typing_marks.clear();
    }
    if ev.is_command('z') && !state.env.read_only {
        history(&mut state, ev.mods.shift, now);
        return true;
    }
    if state.editor.slash.is_some() {
        match ev.key {
            Key::Escape => {
                state.editor.slash = None;
                return true;
            }
            Key::Up | Key::Down => {
                let menu = state.editor.slash.as_mut().unwrap();
                let len = crate::menus::matches(&menu.query).len();
                if len > 0 {
                    menu.selected = if matches!(ev.key, Key::Down) {
                        (menu.selected + 1) % len
                    } else {
                        (menu.selected + len - 1) % len
                    };
                }
                return true;
            }
            Key::Enter | Key::Tab if !state.env.read_only => {
                let index = state.editor.slash.as_ref().unwrap().selected;
                accept_slash(state, index, now);
                return true;
            }
            _ => {}
        }
    }
    if let Selection::Cross {
        anchor_block,
        anchor,
        focus_block,
        focus,
    } = &selection
    {
        if !state.env.read_only {
            match &ev.key {
                Key::Enter if !ev.mods.shift => {
                    enter_cross(&mut state, selection.clone(), now);
                    return true;
                }
                Key::Enter => {
                    replace_cross(&mut state, selection.clone(), "\n", now);
                    return true;
                }
                Key::Backspace | Key::Delete => {
                    replace_cross(&mut state, selection.clone(), "", now);
                    return true;
                }
                Key::Text(value) if !ev.mods.cmd && !ev.mods.ctrl => {
                    replace_cross(&mut state, selection.clone(), value, now);
                    return true;
                }
                _ => {}
            }
        }
        if matches!(ev.key, Key::Left | Key::Right | Key::Up | Key::Down) {
            state.editor.selection = Some(Selection::caret(focus_block.clone(), *focus));
            let inner = EditorMut {
                editor: &mut *state.editor,
                records: &mut *state.records,
                env: state.env.clone(),
            };
            let mut plain = ev.clone();
            plain.mods.shift = false;
            let handled = key(inner, &plain, now);
            if ev.mods.shift {
                if let Some(Selection::Text {
                    block, focus: at, ..
                }) = state.editor.selection.clone()
                {
                    let next = extended(anchor_block.clone(), *anchor, block, at);
                    state.editor.selection = Some(next);
                }
            }
            return handled;
        }
        if matches!(ev.key, Key::Escape) {
            select_range(&mut state, anchor_block, focus_block);
            return true;
        }
        return false;
    }
    if let Selection::Blocks(ids) = selection {
        if ev.is_command('a') {
            if let Some(page) = state.records.block(state.editor.page_id()) {
                state.editor.selection = Some(Selection::Blocks(page.content_ids().map(str::to_owned).collect()));
            }
            return true;
        }
        match &ev.key {
            Key::Command('d') if ev.mods.cmd && !state.env.read_only => {
                let refs: Vec<_> = ids.iter().map(String::as_str).collect();
                let action = actions::duplicate(state.records, &state.env.ctx, &refs);
                run(&mut state, action, true, now);
            }
            Key::Tab if !state.env.read_only => {
                let refs: Vec<_> = ids.iter().map(String::as_str).collect();
                let action = if ev.mods.shift {
                    actions::outdent(state.records, &state.env.ctx, &refs)
                } else {
                    actions::indent(state.records, &state.env.ctx, &refs)
                };
                run(&mut state, action, true, now);
            }
            Key::Up | Key::Down if ev.mods.cmd && ev.mods.shift && !state.env.read_only => {
                let refs: Vec<_> = ids.iter().map(String::as_str).collect();
                let dir = if matches!(ev.key, Key::Up) {
                    actions::Direction::Up
                } else {
                    actions::Direction::Down
                };
                let action = actions::move_blocks(state.records, &state.env.ctx, &refs, dir);
                run(&mut state, action, true, now);
            }
            Key::Backspace | Key::Delete if !state.env.read_only => {
                let refs: Vec<_> = ids.iter().map(String::as_str).collect();
                let action = actions::delete_blocks(state.records, &state.env.ctx, &refs);
                run(&mut state, action, true, now);
            }
            Key::Enter if ids.len() == 1 && state.records.block(&ids[0]).is_some_and(|b| b.block_type() == "table") => {
                let table = ids[0].clone();
                crate::table::enter_table(state.reborrow(), &table);
            }
            Key::Enter if !state.env.read_only && ids.len() == 1
                && state.records.block(&ids[0]).is_some_and(|b| matches!(b.block_type(), "image" | "file" | "pdf" | "video" | "audio" | "embed")) => {
                let action = crate::gutter::insert_after_action(state.records, &state.env.ctx, &ids[0]).map(|(action, _)| action);
                run(&mut state, action, true, now);
            }
            Key::Enter if !ids.is_empty() => {
                let mut id = ids[0].clone();
                for _ in 0..64 {
                    let Some(b) = state.records.block(&id).filter(|b| b.block_type() == "callout" && b.format()["callout_version"] == 2) else { break };
                    let Some(first) = b.content_ids().next() else { break };
                    id = first.to_owned();
                }
                state.editor.selection = Some(Selection::caret(id, 0))
            }
            Key::Text(value) if !state.env.read_only && !ev.mods.cmd && !ev.mods.ctrl => {
                replace_blocks(&mut state, ids, value, now)
            }
            Key::Escape => state.editor.selection = None,
            Key::Up | Key::Down if !ids.is_empty() => {
                let down = matches!(ev.key, Key::Down);
                let first = ids.first().unwrap();
                let last = ids.last().unwrap();
                let edge = if down { last } else { first };
                if ev.mods.shift {
                    let anchor = state.editor.block_anchor.as_ref()
                        .filter(|a| *a == first || *a == last).unwrap_or(first).clone();
                    // Reverse direction by retracting the moving edge, even
                    // when the range already touches the top/bottom of the page.
                    let backwards = ids.len() > 1 && anchor == *last;
                    if ids.len() > 1 && down == backwards {
                        let mut shorter = ids;
                        if down { shorter.remove(0); } else { shorter.pop(); }
                        state.editor.selection = Some(Selection::Blocks(shorter));
                        return true;
                    }
                    let next = if down {
                        after_subtree(&state, edge)
                    } else {
                        block_neighbor(&state, edge, false)
                    };
                    if let Some(next) = next {
                        // Extend one edge at a time. Leaving a callout from a selected
                        // line must not silently include its unselected siblings.
                        let range = block_range(&state, edge, &next);
                        let add = range.as_ref().and_then(|range| {
                            if down { range.last() } else { range.first() }
                        }).cloned().unwrap_or(next);
                        if ancestry(&state, edge).is_some_and(|chain| chain.contains(&add)) {
                            select_range(&mut state, &anchor, &add);
                        } else {
                            let mut expanded = ids;
                            if down { expanded.push(add); } else { expanded.insert(0, add); }
                            state.editor.block_anchor = Some(anchor);
                            state.editor.selection = Some(Selection::Blocks(expanded));
                        }
                    }
                } else if let Some(next) = block_neighbor(&state, edge, down) {
                    state.editor.block_anchor = None;
                    state.editor.selection = Some(Selection::Blocks(vec![next]));
                }
            }
            _ => return false,
        }
        return true;
    }
    let Selection::Text {
        block: id,
        anchor,
        focus,
    } = selection
    else {
        unreachable!()
    };
    let body = text(&state, &id);
    let a = boundary(&body, anchor);
    let b = boundary(&body, focus);
    // ⌘K with selected text = link (like Notion); with a bare caret it is left to the
    // host, which opens search.
    if ev.is_command('k') && !state.env.read_only && a != b {
        open_link(&mut state, &id, a.min(b)..a.max(b));
        return true;
    }
    if ev.is_command('a') {
        if state.editor.select_all_armed {
            if let Some(page) = state.records.block(state.editor.page_id()) {
                state.editor.selection = Some(Selection::Blocks(
                    page.content_ids().map(str::to_owned).collect(),
                ));
            }
        } else {
            state.editor.select_all_armed = true;
            state.editor.selection = Some(Selection::Text {
                block: id,
                anchor: 0,
                focus: body.len(),
            });
        }
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        state.editor.block_anchor = None;
        state.editor.selection = Some(Selection::Blocks(vec![id]));
        return true;
    }
    if ev.mods.cmd
        && matches!(ev.key, Key::Command('b' | 'i' | 'u' | 's' | 'e' | 'h'))
        && !state.env.read_only
    {
        let mark = match ev.key {
            Key::Command('b') => Mark::Bold,
            Key::Command('i') => Mark::Italic,
            Key::Command('u') => Mark::Underline,
            Key::Command('s') if ev.mods.shift => Mark::Strikethrough,
            Key::Command('e') => Mark::Code,
            Key::Command('h') if ev.mods.shift => Mark::Color("yellow_background".into()),
            _ => return false,
        };
        if a == b {
            if let Some(index) = state.editor.typing_marks.iter().position(|m| m == &mark) {
                state.editor.typing_marks.remove(index);
            } else {
                state.editor.typing_marks.push(mark);
            }
        } else {
            annotate(&mut state, &id, a.min(b)..a.max(b), mark, now);
        }
        return true;
    }
    if ev.mods.cmd && ev.mods.alt && !state.env.read_only {
        if let Key::Command(c @ '0'..='9') = ev.key {
            let kind = match c {
                '0' => "text",
                '1' => "header",
                '2' => "sub_header",
                '3' => "sub_sub_header",
                '4' => "to_do",
                '5' => "bulleted_list",
                '6' => "numbered_list",
                '7' => "toggle",
                '8' => "code",
                _ => "page",
            };
            let action = actions::turn_into(state.records, &state.env.ctx, &id, kind);
            run(&mut state, action, true, now);
            return true;
        }
    }
    if ev.mods.cmd && ev.mods.shift && matches!(ev.key, Key::Up | Key::Down) && !state.env.read_only
    {
        let dir = if matches!(ev.key, Key::Up) {
            actions::Direction::Up
        } else {
            actions::Direction::Down
        };
        let action = actions::move_blocks(state.records, &state.env.ctx, &[&id], dir);
        run(&mut state, action, true, now);
        return true;
    }
    if ev.is_command('d') && !state.env.read_only {
        let action = actions::duplicate(state.records, &state.env.ctx, &[&id]);
        run(&mut state, action, true, now);
        return true;
    }
    match &ev.key {
        Key::Text(value) if !state.env.read_only && !ev.mods.cmd && !ev.mods.ctrl => {
            insert(&mut state, &id, a, b, value, now)
        }
        Key::Enter if !state.env.read_only && ev.mods.cmd => {
            if let Some(block) = state.records.block(&id) {
                match block.block_type() {
                    "to_do" => {
                        let action = actions::toggle_todo(state.records, &state.env.ctx, &id);
                        run(&mut state, action, true, now);
                    }
                    _ if block.block_type() == "toggle" || block.format()["toggleable"].as_bool() == Some(true) => {
                        let open = !state.env.toggles_open.contains(&id);
                        state.editor.set_toggle(id, open);
                    }
                    "page" => state.editor.effects.push(EditorEffect::OpenPage {
                        page_id: id,
                        new_tab: false,
                        background: false,
                    }),
                    _ => {}
                }
            }
        }
        Key::Enter if !state.env.read_only && ev.mods.shift => {
            insert(&mut state, &id, a, b, "\n", now)
        }
        Key::Enter if !state.env.read_only => {
            let is_code = state
                .records
                .block(&id)
                .is_some_and(|b| b.block_type() == "code");
            if is_code {
                // A new line keeps the current line's indentation.
                let start = code::line_start(&body, a.min(b));
                let indent: String = body[start..a.min(b)].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                insert(&mut state, &id, a, b, &format!("\n{indent}"), now);
            } else if a == b && body.is_empty() && code::leaves_box(&state, &id) {
                // An empty last line in a callout or quote steps out below it.
                let action = actions::outdent(state.records, &state.env.ctx, &[&id]);
                run(&mut state, action, true, now);
            } else if a != b {
                enter_selection(&mut state, &id, a, b, now);
            } else {
                let action = actions::enter(
                    state.records,
                    &state.env.ctx,
                    &id,
                    b,
                    state.env.toggles_open.contains(&id),
                );
                run(&mut state, action, true, now);
            }
        }
        Key::Tab if !state.env.read_only && code::is_code(&state, &id) => {
            code::tab(&mut state, &id, &body, a, b, ev.mods.shift, now);
        }
        Key::Tab if !state.env.read_only => {
            let action = if ev.mods.shift {
                actions::outdent(state.records, &state.env.ctx, &[&id])
            } else {
                actions::indent(state.records, &state.env.ctx, &[&id])
            };
            run(&mut state, action, true, now);
        }
        Key::Backspace | Key::Delete if !state.env.read_only => {
            if a != b {
                let action =
                    actions::delete_range(state.records, &state.env.ctx, &id, a.min(b)..a.max(b));
                run(&mut state, action, false, now);
            } else if matches!(ev.key, Key::Backspace) && b == 0 && let Some(callout) = code::first_in_callout(&state, &id) {
                let action = actions::unwrap_container(state.records, &state.env.ctx, &callout);
                run(&mut state, action, true, now);
            } else if matches!(ev.key, Key::Backspace) && b == 0 {
                let prev = adjacent(&state, &id, false);
                let action = actions::backspace_at_start(
                    state.records,
                    &state.env.ctx,
                    &id,
                    prev.as_deref(),
                );
                run(&mut state, action, true, now);
            } else if matches!(ev.key, Key::Delete) && b == body.len() {
                if let Some(next) = adjacent(&state, &id, true) {
                    let action = actions::delete_forward(state.records, &state.env.ctx, &id, &next);
                    run(&mut state, action, true, now);
                }
            } else {
                let mut engine = rune_edit::TextEdit::new(body.clone());
                engine.anchor = a;
                engine.focus = b;
                engine.key_in(ev, None);
                let start = engine.focus.min(b);
                let end = if matches!(ev.key, Key::Backspace) {
                    b
                } else {
                    b + body.len() - engine.text.len()
                };
                if start < end {
                    let action =
                        actions::delete_range(state.records, &state.env.ctx, &id, start..end);
                    run(&mut state, action, false, now);
                }
            }
        }
        Key::Up | Key::Down => {
            let down = matches!(ev.key, Key::Down);
            if ev.mods.cmd {
                let ids = crate::render::visible_ids(
                    state.records,
                    state.editor.page_id(),
                    &state.env.toggles_open,
                );
                if let Some(target) = if down { ids.last() } else { ids.first() } {
                    let end = if down { text(&state, target).len() } else { 0 };
                    state.editor.selection = Some(Selection::caret(target.clone(), end));
                }
            } else {
                let layout = state.editor.layouts.borrow().get(&id).cloned();
                if let Some(current) = layout {
                    let flow = current.layout.view();
                    let affinity = rune::text::parley::Affinity::Downstream;
                    let display =
                        crate::render::display_offset(state.editor, state.records, &id, b);
                    let goal = state.editor.goal_x.unwrap_or_else(|| {
                        flow.caret(display, affinity, current.scale).x0 as f32 / current.scale
                    });
                    state.editor.goal_x = Some(goal);
                    let inside =
                        flow.move_line_strict(display, affinity, down, Some(goal * current.scale));
                    if let Some((offset, _, _)) = inside {
                        let offset =
                            crate::render::model_offset(state.editor, state.records, &id, offset);
                        state.editor.selection = Some(Selection::Text {
                            block: id,
                            anchor: if ev.mods.shift { a } else { offset },
                            focus: offset,
                        });
                    } else if let Some(next) = adjacent(&state, &id, down) {
                        let target = state.editor.layouts.borrow().get(&next).cloned();
                        let offset = target
                            .map(|entry| {
                                entry
                                    .layout
                                    .view()
                                    .edge_line_hit(goal * entry.scale, down)
                                    .0
                            })
                            .map(|offset| {
                                crate::render::model_offset(
                                    state.editor,
                                    state.records,
                                    &next,
                                    offset,
                                )
                            })
                            .unwrap_or(if down { 0 } else { text(&state, &next).len() });
                        let len = text(&state, &next).len();
                        let offset = offset.min(len);
                        state.editor.selection = Some(if ev.mods.shift {
                            extended(id, a, next, offset)
                        } else {
                            Selection::caret(next, offset)
                        });
                    }
                }
            }
        }
        Key::Left | Key::Right | Key::Home | Key::End => {
            let down = matches!(ev.key, Key::Right | Key::Down);
            let at_edge = (a == b || ev.mods.shift)
                && ((matches!(ev.key, Key::Left) && b == 0)
                    || (matches!(ev.key, Key::Right) && b == body.len()));
            if at_edge {
                if let Some(next) = adjacent(&state, &id, down) {
                    let end = if down { 0 } else { text(&state, &next).len() };
                    state.editor.selection = Some(if ev.mods.shift {
                        extended(id, a, next, end)
                    } else {
                        Selection::caret(next, end)
                    });
                }
            } else {
                let has_mentions = state
                    .records
                    .block(&id)
                    .and_then(|b| b.crdt().ok())
                    .is_some_and(|t| t.spans().iter().any(|s| s.mark.is_mention()));
                let mut engine = rune_edit::TextEdit::new(body);
                engine.anchor = a;
                engine.focus = b;
                let layout = state.editor.layouts.borrow().get(&id).cloned();
                engine.key_in(
                    ev,
                    if has_mentions {
                        None
                    } else {
                        layout.as_ref().map(|entry| entry.layout.view())
                    },
                );
                state.editor.selection = Some(Selection::Text {
                    block: id,
                    anchor: engine.anchor,
                    focus: engine.focus,
                });
            }
        }
        _ => return false,
    }
    if matches!(ev.key, Key::Backspace | Key::Delete) {
        update_slash(&mut state);
        crate::mention::update(&mut state);
    }
    true
}
pub(crate) fn commit_ime(mut state: EditorMut<'_>, value: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    if let Some(Selection::Text {
        block,
        anchor,
        focus,
    }) = state.editor.selection.clone()
    {
        insert(&mut state, &block, anchor, focus, value, now);
    }
}

/// Keeps the last inputs (key, modifiers, where the caret was) so a failing command can be
/// reported with what exactly was tried.
fn log_input(state: &mut EditorMut<'_>, ev: &KeyEvent) {
    let mods = ev.mods;
    let mut chord = String::new();
    if mods.cmd { chord.push_str("Cmd+"); }
    if mods.ctrl { chord.push_str("Ctrl+"); }
    if mods.alt { chord.push_str("Alt+"); }
    if mods.shift { chord.push_str("Shift+"); }
    chord.push_str(&format!("{:?}", ev.key));
    let place = match &state.editor.selection {
        Some(Selection::Text { block, anchor, focus }) => {
            let kind = state.records.block(block).map(|b| b.block_type().to_owned()).unwrap_or_default();
            format!("{kind} {block} @{anchor}..{focus}")
        }
        Some(other) => format!("{other:?}").chars().take(120).collect(),
        None => "no selection".into(),
    };
    let log = &mut state.editor.input_log;
    if log.len() >= 30 {
        log.pop_front();
    }
    log.push_back(format!("{chord}  [{place}]"));
    // The activity log: editing keys with where the caret was; typed characters stay out (the
    // saved change says "Edited text"), moving keys without the place so a run counts up.
    if matches!(ev.key, Key::Text(_)) {
        return;
    }
    let editing = matches!(ev.key, Key::Backspace | Key::Delete | Key::Enter | Key::Tab)
        || matches!(ev.key, Key::Command(c) if c != 'c');
    let place = if editing { caret_place(state) } else { String::new() };
    let what = format!("Pressed {}{place}", key_name(ev));
    state.editor.note_activity(what);
}

/// "Backspace", "⇧Tab", "⌘⇧Z".
fn key_name(ev: &KeyEvent) -> String {
    let mods = ev.mods;
    let mut name = String::new();
    for (held, symbol) in [(mods.ctrl, "⌃"), (mods.alt, "⌥"), (mods.shift, "⇧"), (mods.cmd, "⌘")] {
        if held {
            name.push_str(symbol);
        }
    }
    match &ev.key {
        Key::Command(c) => name.extend(c.to_uppercase()),
        other => name.push_str(&format!("{other:?}")),
    }
    name
}

/// " in paragraph block …ab12cd34 at 0 of 12" (or "with 3..8 of 12 selected"): where the caret
/// was, without the text.
pub(crate) fn caret_place(state: &EditorMut<'_>) -> String {
    match &state.editor.selection {
        Some(Selection::Text { block, anchor, focus }) => {
            let (kind, len) = state
                .records
                .block(block)
                .map(|b| (b.block_type().to_owned(), b.crdt().ok().map(|v| v.visible_text().chars().count()).unwrap_or(0)))
                .unwrap_or_default();
            let at = if anchor == focus {
                format!("at {anchor} of {len}")
            } else {
                format!("with {}..{} of {len} selected", anchor.min(focus), anchor.max(focus))
            };
            format!(" in {kind} block {} {at}", short_id(block))
        }
        Some(Selection::Blocks { .. }) => " with blocks selected".to_owned(),
        Some(_) => " with a selection".to_owned(),
        None => String::new(),
    }
}

/// The last 8 characters of an id, without dashes.
pub(crate) fn short_id(id: &str) -> String {
    let clean: String = id.chars().filter(|c| *c != '-').collect();
    format!("…{}", &clean[clean.len().saturating_sub(8)..])
}
