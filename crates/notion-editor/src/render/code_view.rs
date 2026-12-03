//! Code blocks: a filled, rounded monospace panel with the language (a picker) and a
//! copy button in its header, and light syntax colouring.
use super::*;

/// Notion's code languages (a common subset), as stored in `properties.language`.
pub(crate) const LANGUAGES: &[&str] = &[
    "Plain Text", "Bash", "C", "C#", "C++", "CSS", "Diff", "Docker", "Go", "GraphQL", "HTML",
    "Java", "JavaScript", "JSON", "Kotlin", "LaTeX", "Lua", "Markdown", "Mermaid", "PHP",
    "PowerShell", "Python", "R", "Ruby", "Rust", "Scala", "Shell", "SQL", "Swift",
    "TypeScript", "XML", "YAML",
];

/// Inner padding of the code text (the header adds its own row above).
const PAD_X: f32 = 16.0;
const PAD_BOTTOM: f32 = 16.0;
const HEADER: f32 = 34.0;

pub(super) fn fill(p: &Pal) -> rune::Color {
    if p.dark { p.text.alpha(0.045) } else { p.text.alpha(0.032) }
}

pub(super) fn view<S: 'static>(
    r: &Row,
    content: El,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    menu_open: bool,
) -> El {
    let source: String = r.segments.iter().map(|s| s.text.as_str()).collect();
    let id = r.id.clone();
    let mut language = row()
        .key(format!("code-language-{}", r.id))
        .h(24.0)
        .px(6.0)
        .gap(3.0)
        .center_y()
        .radius(5.0)
        .child(text(display_language(&r.language)).font(T::CHROME_SMALL).color(p.text_muted));
    if !read_only {
        language = language
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .child(notion_ui::icons::ic(&notion_ui::icons::CHEVRON_DOWN, 11.0, p.text_muted))
            .on_press_tx(move |s: &mut S, tx| {
                let editor = &mut lens(s).editor;
                editor.code_menu = if editor.code_menu.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                tx.instant();
            });
    }
    let copy = row()
        .key(format!("code-copy-{}", r.id))
        .h(24.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .radius(5.0)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .group_opacity(0.0, 1.0)
        .child(notion_ui::icons::ic(&notion_ui::icons::COPY, 12.0, p.text_muted))
        .child(text("Copy").font(T::CHROME_SMALL).color(p.text_muted))
        .on_press_tx(move |s: &mut S, tx| {
            tx.copy(source.clone());
            lens(s).editor.effects.push(EditorEffect::Toast("Copied code to clipboard".into()));
            tx.instant();
        });
    let header = row()
        .w_full()
        .h(HEADER)
        .pl(10.0)
        .pr(8.0)
        .center_y()
        .child(language)
        .child(el().grow(1.0))
        .child(copy);
    let mut panel = col()
        .w_full()
        .radius(8.0)
        .fill(fill(p))
        .border(1.0, p.text.alpha(if p.dark { 0.07 } else { 0.06 }))
        .hover_group()
        .child(header)
        .child(row().w_full().px(PAD_X).pb(PAD_BOTTOM).child(content));
    if menu_open && !read_only {
        panel = panel.child(language_menu(r, p, lens));
    }
    panel
}

fn display_language(language: &str) -> &str {
    if language.eq_ignore_ascii_case("plain text") { "Plain Text" } else { language }
}

fn language_menu<S: 'static>(r: &Row, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>) -> El {
    let mut list = col().w_full();
    for language in LANGUAGES {
        let id = r.id.clone();
        let current = display_language(&r.language).eq_ignore_ascii_case(language);
        list = list.child(
            row()
                .key(format!("code-language-item-{language}"))
                .w_full()
                .h(28.0)
                .px(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(p.hover)
                .cursor(rune::Cursor::Pointer)
                .child(text(*language).font(T::CHROME).color(p.text).grow(1.0))
                .child(if current {
                    notion_ui::icons::ic(&notion_ui::icons::CHECK, 13.0, p.text_muted)
                } else {
                    el()
                })
                .on_press_tx(move |s: &mut S, tx| {
                    crate::input::set_code_language(lens(s), &id, language, tx.clock());
                    tx.instant();
                }),
        );
    }
    notion_ui::widgets::floating(p, col().padding(5.0).radius(10.0))
        .key(format!("code-language-menu-{}", r.id))
        .absolute(10.0, HEADER - 4.0)
        .w(200.0)
        .h(320.0)
        .raise()
        .child(col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(list))
}

/// Colour keywords, strings, numbers and comments by splitting the row's segments
/// (display only: the text and its offsets stay the same).
pub(super) fn highlight(segments: &mut Vec<Segment>, lengths: &mut Vec<usize>, language: &str) {
    if segments.iter().zip(lengths.iter()).any(|(s, n)| s.text.len() != *n) {
        return; // mentions or other display-only text: leave as is
    }
    let source: String = segments.iter().map(|s| s.text.as_str()).collect();
    let tokens = tokens(&source, language);
    if tokens.is_empty() {
        return;
    }
    let mut out = Vec::new();
    let mut at = 0;
    for segment in segments.iter() {
        let end = at + segment.text.len();
        let mut cut = at;
        let mut push = |from: usize, to: usize, color: Option<&str>| {
            if from < to {
                let mut marks = segment.marks.clone();
                if let Some(color) = color.filter(|_| !marks.iter().any(|m| matches!(m, Mark::Color(_)))) {
                    marks.push(Mark::Color(color.into()));
                }
                out.push(Segment { text: source[from..to].to_owned(), marks });
            }
        };
        for (range, color) in tokens.iter().filter(|(r, _)| r.start < end && r.end > at) {
            let (from, to) = (range.start.max(at), range.end.min(end));
            push(cut, from, None);
            push(from, to, Some(color));
            cut = to;
        }
        push(cut, end, None);
        at = end;
    }
    *lengths = out.iter().map(|s| s.text.len()).collect();
    *segments = out;
}

fn tokens(source: &str, language: &str) -> Vec<(std::ops::Range<usize>, &'static str)> {
    let lang = language.to_ascii_lowercase();
    if matches!(lang.as_str(), "plain text" | "markdown" | "mermaid" | "diff" | "latex" | "") {
        return Vec::new();
    }
    let hash_comments = matches!(lang.as_str(), "python" | "ruby" | "shell" | "bash" | "yaml" | "docker" | "r" | "powershell" | "graphql");
    let dash_comments = matches!(lang.as_str(), "sql" | "lua");
    let slash_comments = !hash_comments && !dash_comments && !matches!(lang.as_str(), "html" | "xml" | "json");
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    while i < bytes.len() {
        let c = bytes[i];
        let rest = &source[i..];
        let line_comment = (slash_comments && rest.starts_with("//"))
            || (hash_comments && c == b'#')
            || (dash_comments && rest.starts_with("--"));
        if line_comment {
            let end = rest.find('\n').map_or(bytes.len(), |n| i + n);
            out.push((i..end, "gray"));
            i = end;
        } else if (slash_comments || lang == "css") && rest.starts_with("/*") {
            let end = rest[2..].find("*/").map_or(bytes.len(), |n| i + n + 4);
            out.push((i..end, "gray"));
            i = end;
        } else if c == b'"' || c == b'\'' || (c == b'`' && matches!(lang.as_str(), "javascript" | "typescript" | "go" | "shell" | "bash")) {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != c && bytes[j] != b'\n' {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            let end = (j + 1).min(bytes.len());
            // A lone apostrophe in Rust is a lifetime, not a string.
            if !(c == b'\'' && lang == "rust" && (j >= bytes.len() || bytes[j] != c || j - i > 3)) {
                out.push((i..end, "green"));
                i = end;
                continue;
            }
            i += 1;
        } else if c.is_ascii_digit() && (i == 0 || !word(bytes[i - 1])) {
            let mut j = i;
            while j < bytes.len() && (word(bytes[j]) || bytes[j] == b'.') {
                j += 1;
            }
            out.push((i..j, "orange"));
            i = j;
        } else if word(c) && (i == 0 || !word(bytes[i - 1])) {
            let mut j = i;
            while j < bytes.len() && word(bytes[j]) {
                j += 1;
            }
            let w = &source[i..j];
            if KEYWORDS.contains(&w) {
                out.push((i..j, "purple"));
            } else if bytes.get(j) == Some(&b'(') || (lang == "rust" && bytes.get(j) == Some(&b'!')) {
                out.push((i..j + usize::from(bytes.get(j) == Some(&b'!')), "blue"));
            }
            i = j;
        } else {
            i += source[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "def",
    "default", "defer", "do", "elif", "else", "enum", "export", "extends", "extern", "false",
    "final", "finally", "fn", "for", "from", "func", "function", "go", "if", "impl", "import",
    "in", "interface", "let", "loop", "match", "mod", "mut", "new", "nil", "None", "null",
    "package", "private", "protected", "pub", "public", "return", "self", "Self", "static",
    "struct", "super", "switch", "this", "throw", "trait", "True", "False", "true", "try",
    "type", "typeof", "undefined", "use", "var", "void", "where", "while", "with", "yield",
    "lambda", "not", "and", "or", "is", "pass", "raise", "except", "unsafe", "dyn", "ref",
    "SELECT", "FROM", "WHERE", "INSERT", "UPDATE", "DELETE", "JOIN", "ON", "AND", "OR",
    "ORDER", "BY", "GROUP", "LIMIT", "CREATE", "TABLE", "select", "where", "echo", "then", "fi",
    "done", "esac", "local", "end", "begin", "module", "require", "val", "fun", "object", "when",
];
