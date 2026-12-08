//! Clipboard: copying keeps block types and pasting recreates them, like Notion.
//!
//! A copy writes markdown as the plain text, Notion-style HTML for other apps and, inside that
//! HTML, Rotion's own block tree (`payload`). A paste reads, in order: that block tree, other
//! HTML (Notion's own, web pages; `html`), then markdown (`markdown`). Into an empty block the
//! first pasted block takes over the block (its type, colour, checked state…); into text the
//! first block's text merges at the caret and the rest follow as blocks, the text after the
//! caret ending up after the last pasted block. One paste is one undo step.
use super::*;
use notion_model::actions::{PasteBlock, PastePosition};
use notion_model::{EditContext, Segment, Span};
use rune::{ClipboardContent, Tx};
use serde_json::Value;

mod html;
mod markdown;
mod payload;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn segments(block: notion_model::Block<'_>) -> Vec<Segment> {
    block
        .crdt()
        .map(|t| t.segments())
        .unwrap_or_else(|_| block.title_segments())
}

/// The part of `segments` between byte offsets `start..end`.
fn slice(segments: Vec<Segment>, start: usize, end: usize) -> Vec<Segment> {
    let mut at = 0;
    let mut out = Vec::new();
    for segment in segments {
        let next = at + segment.text.len();
        let lo = start.max(at).min(next) - at;
        let hi = end.max(at).min(next) - at;
        if lo < hi
            && let Some(text) = segment.text.get(lo..hi)
        {
            out.push(Segment { text: text.to_owned(), marks: segment.marks });
        }
        at = next;
    }
    out
}

fn spans(segments: &[Segment]) -> (String, Vec<Span>) {
    let mut text = String::new();
    let mut spans: Vec<Span> = Vec::new();
    for segment in segments {
        let start = text.len();
        text.push_str(&segment.text);
        for mark in &segment.marks {
            match spans.iter_mut().rev().find(|span| span.mark == *mark && span.range.end == start) {
                Some(span) => span.range.end = text.len(),
                None => spans.push(Span { range: start..text.len(), mark: mark.clone() }),
            }
        }
    }
    (text, spans)
}

