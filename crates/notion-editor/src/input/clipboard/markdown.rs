//! Markdown (and plain lines) on the clipboard → blocks.
use notion_model::actions::PasteBlock;
use serde_json::json;

/// Notion's language name for a markdown/HTML tag like `rust` or `js`.
pub(super) fn language(tag: &str) -> Option<&'static str> {
    const NAMES: &[&str] = &[
        "Plain Text", "Bash", "C", "C#", "C++", "CSS", "Diff", "Docker", "Go", "GraphQL", "HTML",
        "Java", "JavaScript", "JSON", "Kotlin", "LaTeX", "Lua", "Markdown", "Mermaid", "PHP",
        "PowerShell", "Python", "R", "Ruby", "Rust", "Scala", "Shell", "SQL", "Swift",
        "TypeScript", "XML", "YAML",
    ];
    let tag = tag.trim().to_ascii_lowercase();
    let alias = match tag.as_str() {
        "" => return None,
        "js" | "jsx" | "mjs" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" => "python",
        "rs" => "rust",
        "sh" | "zsh" => "shell",
        "yml" => "yaml",
        "md" => "markdown",
        "cpp" | "cc" => "c++",
        "cs" | "csharp" => "c#",
        "dockerfile" => "docker",
        "text" | "txt" | "plain" | "plaintext" => "plain text",
        "tex" => "latex",
        "golang" => "go",
        other => other,
    };
    NAMES.iter().copied().find(|name| name.eq_ignore_ascii_case(alias))
}

pub(super) fn code(text: &str, tag: &str) -> PasteBlock {
    let mut block = PasteBlock::new("code", text);
    if let Some(language) = language(tag) {
        block.properties.insert("language".into(), json!([[language]]));
    }
    block
}

/// `flat` blocks with their depth into a tree; a depth deeper than the previous block + 1 is
/// clamped.
pub(super) fn nest<T>(flat: Vec<(usize, T)>, children: fn(&mut T) -> &mut Vec<T>) -> Vec<T> {
    let mut roots: Vec<T> = Vec::new();
    for (depth, item) in flat {
        let mut list = &mut roots;
        for _ in 0..depth {
            if list.is_empty() {
                break;
            }
            let last = list.len() - 1;
            list = children(&mut list[last]);
        }
        list.push(item);
    }
    roots
}

/// Lines to blocks. `plain` keeps every line as literal text; otherwise markdown block syntax
/// (headings, lists, to-dos, quotes, dividers, fences, `$$` equations, indentation) maps to
/// block types and blank lines separate blocks.
pub(super) fn parse(value: &str, plain: bool) -> Vec<PasteBlock> {
    if plain {
        return value.split('\n').map(|line| PasteBlock::new("text", line)).collect();
    }
    let mut flat = Vec::new();
    let mut indents: Vec<usize> = Vec::new();
    let mut lines = value.split('\n');
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        let indent: usize = line[..line.len() - trimmed.len()]
            .chars()
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        if trimmed.trim().is_empty() {
            continue;
        }
        while indents.last().is_some_and(|last| *last >= indent) {
            indents.pop();
        }
        let depth = indents.len();
        indents.push(indent);
        if let Some(tag) = trimmed.strip_prefix("```") {
            let mut body = Vec::new();
            for line in lines.by_ref() {
                if line.trim_start().starts_with("```") {
                    break;
                }
                let space = line.len() - line.trim_start_matches([' ', '\t']).len();
                body.push(&line[space.min(indent)..]);
            }
            flat.push((depth, code(&body.join("\n"), tag)));
            continue;
        }
        flat.push((depth, line_block(trimmed.trim_end())));
    }
    nest(flat, |block| &mut block.children)
}

fn line_block(line: &str) -> PasteBlock {
    if matches!(line, "---" | "***" | "___") {
        return PasteBlock::new("divider", "");
    }
    if line.len() > 4 && line.starts_with("$$") && line.ends_with("$$") {
        return PasteBlock::new("equation", &line[2..line.len() - 2]);
    }
    for (prefix, kind) in [
        ("#### ", "header_4"),
        ("### ", "sub_sub_header"),
        ("## ", "sub_header"),
        ("# ", "header"),
        ("> ", "quote"),
    ] {
        if let Some(text) = line.strip_prefix(prefix) {
            return PasteBlock::new(kind, text.trim_start());
        }
    }
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            return list_item("bulleted_list", rest);
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        return PasteBlock::new("numbered_list", line[digits + 2..].trim_start());
    }
    PasteBlock::new("text", line)
}

/// A list item, or a to-do when it starts with `[ ]` / `[x]`.
pub(super) fn list_item(kind: &str, text: &str) -> PasteBlock {
    match todo(text) {
        Some((checked, rest)) => {
            let mut block = PasteBlock::new("to_do", rest);
            if checked {
                block.properties.insert("checked".into(), json!([["Yes"]]));
            }
            block
        }
        None => PasteBlock::new(kind, text),
    }
}

/// `[ ] text` / `[x] text` → (checked, the bytes the marker takes).
pub(super) fn todo_marker(text: &str) -> Option<(bool, usize)> {
    let checked = match text.get(..3)? {
        "[ ]" => false,
        "[x]" | "[X]" => true,
        _ => return None,
    };
    let rest = &text[3..];
    let space = rest.len() - rest.trim_start_matches([' ', '\u{a0}']).len();
    (space > 0 || rest.is_empty()).then_some((checked, 3 + space))
}

fn todo(text: &str) -> Option<(bool, &str)> {
    todo_marker(text).map(|(checked, skip)| (checked, &text[skip..]))
}