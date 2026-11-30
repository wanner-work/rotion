//! Annotation commands. Removal is deliberately disabled until its wire shape is captured.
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
    // Toggle-off is intentionally a no-op: removeAnnotation has no verified wire format.
    if let Some(text) = state.records.block(id).and_then(|b| b.crdt().ok()) {
        let mut spans: Vec<_> = text
            .spans()
            .into_iter()
            .filter(|s| s.mark == mark && s.range.end > range.start && s.range.start < range.end)
            .collect();
        spans.sort_by_key(|s| s.range.start);
        let mut covered = range.start;
        for span in spans {
            if span.range.start > covered {
                break;
            }
            covered = covered.max(span.range.end);
        }
        if covered >= range.end {
            return;
        }
    }
    let action = actions::annotate_selection(state.records, &state.env.ctx, id, range, &mark);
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
