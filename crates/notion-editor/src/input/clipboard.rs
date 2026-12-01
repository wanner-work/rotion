//! Clipboard export and staged multiline paste.
use super::*;
use rune::{ClipboardContent, Tx};

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn rich_range(
    records: &notion_model::RecordMap,
    labels: &rustc_hash::FxHashMap<String, String>,
    id: &str,
    start: usize,
    end: usize,
) -> (String, String) {
    let Some(block) = records.block(id) else {
        return (String::new(), String::new());
    };
    let parts = block
        .crdt()
        .map(|t| t.segments())
        .unwrap_or_else(|_| block.title_segments());
    let mut at = 0;
    let mut plain = String::new();
    let mut html = String::new();
    for part in parts {
        let next = at + part.text.len();
        let lo = start.max(at).min(next) - at;
        let hi = end.max(at).min(next) - at;
        if lo < hi {
            if let Some(piece) = part.text.get(lo..hi) {
                let label = if lo == 0 && hi == part.text.len() {
                    part.marks.iter().find_map(|mark| match mark {
                        Mark::Page { id, .. } => records
                            .block(id)
                            .map(|b| {
                                b.crdt()
                                    .map(|t| t.visible_text())
                                    .unwrap_or_else(|_| b.title())
                            })
                            .or_else(|| labels.get(id).cloned()),
                        Mark::User(id) => records
                            .get("notion_user", id)
                            .and_then(|u| u.value["name"].as_str())
                            .map(str::to_owned)
                            .or_else(|| labels.get(id).cloned()),
                        Mark::Date(value) => value["start_date"].as_str().map(str::to_owned),
                        _ => None,
                    })
                } else {
                    None
                };
                let mut md = label.clone().unwrap_or_else(|| piece.to_owned());
                let mut h = escape(label.as_deref().unwrap_or(piece));
                for mark in part.marks.iter().rev() {
                    match mark {
                        Mark::Bold => {
                            md = format!("**{md}**");
                            h = format!("<strong>{h}</strong>");
                        }
                        Mark::Italic => {
                            md = format!("*{md}*");
                            h = format!("<em>{h}</em>");
                        }
                        Mark::Underline => h = format!("<u>{h}</u>"),
                        Mark::Strikethrough => {
                            md = format!("~{md}~");
                            h = format!("<s>{h}</s>");
                        }
                        Mark::Code => {
                            md = format!("\x60{md}\x60");
                            h = format!("<code>{h}</code>");
                        }
                        Mark::Link(url) => {
                            md = format!("[{md}]({url})");
                            h = format!("<a href=\"{}\">{h}</a>", escape(url));
                        }
                        _ => {}
                    }
                }
                plain.push_str(&md);
                html.push_str(&h);
            }
        }
        at = next;
    }
    (plain, html)
}
fn length(records: &notion_model::RecordMap, id: &str) -> usize {
    records
        .block(id)
        .and_then(|b| b.crdt().ok())
        .map(|t| t.len())
        .unwrap_or(0)
}
fn block_prefix(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "header" => ("# ", "h1"),
        "sub_header" => ("## ", "h2"),
        "sub_sub_header" => ("### ", "h3"),
        "header_4" => ("#### ", "h4"),
        "bulleted_list" => ("- ", "p"),
        "numbered_list" => ("1. ", "p"),
        "to_do" => ("- [ ] ", "p"),
        "quote" => ("> ", "blockquote"),
        "code" => ("", "pre"),
        _ => ("", "p"),
    }
}
fn selected_tree(records: &notion_model::RecordMap, ids: &[String]) -> Vec<(String, usize)> {
    fn walk(
        records: &notion_model::RecordMap,
        id: &str,
        seen: &mut rustc_hash::FxHashSet<String>,
        out: &mut Vec<(String, usize)>,
        depth: usize,
    ) {
        if !seen.insert(id.to_owned()) {
            return;
        }
        let Some(block) = records.block(id).filter(|block| block.alive()) else {
            return;
        };
        out.push((id.to_owned(), depth));
        if block.block_type() != "page" {
            for child in block.content_ids() {
                walk(records, child, seen, out, depth + 1);
            }
        }
    }
    let mut seen = rustc_hash::FxHashSet::default();
    let mut out = Vec::new();
    for id in ids {
        walk(records, id, &mut seen, &mut out, 0);
    }
    out
}
pub(crate) fn copy_selection(state: EditorMut<'_>, tx: &mut Tx, cut: bool) -> bool {
    let Some(selection) = state.editor.selection.clone() else {
        return false;
    };
    let ids = crate::render::visible_ids(
        state.records,
        state.editor.page_id(),
        &state.env.toggles_open,
    );
    let pieces: Vec<(String, usize, usize, bool, usize)> = match &selection {
        Selection::Text {
            block,
            anchor,
            focus,
        } if anchor != focus => vec![(
            block.clone(),
            (*anchor).min(*focus),
            (*anchor).max(*focus),
            false,
            0,
        )],
        Selection::Blocks(blocks) => selected_tree(state.records, blocks)
            .iter()
            .map(|(id, depth)| (id.clone(), 0, length(state.records, id), true, *depth))
            .collect(),
        Selection::Cross {
            anchor_block,
            anchor,
            focus_block,
            focus,
        } => {
            let Some(a) = ids.iter().position(|id| id == anchor_block) else {
                return false;
            };
            let Some(b) = ids.iter().position(|id| id == focus_block) else {
                return false;
            };
            let (start, end, lo, hi) = if a <= b {
                (a, b, *anchor, *focus)
            } else {
                (b, a, *focus, *anchor)
            };
            ids[start..=end]
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    (
                        id.clone(),
                        if i == 0 { lo } else { 0 },
                        if start + i == end {
                            hi
                        } else {
                            length(state.records, id)
                        },
                        false,
                        0,
                    )
                })
                .collect()
        }
        _ => return false,
    };
    let mut markdown = Vec::new();
    let mut html = Vec::new();
    for (id, start, end, whole, depth) in pieces {
        let (mut md, mut h) =
            rich_range(state.records, &state.editor.mention_labels, &id, start, end);
        if whole {
            let kind = state
                .records
                .block(&id)
                .map(|b| b.block_type())
                .unwrap_or("text");
            let (prefix, tag) = block_prefix(kind);
            md = format!("{}{prefix}{md}", "  ".repeat(depth));
            h = format!("<{tag}>{h}</{tag}>");
        } else {
            h = format!("<p>{h}</p>");
        }
        markdown.push(md);
        html.push(h);
    }
    tx.copy_rich(ClipboardContent::new(markdown.join("\n")).with_html(html.join("")));
    if cut && !state.env.read_only {
        let ev = rune::KeyEvent {
            key: rune::Key::Backspace,
            mods: rune::Mods::default(),
        };
        key(state, &ev, tx.clock());
    }
    true
}
fn parse_line(line: &str, plain: bool) -> (&'static str, &str) {
    if plain {
        return ("text", line);
    }
    for (prefix, kind) in [
        ("### ", "sub_sub_header"),
        ("## ", "sub_header"),
        ("# ", "header"),
        ("- [ ] ", "to_do"),
        ("- ", "bulleted_list"),
        ("* ", "bulleted_list"),
        ("1. ", "numbered_list"),
        ("> ", "quote"),
    ] {
        if let Some(value) = line.strip_prefix(prefix) {
            return (kind, value);
        }
    }
    ("text", line)
}
fn parse_lines(value: &str, plain: bool) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let mut code: Option<Vec<&str>> = None;
    for line in value.split('\n') {
        if !plain && line.starts_with("```") {
            if let Some(lines) = code.take() {
                out.push(("code", lines.join("\n")));
            } else {
                code = Some(Vec::new());
            }
        } else if let Some(lines) = code.as_mut() {
            lines.push(line);
        } else {
            let (kind, text) = parse_line(line, plain);
            out.push((kind, text.to_owned()));
        }
    }
    if let Some(lines) = code {
        out.push(("code", lines.join("\n")));
    }
    if out.is_empty() {
        out.push(("text", String::new()));
    }
    out
}
pub(crate) fn paste(mut state: EditorMut<'_>, content: &ClipboardContent, now: f64) {
    let plain = std::mem::take(&mut state.editor.paste_plain);
    if state.env.read_only || content.text().is_empty() {
        return;
    }
    let Some(selection) = state.editor.selection.clone() else {
        return;
    };
    let Selection::Text {
        block,
        anchor,
        focus,
    } = selection
    else {
        state
            .editor
            .effects
            .push(EditorEffect::Toast("Paste into a single text block".into()));
        return;
    };
    let range = anchor.min(focus)..anchor.max(focus);
    let value = content.text().replace("\r\n", "\n").replace('\r', "\n");
    if !plain
        && !range.is_empty()
        && !value.contains(char::is_whitespace)
        && (value.starts_with("https://") || value.starts_with("http://"))
    {
        annotate(&mut state, &block, range, Mark::Link(value), now);
        return;
    }
    if !value.contains('\n') {
        let action = actions::replace_text(state.records, &state.env.ctx, &block, range, &value);
        run(&mut state, action, false, now);
        return;
    }
    let mut staged = state.records.clone();
    let mut transactions = Vec::new();
    let mut inverse = Vec::new();
    let before = state.editor.selection.clone();
    let context = &state.env.ctx;
    let result: notion_model::Result<Selection> = (|| {
        let mut id = block.clone();
        let mut offset = range.start;
        let is_empty = staged
            .block(&id)
            .and_then(|b| b.crdt().ok())
            .is_some_and(|t| t.is_empty());
        let mut lines = parse_lines(&value, plain).into_iter();
        let (kind, first) = lines.next().unwrap();
        if !first.is_empty() || !range.is_empty() {
            let action = actions::replace_text(&staged, context, &id, range.clone(), &first)?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
            offset += first.len();
        }
        if is_empty && kind != "text" {
            let action = actions::turn_into(&staged, context, &id, kind)?;
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
        }
        for (kind, value) in lines {
            let is_code = staged.block(&id).is_some_and(|b| b.block_type() == "code");
            let action = if is_code {
                if staged
                    .block(&id)
                    .and_then(|b| b.crdt().ok())
                    .is_some_and(|t| t.len() != offset)
                {
                    return Err(notion_model::ModelError::Unavailable(
                        "cannot split existing code while pasting",
                    ));
                }
                crate::gutter::insert_after_action(&staged, context, &id)?.0
            } else {
                actions::enter(&staged, context, &id, offset, false)?
            };
            let (new_id, new_offset) = match &action.caret {
                CaretHint::Text { block_id, offset } => (block_id.clone(), *offset),
                _ => {
                    return Err(notion_model::ModelError::Unavailable(
                        "cannot split pasted block",
                    ));
                }
            };
            if new_id == id {
                return Err(notion_model::ModelError::Unavailable(
                    "multiline paste into code block",
                ));
            }
            stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
            id = new_id;
            offset = new_offset;
            if staged
                .block(&id)
                .is_some_and(|block| block.block_type() != kind)
            {
                let action = actions::turn_into(&staged, context, &id, kind)?;
                stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
            }
            if !value.is_empty() {
                let action = actions::type_text(&staged, context, &id, offset, &value)?;
                stage_action(&mut staged, action, &mut transactions, &mut inverse)?;
                offset += value.len();
            }
        }
        Ok(Selection::caret(id, offset))
    })();
    match result {
        Ok(selection) => {
            *state.records = staged;
            state.editor.invalidate_structure();
            let after = Some(selection);
            state.editor.undo.push(History {
                ops: inverse,
                before,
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
