//! Annotation commands: toggle on/off with Notion's captured add/removeAnnotation ops.
use super::*;
use std::ops::Range;

#[derive(Clone, Debug)]
pub(crate) struct LinkPrompt {
    pub block: String,
    pub range: Range<usize>,
    pub edit: rune_edit::TextEdit,
}

pub(crate) fn annotate(
    state: &mut EditorMut<'_>,
    id: &str,
    range: Range<usize>,
    mark: Mark,
    now: f64,
) {
    if state.env.read_only || range.is_empty() {
        return;
    }
    // Notion semantics (captures J1–J5): fully marked selection -> removeAnnotation,
    // unmarked or mixed -> addAnnotation over the whole selection. Links always (re)apply.
    let action = if matches!(mark, Mark::Link(_)) {
        actions::annotate_selection(state.records, &state.env.ctx, id, range, &mark)
    } else {
        actions::toggle_annotation(state.records, &state.env.ctx, id, range, &mark)
    };
    run(state, action, true, now);
}

/// Clear any background colour over `range` ("Default background" in Notion's
/// colour menu): a `removeAnnotation` on the `hb` layer, whatever colour it had.
pub(crate) fn clear_background(state: &mut EditorMut<'_>, id: &str, range: Range<usize>, now: f64) {
    if state.env.read_only || range.is_empty() {
        return;
    }
    let mark = Mark::Color("default_background".into());
    let action = actions::remove_annotation(state.records, &state.env.ctx, id, range, &mark);
    run(state, action, true, now);
}

pub(crate) fn open_link(state: &mut EditorMut<'_>, block: &str, range: Range<usize>) {
    if state.env.read_only {
        return;
    }
    state.editor.link_prompt = Some(LinkPrompt {
        block: block.to_owned(),
        range,
        edit: rune_edit::TextEdit::new(""),
    });
    state.editor.toolbar_color = false;
}
pub(crate) fn commit_link(mut state: EditorMut<'_>, now: f64) {
    let Some(prompt) = state.editor.link_prompt.take() else {
        return;
    };
    let url = prompt.edit.text.trim().to_owned();
    if !url.is_empty() {
        if prompt.range.is_empty() {
            let action = actions::type_text(
                state.records,
                &state.env.ctx,
                &prompt.block,
                prompt.range.start,
                &url,
            );
            if !run(&mut state, action, false, now) {
                return;
            }
            let range = prompt.range.start..prompt.range.start + url.len();
            annotate(&mut state, &prompt.block, range, Mark::Link(url), now);
            return;
        }
        annotate(
            &mut state,
            &prompt.block,
            prompt.range,
            Mark::Link(url),
            now,
        );
    }
}
