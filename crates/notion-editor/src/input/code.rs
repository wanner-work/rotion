//! Code-block keys (Tab indents, Enter keeps the indentation) and the callout/quote
//! container rules for Enter and Backspace.
use super::*;

/// Spaces one Tab indents a code line by (Notion uses two).
const INDENT: &str = "  ";

pub(super) fn line_start(body: &str, at: usize) -> usize {
    body[..at.min(body.len())].rfind('\n').map_or(0, |i| i + 1)
}

pub(super) fn is_code(state: &EditorMut<'_>, id: &str) -> bool {
    state.records.block(id).is_some_and(|b| b.block_type() == "code")
}

/// Tab inserts two spaces at a caret; with a selection (or Shift) every touched line is
/// indented or outdented and stays selected.
pub(super) fn tab(state: &mut EditorMut<'_>, id: &str, body: &str, a: usize, b: usize, outdent: bool, now: f64) {
    let (lo, hi) = (a.min(b), a.max(b));
    if lo == hi && !outdent {
        insert(state, id, lo, hi, INDENT, now);
        return;
    }
    let start = line_start(body, lo);
    let end = body[hi..].find('\n').map_or(body.len(), |i| hi + i);
    let mut out = String::new();
    let (mut shift_first, mut shift_total) = (0isize, 0isize);
    for (index, line) in body[start..end].split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let delta = if outdent {
            let removed = if line.starts_with('\t') { 1 } else { line.chars().take(INDENT.len()).take_while(|c| *c == ' ').count() };
            out.push_str(&line[removed..]);
            -(removed as isize)
        } else {
            out.push_str(INDENT);
            out.push_str(line);
            INDENT.len() as isize
        };
        if index == 0 {
            shift_first = delta;
        }
        shift_total += delta;
    }
    if out == body[start..end] {
        return;
    }
    let action = actions::replace_text(state.records, &state.env.ctx, id, start..end, &out);
    if run(state, action, false, now) {
        let clamp = |at: usize, delta: isize| (at as isize + delta).max(start as isize) as usize;
        let (na, nb) = if lo == hi {
            let at = clamp(lo, shift_first);
            (at, at)
        } else {
            (clamp(lo, shift_first), clamp(hi, shift_total))
        };
        let (anchor, focus) = if a <= b { (na, nb) } else { (nb, na) };
        state.editor.selection = Some(Selection::Text { block: id.to_owned(), anchor, focus });
    }
}

fn parent<'a>(state: &'a EditorMut<'_>, id: &'a str) -> Option<notion_model::Block<'a>> {
    let block = state.records.block(id)?;
    if block.parent_table().is_some_and(|t| t != "block") {
        return None;
    }
    state.records.block(block.parent_id()?)
}

/// The callout (v2: the text lives in its children) whose first child is `id`.
pub(super) fn first_in_callout(state: &EditorMut<'_>, id: &str) -> Option<String> {
    let parent = parent(state, id)?;
    (parent.block_type() == "callout"
        && parent.format()["callout_version"].as_u64() == Some(2)
        && parent.content_ids().next() == Some(id))
    .then(|| parent.id.to_owned())
}

/// Whether Enter on this (empty) block should move it out of its callout or quote:
/// it is a plain text line, the last child, and not the container's only line.
pub(super) fn leaves_box(state: &EditorMut<'_>, id: &str) -> bool {
    let Some(block) = state.records.block(id) else { return false };
    let Some(parent) = parent(state, id) else { return false };
    let ids: Vec<&str> = parent.content_ids().collect();
    block.block_type() == "text"
        && block.content_ids().next().is_none()
        && matches!(parent.block_type(), "callout" | "quote")
        && ids.last() == Some(&id)
        && (ids.len() > 1 || parent.format()["callout_version"].as_u64() != Some(2))
        && parent.parent_id().is_some()
}

/// Pick a code block's language from its header menu.
pub(crate) fn set_code_language(mut state: EditorMut<'_>, id: &str, language: &str, now: f64) {
    state.editor.code_menu = None;
    let action = actions::set_code_language(state.records, &state.env.ctx, id, language);
    run(&mut state, action, true, now);
}

/// "Empty toggle. Click or drop blocks inside.": add the first child and put the caret in it.
pub(crate) fn add_first_child(mut state: EditorMut<'_>, id: &str, now: f64) {
    let len = text(&state, id).len();
    let action = actions::enter(state.records, &state.env.ctx, id, len, true);
    run(&mut state, action, true, now);
}
