//! HTML on the clipboard (Notion's, a web page's, another editor's) → blocks.
//!
//! A forgiving tokenizer builds a small tree; block elements map to Notion block types
//! (`h1`-`h4`, `ul`/`ol`/`li` with `[ ]`/`[x]` or checkbox to-dos, `blockquote`, `aside`,
//! `details`, `pre`, `hr`, tables as one text line per row) and inline markup to marks.
use notion_model::actions::PasteBlock;
use notion_model::{Mark, Span};
use serde_json::json;

use super::markdown;

enum Node {
    Element { name: String, attributes: Vec<(String, String)>, children: Vec<Node> },
    Text(String),
}

impl Node {
    fn attribute(&self, key: &str) -> Option<&str> {
        match self {
            Node::Element { attributes, .. } => {
                attributes.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
            }
            Node::Text(_) => None,
        }
    }
}

const VOID: &[&str] = &[
    "br", "hr", "img", "input", "meta", "link", "col", "area", "base", "wbr", "source", "embed",
];
const SKIP: &[&str] = &["style", "script", "title", "head", "template", "svg", "math", "noscript"];
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
    "kbd", "label", "mark", "q", "s", "samp", "small", "span", "strike", "strong", "sub", "sup",
    "time", "tt", "u", "var",
];

pub(super) fn parse(html: &str) -> Vec<PasteBlock> {
    let tree = tree(html);
    let mut out = Vec::new();
    blocks(&tree, &mut out);
    out
}

/// An open element: (name, attributes, children).
type Open = (String, Vec<(String, String)>, Vec<Node>);

fn tree(html: &str) -> Vec<Node> {
    // Index 0 is the root.
    let mut stack: Vec<Open> = vec![(String::new(), Vec::new(), Vec::new())];
    fn close(stack: &mut Vec<Open>) {
        if stack.len() > 1 {
            let (name, attributes, children) = stack.pop().unwrap();
            stack.last_mut().unwrap().2.push(Node::Element { name, attributes, children });
        }
    }
    let mut i = 0;
    while i < html.len() {
        let Some(lt) = html[i..].find('<').map(|n| i + n) else {
            stack.last_mut().unwrap().2.push(Node::Text(decode(&html[i..])));
            break;
        };
        if lt > i {
            stack.last_mut().unwrap().2.push(Node::Text(decode(&html[i..lt])));
        }
        let rest = &html[lt..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(html.len(), |end| lt + end + 3);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            i = rest.find('>').map_or(html.len(), |end| lt + end + 1);
            continue;
        }
        let closing = rest.starts_with("</");
        let body = &rest[if closing { 2 } else { 1 }..];
        let name_len = body
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':'))
            .unwrap_or(body.len());
        if name_len == 0 {
            stack.last_mut().unwrap().2.push(Node::Text("<".into()));
            i = lt + 1;
            continue;
        }
        let name = body[..name_len].to_ascii_lowercase();
        let (attributes, self_closed, len) = attributes(&body[name_len..]);
        i = lt + (if closing { 2 } else { 1 }) + name_len + len;
        if closing {
            if let Some(at) = stack.iter().rposition(|(open, ..)| *open == name).filter(|at| *at > 0) {
                while stack.len() > at {
                    close(&mut stack);
                }
            }
            continue;
        }
        if SKIP.contains(&name.as_str()) && !self_closed {
            let end = format!("</{name}");
            i = html[i..].to_ascii_lowercase().find(&end).map_or(html.len(), |at| {
                let at = i + at;
                html[at..].find('>').map_or(html.len(), |gt| at + gt + 1)
            });
            continue;
        }
        // Implied ends: a new <li> closes the open one in the same list, a new <p> an open <p>.
        if name == "li" {
            let list = stack.iter().rposition(|(open, ..)| open == "ul" || open == "ol");
            if let Some(at) = stack.iter().rposition(|(open, ..)| open == "li").filter(|at| list.is_none_or(|list| *at > list)) {
                while stack.len() > at {
                    close(&mut stack);
                }
            }
        } else if name == "p" && stack.last().is_some_and(|(open, ..)| open == "p") {
            close(&mut stack);
        }
        if self_closed || VOID.contains(&name.as_str()) {
            stack.last_mut().unwrap().2.push(Node::Element { name, attributes, children: Vec::new() });
        } else {
            stack.push((name, attributes, Vec::new()));
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.pop().map(|(_, _, children)| children).unwrap_or_default()
}

