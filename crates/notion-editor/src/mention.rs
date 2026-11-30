//! Mention search state and insertion. The host supplies asynchronous remote hits.
use crate::{EditorEffect, EditorMut, MentionKind, MentionResult, input::Selection};
use notion_model::{Mark, actions};

#[derive(Clone, Debug)]
pub(crate) struct MentionMenu {
    pub block: String,
    pub start: usize,
    pub end: usize,
    pub query: String,
    pub req: u64,
    pub results: Vec<MentionResult>,
    pub selected: usize,
    pub pages_only: bool,
}
pub(crate) fn update(state: &mut EditorMut<'_>) {
    let Some(Selection::Text {
        block,
        anchor,
        focus,
    }) = state.editor.selection.clone()
    else {
        state.editor.mention = None;
        return;
    };
    if anchor != focus {
        state.editor.mention = None;
        return;
    }
    let body = state
        .records
        .block(&block)
        .and_then(|b| b.crdt().ok())
        .map(|t| t.visible_text())
        .unwrap_or_default();
    let Some(prefix) = body.get(..focus) else {
        state.editor.mention = None;
        return;
    };
    let at = prefix.rfind('@').map(|i| (i, 1, false));
    let brackets = prefix.rfind("[[").map(|i| (i, 2, true));
    let Some((start, length, pages_only)) =
        [at, brackets].into_iter().flatten().max_by_key(|x| x.0)
    else {
        state.editor.mention = None;
        return;
    };
    if start > 0
        && !prefix[..start]
            .chars()
            .last()
            .is_some_and(|c| c.is_whitespace() || "([{".contains(c))
    {
        state.editor.mention = None;
        return;
    }
    let query = &prefix[start + length..];
    if query.contains('\n') || query.contains(']') || query.len() > 100 {
        state.editor.mention = None;
        return;
    }
    if state
        .editor
        .mention
        .as_ref()
        .is_some_and(|m| m.block == block && m.start == start && m.end == focus && m.query == query)
    {
        return;
    }
    let q = query.to_lowercase();
    let mut results = Vec::new();
    for (id, record) in state.records.table("block") {
        if id == state.editor.page_id()
            || record.value["type"].as_str() != Some("page")
            || record.value["alive"].as_bool() == Some(false)
        {
            continue;
        }
        if let Some(page) = state.records.block(id) {
            let title = page
                .crdt()
                .map(|t| t.visible_text())
                .unwrap_or_else(|_| page.title());
            if title.to_lowercase().contains(&q) {
                results.push(MentionResult {
                    kind: MentionKind::Page,
                    id: id.to_owned(),
                    title,
                    icon: page.icon().map(str::to_owned),
                });
            }
        }
    }
    results.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    if !pages_only {
        for (id, user) in state.records.table("notion_user") {
            if let Some(name) = user.value["name"]
                .as_str()
                .filter(|name| name.to_lowercase().contains(&q))
            {
                results.push(MentionResult {
                    kind: MentionKind::User,
                    id: id.to_owned(),
                    title: name.to_owned(),
                    icon: None,
                });
            }
        }
        let today = time::OffsetDateTime::now_local()
            .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
            .date();
        for (label, day) in [
            ("Today", today),
            ("Tomorrow", today + time::Duration::days(1)),
        ] {
            if label.to_lowercase().contains(&q) || day.to_string().contains(&q) {
                results.push(MentionResult {
                    kind: MentionKind::Date,
                    id: day.to_string(),
                    title: label.into(),
                    icon: None,
                });
            }
        }
    }
    state.editor.mention_seq += 1;
    let req = state.editor.mention_seq;
    state.editor.effects.push(EditorEffect::SearchMentions {
        req,
        query: query.to_owned(),
    });
    state.editor.mention = Some(MentionMenu {
        block,
        start,
        end: focus,
        query: query.to_owned(),
        req,
        results,
        selected: 0,
        pages_only,
    });
}
pub(crate) fn accept(mut state: EditorMut<'_>, index: usize, now: f64) {
    let Some(menu) = state.editor.mention.take() else {
        return;
    };
    let Some(item) = menu.results.get(index) else {
        return;
    };
    state
        .editor
        .mention_labels
        .insert(item.id.clone(), item.title.clone());
    let mark = match item.kind {
        MentionKind::Page => Mark::Page {
            id: item.id.clone(),
            space_id: Some(state.env.ctx.space_id.clone()),
        },
        MentionKind::User => Mark::User(item.id.clone()),
        MentionKind::Date => Mark::Date(serde_json::json!({"type":"date","start_date":item.id})),
    };
    match actions::insert_mention(
        state.records,
        &state.env.ctx,
        &menu.block,
        menu.start..menu.end,
        &mark,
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