/// Markdown and HTML for rich text, with mentions as their labels.
fn rich(
    records: &notion_model::RecordMap,
    labels: &rustc_hash::FxHashMap<String, String>,
    segments: &[Segment],
) -> (String, String) {
    let mut plain = String::new();
    let mut html = String::new();
    for part in segments {
        let label = part.marks.iter().find_map(|mark| match mark {
            Mark::Page { id, .. } => records
                .block(id)
                .map(|b| b.crdt().map(|t| t.visible_text()).unwrap_or_else(|_| b.title()))
                .or_else(|| labels.get(id).cloned()),
            Mark::User(id) => records
                .get("notion_user", id)
                .and_then(|u| u.value["name"].as_str())
                .map(str::to_owned)
                .or_else(|| labels.get(id).cloned()),
            Mark::Date(value) => value["start_date"].as_str().map(str::to_owned),
            _ => None,
        });
        let mut md = label.clone().unwrap_or_else(|| part.text.clone());
        let mut h = escape(label.as_deref().unwrap_or(&part.text)).replace('\n', "<br>");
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
    (plain, html)
}

fn length(records: &notion_model::RecordMap, id: &str) -> usize {
    records
        .block(id)
        .and_then(|b| b.crdt().ok())
        .map(|t| t.len())
        .unwrap_or(0)
}

fn selected_tree(records: &notion_model::RecordMap, ids: &[String]) -> Vec<String> {
    fn walk(
        records: &notion_model::RecordMap,
        id: &str,
        seen: &mut rustc_hash::FxHashSet<String>,
        out: &mut Vec<String>,
    ) {
        if !seen.insert(id.to_owned()) {
            return;
        }
        let Some(block) = records.block(id).filter(|block| block.alive()) else {
            return;
        };
        out.push(id.to_owned());
        if block.block_type() != "page" {
            for child in block.content_ids() {
                walk(records, child, seen, out);
            }
        }
    }
    let mut seen = rustc_hash::FxHashSet::default();
    let mut out = Vec::new();
    for id in ids {
        walk(records, id, &mut seen, &mut out);
    }
    out
}

/// A copied block with its markdown and HTML text.
struct Copied {
    block: PasteBlock,
    md: String,
    html: String,
    children: Vec<Copied>,
}

const FORMAT_KEYS: &[&str] = &["block_color", "page_icon", "toggleable", "code_wrap"];

fn export(
    records: &notion_model::RecordMap,
    labels: &rustc_hash::FxHashMap<String, String>,
    id: &str,
    range: std::ops::Range<usize>,
    keep_type: bool,
) -> Option<Copied> {
    let block = records.block(id)?;
    let segments = slice(segments(block), range.start, range.end);
    let (md, html) = rich(records, labels, &segments);
    let (text, spans) = spans(&segments);
    let kind = block.block_type();
    let mut pasted = PasteBlock { kind: "text".into(), text, spans, ..PasteBlock::default() };
    let (mut md, mut html) = (md, html);
    if keep_type && actions::pasteable_kind(kind) {
        pasted.kind = kind.to_owned();
        for key in ["checked", "language"] {
            if let Some(value) = block.properties().get(key) {
                pasted.properties.insert(key.into(), value.clone());
            }
        }
        if let Some(format) = block.format().as_object() {
            for key in FORMAT_KEYS {
                if let Some(value) = format.get(*key).filter(|v| !v.is_null()) {
                    pasted.format.insert((*key).into(), value.clone());
                }
            }
        }
    } else if keep_type && kind == "page" {
        // A subpage pastes as a link to it.
        let title = block.crdt().map(|t| t.visible_text()).unwrap_or_else(|_| block.title());
        pasted.text = "‣".into();
        pasted.spans = vec![Span {
            range: 0..pasted.text.len(),
            mark: Mark::Page { id: id.to_owned(), space_id: block.space_id().map(str::to_owned) },
        }];
        md = title.clone();
        html = escape(&title);
    } else if keep_type && pasted.text.is_empty() {
        let url = ["link", "source"]
            .iter()
            .find_map(|key| block.properties()[*key][0][0].as_str())
            .filter(|url| url.starts_with("http"));
        if let Some(url) = url {
            pasted.text = url.to_owned();
            pasted.spans = vec![Span { range: 0..url.len(), mark: Mark::Link(url.to_owned()) }];
            md = url.to_owned();
            html = format!("<a href=\"{0}\">{0}</a>", escape(url));
        }
    }
    Some(Copied { block: pasted, md, html, children: Vec::new() })
}

fn to_paste(copied: &Copied) -> PasteBlock {
    let mut block = copied.block.clone();
    block.children = copied.children.iter().map(to_paste).collect();
    block
}

fn markdown_lines(items: &[Copied], depth: usize, out: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    let mut number = 0;
    for item in items {
        let block = &item.block;
        number = if block.kind == "numbered_list" { number + 1 } else { 0 };
        let checked = block.properties.get("checked").and_then(|v| v[0][0].as_str()) == Some("Yes");
        let line = match block.kind.as_str() {
            "header" => format!("# {}", item.md),
            "sub_header" => format!("## {}", item.md),
            "sub_sub_header" => format!("### {}", item.md),
            "header_4" => format!("#### {}", item.md),
            "bulleted_list" | "toggle" => format!("- {}", item.md),
            "numbered_list" => format!("{number}. {}", item.md),
            "to_do" => format!("- [{}] {}", if checked { "x" } else { " " }, item.md),
            "quote" => format!("> {}", item.md),
            "divider" => "---".into(),
            "equation" => format!("$${}$$", block.text),
            "code" => {
                let language = block.properties.get("language").and_then(|v| v[0][0].as_str()).unwrap_or_default();
                format!("\x60\x60\x60{}\n{}\n\x60\x60\x60", language.to_ascii_lowercase(), block.text)
            }
            _ => item.md.clone(),
        };
        out.push(
            line.split('\n')
                .map(|line| format!("{indent}{line}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        markdown_lines(&item.children, depth + 1, out);
    }
}

fn html_blocks(items: &[Copied]) -> String {
    let mut out = String::new();
    let mut open: Option<&str> = None;
    for item in items {
        let block = &item.block;
        let list = match block.kind.as_str() {
            "bulleted_list" | "to_do" => Some("ul"),
            "numbered_list" => Some("ol"),
            _ => None,
        };
        if open != list {
            if let Some(tag) = open {
                out.push_str(&format!("</{tag}>"));
            }
            if let Some(tag) = list {
                out.push_str(&format!("<{tag}>"));
            }
            open = list;
        }
        let children = html_blocks(&item.children);
        let checked = block.properties.get("checked").and_then(|v| v[0][0].as_str()) == Some("Yes");
        let text = &item.html;
        out.push_str(&match block.kind.as_str() {
            "header" => format!("<h1>{text}</h1>{children}"),
            "sub_header" => format!("<h2>{text}</h2>{children}"),
            "sub_sub_header" => format!("<h3>{text}</h3>{children}"),
            "header_4" => format!("<h4>{text}</h4>{children}"),
            "bulleted_list" | "numbered_list" => format!("<li>{text}{children}</li>"),
            "to_do" => format!("<li>[{}] {text}{children}</li>", if checked { "x" } else { " " }),
            "quote" => format!("<blockquote>{text}{children}</blockquote>"),
            "callout" => {
                let icon = block.format.get("page_icon").and_then(Value::as_str).filter(|icon| !icon.starts_with("http") && !icon.starts_with('/'));
                format!("<aside>{}{text}{children}</aside>", icon.map(|icon| format!("{} ", escape(icon))).unwrap_or_default())
            }
            "toggle" => format!("<details><summary>{text}</summary>{children}</details>"),
            "divider" => "<hr>".into(),
            "equation" => format!("<p>$${}$$</p>", escape(&block.text)),
            "code" => {
                let language = block.properties.get("language").and_then(|v| v[0][0].as_str()).unwrap_or_default();
                format!(
                    "<pre><code class=\"language-{}\">{}</code></pre>",
                    escape(&language.to_ascii_lowercase().replace(' ', "-")),
                    escape(&block.text)
                )
            }
            _ => format!("<p>{text}</p>{children}"),
        });
    }
    if let Some(tag) = open {
        out.push_str(&format!("</{tag}>"));
    }
    out
}

pub(crate) fn copy_selection(state: EditorMut<'_>, tx: &mut Tx, cut: bool) -> bool {
    let Some(selection) = state.editor.selection.clone() else {
        return false;
    };
    // (block, range, keep the block's type)
    let (pieces, inline): (Vec<(String, std::ops::Range<usize>, bool)>, bool) = match &selection {
        Selection::Text { block, anchor, focus } if anchor != focus => {
            let range = (*anchor).min(*focus)..(*anchor).max(*focus);
            // The whole text of one block keeps its type, like Notion's `blockType`.
            let whole = range.start == 0 && range.end >= length(state.records, block);
            (vec![(block.clone(), range, whole)], true)
        }
        Selection::Blocks(blocks) => (
            selected_tree(state.records, blocks)
                .into_iter()
                .map(|id| {
                    let len = length(state.records, &id);
                    (id, 0..len, true)
                })
                .collect(),
            false,
        ),
        Selection::Cross { anchor_block, anchor, focus_block, focus } => {
            let ids = crate::render::visible_ids(
                state.records,
                state.editor.page_id(),
                &state.env.toggles_open,
            );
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
            (
                ids[start..=end]
                    .iter()
                    .enumerate()
                    .map(|(i, id)| {
                        let from = if i == 0 { lo } else { 0 };
                        let to = if start + i == end { hi } else { length(state.records, id) };
                        (id.clone(), from..to, true)
                    })
                    .collect(),
                false,
            )
        }
        _ => return false,
    };
    if !write(&state, pieces, inline, None, tx) {
        return false;
    }
    if cut && !state.env.read_only {
        let ev = rune::KeyEvent {
            key: rune::Key::Backspace,
            mods: rune::Mods::default(),
        };
        key(state, &ev, tx.clock());
        // The cut text goes at once, like typing (no fade or slide).
        tx.instant();
    }
    true
}

/// "Copy synced block": the clipboard carries a reference to the synced original (a paste
/// in Rotion creates a synced copy, as in Notion) and the block's content as text and HTML
/// for other apps. `container` is the original (`transclusion_container`).
pub(crate) fn copy_synced(state: EditorMut<'_>, container: &str, tx: &mut Tx) -> bool {
    let Some(original) = state.records.block(container) else {
        return false;
    };
    let reference = PasteBlock {
        kind: "transclusion_reference".into(),
        format: serde_json::json!({
            "transclusion_reference_pointer": {
                "id": container,
                "spaceId": original.space_id().unwrap_or_default(),
                "table": "block",
            }
        })
        .as_object()
        .cloned()
        .unwrap_or_default(),
        ..PasteBlock::default()
    };
    let children: Vec<String> = original.content_ids().map(str::to_owned).collect();
    let pieces = selected_tree(state.records, &children)
        .into_iter()
        .map(|id| {
            let len = length(state.records, &id);
            (id, 0..len, true)
        })
        .collect();
    write(&state, pieces, false, Some(vec![reference]), tx)
}

/// Put the copied pieces on the clipboard as markdown, HTML and Rotion's block payload
/// (`payload` replaces the blocks the payload carries).
fn write(
    state: &EditorMut<'_>,
    pieces: Vec<(String, std::ops::Range<usize>, bool)>,
    inline: bool,
    payload: Option<Vec<PasteBlock>>,
    tx: &mut Tx,
) -> bool {
    // Nest each block under the closest copied ancestor.
    let mut depths: rustc_hash::FxHashMap<String, usize> = rustc_hash::FxHashMap::default();
    let mut flat = Vec::new();
    for (id, range, keep_type) in pieces {
        let mut depth = 0;
        let mut parent = state.records.block(&id).and_then(|b| b.parent_id()).map(str::to_owned);
        while let Some(at) = parent {
            if let Some(d) = depths.get(&at) {
                depth = d + 1;
                break;
            }
            parent = state.records.block(&at).and_then(|b| b.parent_id()).filter(|p| *p != at).map(str::to_owned);
        }
        if let Some(copied) = export(state.records, &state.editor.mention_labels, &id, range, keep_type) {
            depths.insert(id, depth);
            flat.push((depth, copied));
        }
    }
    let tree = markdown::nest(flat, |copied| &mut copied.children);
    if tree.is_empty() && payload.is_none() {
        return false;
    }
    let (text, html) = if inline && !tree.is_empty() {
        (tree[0].md.clone(), format!("<p>{}</p>", tree[0].html))
    } else {
        let mut lines = Vec::new();
        markdown_lines(&tree, 0, &mut lines);
        (lines.join("\n"), html_blocks(&tree))
    };
    let blocks = payload.unwrap_or_else(|| tree.iter().map(to_paste).collect());
    let data = payload::encode(&payload::Payload { inline, blocks });
    let html = format!("<div {}=\"{data}\">{html}</div>", payload::ATTRIBUTE);
    tx.copy_rich(ClipboardContent::new(text).with_html(html));
    true
}

/// The blocks a paste carries: Rotion's own, from HTML, or from markdown/plain lines.
fn pasted_blocks(content: &ClipboardContent, value: &str, plain: bool) -> Vec<PasteBlock> {
    if !plain && let Some(html) = content.html() {
        if let Some(payload) = payload::find(html) {
            return payload.blocks;
        }
        let blocks = html::parse(html);
        let has_text = |b: &PasteBlock| !b.text.trim().is_empty() || b.kind == "divider" || !b.children.is_empty();
        if blocks.iter().any(has_text) {
            return blocks;
        }
    }
    if !value.contains('\n') {
        return vec![PasteBlock::new("text", value)];
    }
    markdown::parse(value, plain)
}

/// Pasted blocks as one line of plain text for the page title.
fn title_text(blocks: &[PasteBlock]) -> String {
    fn collect(blocks: &[PasteBlock], parts: &mut Vec<String>) {
        for block in blocks {
            let text = block.text.replace('‣', "");
            parts.extend(text.split('\n').map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned));
            collect(&block.children, parts);
        }
    }
    let mut parts = Vec::new();
    collect(blocks, &mut parts);
    parts.join(" ")
}

pub(crate) fn paste(mut state: EditorMut<'_>, content: &ClipboardContent, now: f64) {
    let plain = std::mem::take(&mut state.editor.paste_plain);
    if state.env.read_only || (content.text().is_empty() && content.html().is_none()) {
        return;
    }
    let Some(selection) = state.editor.selection.clone() else {
        return;
    };
    let value = content.text().replace("\r\n", "\n").replace('\r', "\n");
    match selection {
        Selection::Text { block, anchor, focus } => {
            let range = anchor.min(focus)..anchor.max(focus);
            if block == state.editor.page_id() {
                // The page title takes plain text only: no blocks, formatting, links or
                // mentions; the texts of copied blocks (and lines) are joined with spaces.
                let text = title_text(&pasted_blocks(content, &value, plain));
                if text.is_empty() && range.is_empty() {
                    return;
                }
                let action = actions::replace_text(state.records, &state.env.ctx, &block, range, &text);
                run(&mut state, action, false, now);
                return;
            }
            if !plain
                && !range.is_empty()
                && !value.contains(char::is_whitespace)
                && (value.starts_with("https://") || value.starts_with("http://"))
            {
                annotate(&mut state, &block, range, Mark::Link(value), now);
                return;
            }
            let kind = state.records.block(&block).map(|b| b.block_type().to_owned()).unwrap_or_default();
            if kind == "code" || kind == "equation" {
                // Code and equations take the text as it is.
                let action = actions::replace_text(state.records, &state.env.ctx, &block, range, &value);
                run(&mut state, action, value.contains('\n'), now);
                return;
            }
            let blocks = pasted_blocks(content, &value, plain);
            commit_paste(&mut state, now, |staged, context, stage| {
                paste_into_text(staged, context, stage, &block, range, blocks)
            });
        }
        Selection::Blocks(ids) => {
            // After the last selected block, like a paste below the selection.
            let order = crate::render::visible_ids(state.records, state.editor.page_id(), &state.env.toggles_open);
            let Some(last) = order.iter().rev().find(|id| ids.contains(id)).or(ids.last()).cloned() else {
                return;
            };
            let blocks = pasted_blocks(content, &value, plain);
            commit_paste(&mut state, now, |staged, context, stage| {
                let action = actions::insert_blocks(staged, context, PastePosition::After(&last), &blocks)?;
                stage(staged, action)
            });
        }
        cross @ Selection::Cross { .. } => {
            // Replace the selected text, then paste at the caret: one undo step.
            let before = state.editor.undo.len();
            replace_cross(&mut state, cross, "", now);
            if state.editor.undo.len() != before + 1 || !matches!(state.editor.selection, Some(Selection::Text { .. })) {
                return;
            }
            paste(
                EditorMut { editor: &mut *state.editor, records: &mut *state.records, env: state.env.clone() },
                content,
                now,
            );
            if state.editor.undo.len() == before + 2 {
                let pasted = state.editor.undo.pop().unwrap();
                let deleted = state.editor.undo.pop().unwrap();
                let mut ops = pasted.ops;
                ops.extend(deleted.ops);
                state.editor.undo.push(History {
                    ops,
                    before: deleted.before,
                    after: pasted.after,
                    time: now,
                    typing: false,
                });
            }
        }
    }
}

type Stage<'a> = dyn FnMut(&mut notion_model::RecordMap, Action) -> notion_model::Result<CaretHint> + 'a;

/// Stage actions on a copy of the records; on success apply them as one undo step.
fn commit_paste(
    state: &mut EditorMut<'_>,
    now: f64,
    build: impl FnOnce(&mut notion_model::RecordMap, &EditContext, &mut Stage<'_>) -> notion_model::Result<CaretHint>,
) {
    let mut staged = state.records.clone();
    let mut transactions = Vec::new();
    let mut inverse = Vec::new();
    let before = state.editor.selection.clone();
    let mut stage = |map: &mut notion_model::RecordMap, action: Action| {
        let caret = action.caret.clone();
        stage_action(map, action, &mut transactions, &mut inverse)?;
        Ok(caret)
    };
    let result = build(&mut staged, &state.env.ctx, &mut stage);
    match result {
        Ok(caret) => {
            *state.records = staged;
            state.editor.invalidate_structure();
            let after = match caret {
                CaretHint::Text { block_id, offset } => Some(Selection::caret(block_id, offset)),
                _ => before.clone(),
            };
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
        Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}

fn paste_into_text(
    staged: &mut notion_model::RecordMap,
    context: &EditContext,
    stage: &mut Stage<'_>,
    target: &str,
    range: std::ops::Range<usize>,
    mut blocks: Vec<PasteBlock>,
) -> notion_model::Result<CaretHint> {
    if blocks.is_empty() {
        return Err(notion_model::ModelError::Unavailable("nothing to paste"));
    }
    let current = staged
        .block(target)
        .ok_or(notion_model::ModelError::Unavailable("missing block"))?;
    let kind = current.block_type().to_owned();
    let len = current.crdt()?.len();
    let empty = len == 0 || (range.start == 0 && range.end >= len);
    if blocks.iter().any(|b| b.kind == "transclusion_reference") {
        // A synced copy goes in as its own block: above an empty line (the caret stays in
        // it), else below the line.
        let position = if len == 0 { PastePosition::Before(target) } else { PastePosition::After(target) };
        let action = actions::insert_blocks(staged, context, position, &blocks)?;
        return stage(staged, action);
    }
    let first = &blocks[0];
    let simple = blocks.len() == 1 && first.children.is_empty() && first.kind != "divider";
    if simple && (!empty || first.kind == "text") {
        // One block's text into text merges at the caret (with its formatting), like Notion;
        // only an empty line takes over the copied block's type.
        let first = blocks.remove(0);
        if first.text.is_empty() && range.is_empty() {
            return Err(notion_model::ModelError::Unavailable("nothing to paste"));
        }
        let action = actions::replace_rich_text(staged, context, target, range.clone(), &first.text, &first.spans)?;
        return stage(staged, action);
    }
    if empty {
        // The first block takes over the empty line; plain text keeps the line's own type.
        let mut first = blocks.remove(0);
        if first.kind == "text" && actions::pasteable_kind(&kind) && kind != "code" {
            first.kind = kind.clone();
        }
        if len > 0 {
            let action = actions::delete_range(staged, context, target, 0..len)?;
            stage(staged, action)?;
        }
        let action = actions::fill_block(staged, context, target, &first)?;
        let mut caret = stage(staged, action)?;
        if !blocks.is_empty() {
            let action = actions::insert_blocks(staged, context, PastePosition::After(target), &blocks)?;
            caret = stage(staged, action)?;
        }
        return Ok(caret);
    }
    // Into text: the first block's text merges at the caret, the others follow as blocks and
    // the text after the caret moves to the end of the last one.
    let tail: Vec<Segment> = slice(segments(current), range.end, len);
    let (tail_text, tail_spans) = spans(&tail);
    let mut first = blocks.remove(0);
    if first.kind == "divider" {
        blocks.insert(0, first);
        first = PasteBlock::new("text", "");
    }
    let mut rest = std::mem::take(&mut first.children);
    rest.extend(blocks);
    if !tail_text.is_empty() {
        match rest.last_mut().filter(|last| !matches!(last.kind.as_str(), "divider" | "code" | "equation")) {
            Some(last) => {
                let at = last.text.len();
                last.text.push_str(&tail_text);
                last.spans.extend(tail_spans.into_iter().map(|span| Span {
                    range: span.range.start + at..span.range.end + at,
                    mark: span.mark,
                }));
            }
            None => {
                let mut block = PasteBlock::new("text", tail_text.clone());
                block.spans = tail_spans;
                rest.push(block);
            }
        }
    }
    let mut caret = CaretHint::Keep;
    if range.start != len || !first.text.is_empty() {
        let action = actions::replace_rich_text(staged, context, target, range.start..len, &first.text, &first.spans)?;
        caret = stage(staged, action)?;
    }
    if !rest.is_empty() {
        let action = actions::insert_blocks(staged, context, PastePosition::After(target), &rest)?;
        caret = stage(staged, action)?;
        if !tail_text.is_empty() {
            // The caret sits before the moved tail.
            if let CaretHint::Text { block_id, offset } = &caret {
                caret = CaretHint::text(block_id.clone(), offset.saturating_sub(tail_text.len()));
            }
        }
    }
    Ok(caret)
}