/// Attributes after a tag name: (attributes, self-closing, bytes through `>`).
fn attributes(s: &str) -> (Vec<(String, String)>, bool, usize) {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut closed = false;
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            closed = b[i] == b'/';
            i += 1;
        }
        match b.get(i) {
            None => return (out, closed, i),
            Some(b'>') => return (out, closed, i + 1),
            _ => closed = false,
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'/' | b'>' | b'=') {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            match b.get(i) {
                Some(&q) if q == b'"' || q == b'\'' => {
                    let end = s[i + 1..].find(q as char).map_or(s.len(), |end| i + 1 + end);
                    value = decode(&s[i + 1..end]);
                    i = (end + 1).min(s.len());
                }
                _ => {
                    let start = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                        i += 1;
                    }
                    value = decode(&s[start..i]);
                }
            }
        }
        out.push((name, value));
    }
}

fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(|c: char| c == ';' || c == '&' || c.is_whitespace()).map(|n| n + 1);
        let entity = end.filter(|end| rest.as_bytes()[*end] == b';').map(|end| &rest[1..end]);
        let decoded = entity.and_then(|entity| match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|n| n.parse().ok()))
                .and_then(char::from_u32),
        });
        match (decoded, entity) {
            (Some(c), Some(entity)) => {
                out.push(c);
                rest = &rest[entity.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Inline content being collected for one block.
#[derive(Default)]
struct Inline {
    text: String,
    spans: Vec<Span>,
}

impl Inline {
    fn push(&mut self, text: &str, marks: &[Mark], pre: bool) {
        let start = self.text.len();
        if pre {
            self.text.push_str(text);
        } else {
            for c in text.chars() {
                let c = if c == '\u{a0}' { ' ' } else { c };
                if c.is_whitespace() {
                    if !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
                        self.text.push(' ');
                    }
                } else {
                    self.text.push(c);
                }
            }
        }
        let end = self.text.len();
        if end > start {
            for mark in marks {
                match self.spans.iter_mut().rev().find(|span| span.mark == *mark && span.range.end == start) {
                    Some(span) => span.range.end = end,
                    None => self.spans.push(Span { range: start..end, mark: mark.clone() }),
                }
            }
        }
    }

    fn line_break(&mut self) {
        while self.text.ends_with(' ') {
            self.text.pop();
        }
        self.text.push('\n');
    }

    /// The trimmed text and its spans.
    fn finish(self) -> (String, Vec<Span>) {
        let start = self.text.len() - self.text.trim_start().len();
        let end = self.text.trim_end().len().max(start);
        let text = self.text[start..end].to_owned();
        let spans = self
            .spans
            .into_iter()
            .filter_map(|span| {
                let range = span.range.start.clamp(start, end) - start..span.range.end.clamp(start, end) - start;
                (!range.is_empty()).then_some(Span { range, mark: span.mark })
            })
            .collect();
        (text, spans)
    }
}

fn is_inline(node: &Node) -> bool {
    match node {
        Node::Text(_) => true,
        Node::Element { name, .. } => INLINE.contains(&name.as_str()) || name == "br" || name == "img",
    }
}

fn marks_for(node: &Node, marks: &mut Vec<Mark>) {
    let Node::Element { name, .. } = node else { return };
    let style = node.attribute("style").unwrap_or_default().to_ascii_lowercase().replace(' ', "");
    let normal_weight = style.contains("font-weight:normal") || style.contains("font-weight:400");
    match name.as_str() {
        "b" | "strong" if !normal_weight => marks.push(Mark::Bold),
        "i" | "em" | "cite" | "dfn" | "var" => marks.push(Mark::Italic),
        "u" | "ins" => marks.push(Mark::Underline),
        "s" | "del" | "strike" => marks.push(Mark::Strikethrough),
        "code" | "kbd" | "samp" | "tt" => marks.push(Mark::Code),
        "a" => {
            if let Some(href) = node.attribute("href").filter(|href| {
                href.starts_with("https://") || href.starts_with("http://") || href.starts_with("mailto:")
            }) {
                marks.push(Mark::Link(href.to_owned()));
            }
        }
        _ => {}
    }
    for weight in ["font-weight:bold", "font-weight:600", "font-weight:700", "font-weight:800", "font-weight:900"] {
        if style.contains(weight) {
            marks.push(Mark::Bold);
        }
    }
    if style.contains("font-style:italic") {
        marks.push(Mark::Italic);
    }
    if style.contains("text-decoration:underline") || style.contains("text-decoration-line:underline") {
        marks.push(Mark::Underline);
    }
    if style.contains("line-through") {
        marks.push(Mark::Strikethrough);
    }
    marks.dedup();
}

/// Inline content of `node` (descending into anything, block elements become line breaks).
fn inline(node: &Node, into: &mut Inline, marks: &[Mark]) {
    match node {
        Node::Text(text) => into.push(text, marks, false),
        Node::Element { name, children, .. } => {
            if name == "br" {
                into.line_break();
                return;
            }
            let mut marks = marks.to_vec();
            marks_for(node, &mut marks);
            let block = !is_inline(node);
            if block && !into.text.trim().is_empty() && !into.text.ends_with('\n') {
                into.line_break();
            }
            for child in children {
                inline(child, into, &marks);
            }
        }
    }
}

fn inline_all(children: &[Node]) -> (String, Vec<Span>) {
    let mut into = Inline::default();
    for child in children {
        inline(child, &mut into, &[]);
    }
    into.finish()
}

fn text_block(kind: &str, (text, spans): (String, Vec<Span>)) -> PasteBlock {
    let mut block = PasteBlock::new(kind, text);
    block.spans = spans;
    block
}

/// Block-level content: runs of inline content become text blocks between block elements.
fn blocks(nodes: &[Node], out: &mut Vec<PasteBlock>) {
    let mut pending = Inline::default();
    let flush = |pending: &mut Inline, out: &mut Vec<PasteBlock>| {
        let (text, spans) = std::mem::take(pending).finish();
        if !text.is_empty() {
            out.push(text_block("text", (text, spans)));
        }
    };
    for node in nodes {
        if is_inline(node) {
            inline(node, &mut pending, &[]);
        } else {
            flush(&mut pending, out);
            block(node, out);
        }
    }
    flush(&mut pending, out);
}

fn block(node: &Node, out: &mut Vec<PasteBlock>) {
    let Node::Element { name, children, .. } = node else { return };
    match name.as_str() {
        "h1" => out.push(text_block("header", inline_all(children))),
        "h2" => out.push(text_block("sub_header", inline_all(children))),
        "h3" => out.push(text_block("sub_sub_header", inline_all(children))),
        "h4" | "h5" | "h6" => out.push(text_block("header_4", inline_all(children))),
        "p" => {
            if children.iter().all(is_inline) {
                out.push(text_block("text", inline_all(children)));
            } else {
                blocks(children, out);
            }
        }
        "ul" | "ol" | "menu" => {
            let kind = if name == "ol" { "numbered_list" } else { "bulleted_list" };
            for child in children {
                match child {
                    Node::Element { name, .. } if name == "li" => out.push(list_item(child, kind)),
                    Node::Text(text) if text.trim().is_empty() => {}
                    other => blocks(std::slice::from_ref(other), out),
                }
            }
        }
        "li" => out.push(list_item(node, "bulleted_list")),
        "blockquote" => out.push(container("quote", children)),
        "aside" => out.push(container("callout", children)),
        "details" => {
            let summary = children.iter().find(|child| matches!(child, Node::Element { name, .. } if name == "summary"));
            let mut toggle = text_block(
                "toggle",
                summary.map(|summary| match summary {
                    Node::Element { children, .. } => inline_all(children),
                    Node::Text(_) => Default::default(),
                }).unwrap_or_default(),
            );
            let rest: Vec<&Node> = children.iter().filter(|child| !matches!(child, Node::Element { name, .. } if name == "summary")).collect();
            for child in rest {
                blocks(std::slice::from_ref(child), &mut toggle.children);
            }
            out.push(toggle);
        }
        "pre" => {
            let mut text = String::new();
            raw_text(children, &mut text);
            let text = text.strip_suffix('\n').unwrap_or(&text);
            out.push(markdown::code(text, &language_class(node)));
        }
        "hr" => out.push(PasteBlock::new("divider", "")),
        "tr" => {
            let cells: Vec<String> = children
                .iter()
                .filter_map(|cell| match cell {
                    Node::Element { name, children, .. } if name == "td" || name == "th" => Some(inline_all(children).0.replace('\n', " ")),
                    _ => None,
                })
                .collect();
            if cells.iter().any(|cell| !cell.is_empty()) {
                out.push(PasteBlock::new("text", cells.join("\t")));
            }
        }
        "img" | "input" | "button" | "select" | "video" | "audio" | "canvas" | "iframe" | "object" => {}
        _ => blocks(children, out),
    }
}

/// The `language-…` class of a `pre` or its `code` child.
fn language_class(node: &Node) -> String {
    let mut classes = node.attribute("class").unwrap_or_default().to_owned();
    if let Node::Element { children, .. } = node {
        for child in children {
            if let Some(class) = child.attribute("class") {
                classes.push(' ');
                classes.push_str(class);
            }
        }
    }
    classes
        .split_whitespace()
        .find_map(|class| class.strip_prefix("language-").or_else(|| class.strip_prefix("lang-")))
        .unwrap_or_default()
        .to_owned()
}

fn raw_text(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(&text.replace('\u{a0}', " ")),
            Node::Element { name, .. } if name == "br" => out.push('\n'),
            Node::Element { name, children, .. } => {
                if (name == "div" || name == "p") && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                raw_text(children, out);
            }
        }
    }
}

/// A quote or callout: its first text becomes the block's text, the rest its children.
fn container(kind: &str, children: &[Node]) -> PasteBlock {
    let mut inner = Vec::new();
    blocks(children, &mut inner);
    let mut block = PasteBlock::new(kind, "");
    if inner.first().is_some_and(|first| first.kind == "text" && first.children.is_empty()) {
        let first = inner.remove(0);
        block.text = first.text;
        block.spans = first.spans;
    }
    block.children = inner;
    block
}

fn list_item(node: &Node, kind: &str) -> PasteBlock {
    let Node::Element { children, .. } = node else { return PasteBlock::new(kind, "") };
    let mut pending = Inline::default();
    let mut nested = Vec::new();
    let mut checkbox = None;
    for child in children {
        match child {
            Node::Element { name, .. } if name == "input" => {
                if child.attribute("type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) {
                    checkbox = Some(child.attribute("checked").is_some());
                }
            }
            Node::Element { name, children, .. } if name == "p" && nested.is_empty() => {
                if !pending.text.trim().is_empty() {
                    pending.line_break();
                }
                for child in children {
                    inline(child, &mut pending, &[]);
                }
            }
            child if is_inline(child) && nested.is_empty() => inline(child, &mut pending, &[]),
            child => blocks(std::slice::from_ref(child), &mut nested),
        }
    }
    let (mut text, mut spans) = pending.finish();
    let mut block = PasteBlock::new(kind, "");
    if let Some((checked, skip)) = markdown::todo_marker(&text) {
        text.drain(..skip);
        spans = spans
            .into_iter()
            .filter_map(|span| {
                let range = span.range.start.saturating_sub(skip)..span.range.end.saturating_sub(skip);
                (!range.is_empty()).then_some(Span { range, mark: span.mark })
            })
            .collect();
        checkbox = Some(checked);
    }
    if let Some(checked) = checkbox {
        block.kind = "to_do".into();
        if checked {
            block.properties.insert("checked".into(), json!([["Yes"]]));
        }
    }
    block.text = text;
    block.spans = spans;
    block.children = nested;
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(blocks: &[PasteBlock]) -> Vec<(&str, &str)> {
        blocks.iter().map(|b| (b.kind.as_str(), b.text.as_str())).collect()
    }

    #[test]
    fn notion_html_maps_to_block_types() {
        // As Notion's web client writes it for a block selection (captured 2026-12).
        let html = "<h2>Notizen</h2>\n<hr>\n<h3>Standpunkt</h3>\n<ul>\n<li>Grundsätzlich</li>\n<li>Für mich</li>\n</ul>\n<h3>Aufgaben</h3>\n<ul>\n<li>[x]  Keycloak</li>\n<li>[ ]  Rollen</li>\n</ul>\n<!-- notionvc: a8aeccfe -->";
        let blocks = parse(html);
        assert_eq!(
            kinds(&blocks),
            vec![
                ("sub_header", "Notizen"),
                ("divider", ""),
                ("sub_sub_header", "Standpunkt"),
                ("bulleted_list", "Grundsätzlich"),
                ("bulleted_list", "Für mich"),
                ("sub_sub_header", "Aufgaben"),
                ("to_do", "Keycloak"),
                ("to_do", "Rollen"),
            ]
        );
        assert_eq!(blocks[6].properties["checked"], json!([["Yes"]]));
        assert!(blocks[7].properties.get("checked").is_none());
    }

    #[test]
    fn nested_lists_toggles_code_and_marks() {
        let html = "<ol><li>one<ul><li>inner <b>bold</b></li></ul></li></ol>\
            <details><summary>Toggle</summary><p>child</p></details>\
            <pre><code class=\"language-rust\">fn x() {\n    1\n}\n</code></pre>\
            <blockquote>quoted &amp; <a href=\"https://a.b\">link</a></blockquote>\
            <p>a<br>b &lt;c&gt;</p>";
        let blocks = parse(html);
        assert_eq!(
            kinds(&blocks),
            vec![
                ("numbered_list", "one"),
                ("toggle", "Toggle"),
                ("code", "fn x() {\n    1\n}"),
                ("quote", "quoted & link"),
                ("text", "a\nb <c>"),
            ]
        );
        assert_eq!(kinds(&blocks[0].children), vec![("bulleted_list", "inner bold")]);
        assert_eq!(blocks[0].children[0].spans, vec![Span { range: 6..10, mark: Mark::Bold }]);
        assert_eq!(kinds(&blocks[1].children), vec![("text", "child")]);
        assert_eq!(blocks[2].properties["language"], json!([["Rust"]]));
        assert_eq!(blocks[3].spans, vec![Span { range: 9..13, mark: Mark::Link("https://a.b".into()) }]);
    }

    #[test]
    fn inline_fragment_is_one_text_block() {
        let blocks = parse("Aufga<!-- notionvc: 34cc -->");
        assert_eq!(kinds(&blocks), vec![("text", "Aufga")]);
        let blocks = parse("<meta charset='utf-8'><span style=\"font-weight:700\">Bold</span> rest");
        assert_eq!(kinds(&blocks), vec![("text", "Bold rest")]);
        assert_eq!(blocks[0].spans, vec![Span { range: 0..4, mark: Mark::Bold }]);
    }
}