//! Code blocks: a filled, rounded monospace panel with the language (a picker) and a
//! copy button in its hover header, syntax colouring and an optional caption below.
use super::*;
use std::ops::Range;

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
/// The hover-only header also gives the code text its top padding (Notion ≈32 pt).
const HEADER: f32 = 32.0;
/// Notion's caption text under a code block or its Mermaid preview.
const CAPTION: rune::TextStyle = rune::TextStyle::new(14.0, 400.0).lh(20.0);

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
    available_width: f32,
) -> El {
    let source: String = r.segments.iter().map(|s| s.text.as_str()).collect();
    let id = r.id.clone();
    let format = mermaid::PreviewFormat::parse(&r.code_preview_format);
    let diagram = (r.language.eq_ignore_ascii_case("mermaid") && format != mermaid::PreviewFormat::Code)
        .then(|| mermaid::Diagram::parse(&source))
        .flatten();
    let mut language = row()
        .key(format!("code-language-{}", r.id))
        .h(24.0)
        .px(6.0)
        .gap(3.0)
        .center_y()
        .radius(5.0)
        .group_opacity(if menu_open { 1.0 } else { 0.0 }, 1.0)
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
        .fill(if diagram.is_some() { mermaid::solid_fill(p) } else { fill(p) })
        .border(1.0, p.text.alpha(if p.dark { 0.07 } else { 0.06 }))
        .hover_group()
        .child(header);
    if let Some(diagram) = &diagram {
        let inner_w = (available_width - 2.0 * PAD_X).max(80.0);
        let wrapped_content = if r.code_wrap {
            content
        } else {
            col().w_full().min_w(0.0).scroll_x().child(content)
        };
        let body = if format == mermaid::PreviewFormat::Split {
            let diagram_width = (inner_w * 0.48).max(120.0);
            row()
                .w_full()
                .items_start()
                .gap(16.0)
                .child(row().grow(1.0).min_w(0.0).child(wrapped_content))
                .child(diagram.view(p, diagram_width))
        } else {
            row().w_full().justify_center().child(diagram.view(p, inner_w))
        };
        panel = panel.child(row().w_full().px(PAD_X).pt(4.0).pb(PAD_BOTTOM).child(body));
    } else {
        // Notion keeps long code lines on one line with horizontal scrolling unless the
        // block has `format.code_wrap` enabled.
        let code_area = if r.code_wrap {
            row().w_full().px(PAD_X).pb(PAD_BOTTOM).child(content)
        } else {
            row()
                .w_full()
                .px(PAD_X)
                .pb(PAD_BOTTOM)
                .child(col().w_full().min_w(0.0).scroll_x().child(content))
        };
        panel = panel.child(code_area);
    }
    if menu_open && !read_only {
        panel = panel.child(language_menu(r, p, lens));
    }
    let caption = r.caption.trim();
    if caption.is_empty() {
        return panel;
    }
    let caption = row().w_full().justify_center().child(
        text(caption.to_owned())
            .key(format!("code-caption-{}", r.id))
            .font(CAPTION)
            .color(p.text_muted)
            .align(rune::Align::Center)
            .wrap()
            .max_w(available_width.max(1.0))
            .pt(6.0),
    );
    col().w_full().child(panel).child(caption)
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

fn push_token(out: &mut Vec<(Range<usize>, &'static str)>, start: usize, end: usize, color: &'static str) {
    if start < end {
        out.push((start..end, color));
    }
}

fn tokens(source: &str, language: &str) -> Vec<(Range<usize>, &'static str)> {
    let lang = language.trim().to_ascii_lowercase();
    match lang.as_str() {
        "" | "plain text" | "plain" | "mermaid" | "latex" => Vec::new(),
        "diff" | "patch" => diff_tokens(source),
        "markdown" | "md" => markdown_tokens(source),
        "html" | "xml" | "xhtml" | "svg" | "vue" | "svelte" => markup_tokens(source),
        "css" | "scss" | "sass" | "less" => css_tokens(source),
        "json" | "json5" => json_tokens(source, lang == "json5"),
        "yaml" | "yml" => yaml_tokens(source),
        _ => generic_tokens(source, &lang),
    }
}

fn diff_tokens(source: &str) -> Vec<(Range<usize>, &'static str)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let end = at + line.len();
        let body = line.trim_end_matches(['\r', '\n']);
        let color = if body.starts_with("+++") || body.starts_with("---") || body.starts_with('\\') {
            Some("gray")
        } else if body.starts_with('+') {
            Some("green")
        } else if body.starts_with('-') {
            Some("red")
        } else if body.starts_with("@@") {
            Some("blue")
        } else if body.starts_with("diff ") || body.starts_with("index ") || body.starts_with("===") {
            Some("purple")
        } else {
            None
        };
        if let Some(color) = color {
            push_token(&mut out, at, at + body.len(), color);
        }
        at = end;
    }
    out
}

fn markup_tokens(source: &str) -> Vec<(Range<usize>, &'static str)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &source[i..];
        if rest.starts_with("<!--") {
            let end = rest[4..].find("-->").map_or(bytes.len(), |n| i + 4 + n + 3);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if rest.starts_with("<![CDATA[") {
            let end = rest[9..].find("]]>").map_or(bytes.len(), |n| i + 9 + n + 3);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            let end = rest.find('>').map_or(bytes.len(), |n| i + n + 1);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if bytes[i] == b'<' && (bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'/')) {
            let mut j = i + 1;
            let mut quote = None;
            while j < bytes.len() {
                let c = bytes[j];
                match quote {
                    Some(q) if c == q => quote = None,
                    Some(_) => {}
                    None if c == b'"' || c == b'\'' => quote = Some(c),
                    None if c == b'>' => {
                        j += 1;
                        break;
                    }
                    None => {}
                }
                j += 1;
            }
            tag_tokens(source, i, j, &mut out);
            i = j;
        } else if bytes[i] == b'&' {
            let mut j = i + 1;
            while j < bytes.len() && j - i < 16 && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'#') {
                j += 1;
            }
            if bytes.get(j) == Some(&b';') {
                push_token(&mut out, i, j + 1, "orange");
                i = j + 1;
            } else {
                i += 1;
            }
        } else {
            i += source[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

fn tag_tokens(source: &str, start: usize, end: usize, out: &mut Vec<(Range<usize>, &'static str)>) {
    let bytes = source.as_bytes();
    let mut j = start + 1;
    if bytes.get(j) == Some(&b'/') {
        j += 1;
    }
    let name_start = j;
    while j < end && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b':' | b'_' | b'.')) {
        j += 1;
    }
    if j > name_start {
        push_token(out, name_start, j, "blue");
    }
    while j < end {
        let c = bytes[j];
        if c.is_ascii_whitespace() || c == b'/' || c == b'>' || c == b'<' || c == b'=' {
            j += 1;
            continue;
        }
        let attr_start = j;
        while j < end && !bytes[j].is_ascii_whitespace() && !matches!(bytes[j], b'=' | b'>' | b'/' | b'<') {
            j += 1;
        }
        if j > attr_start {
            push_token(out, attr_start, j, "orange");
        }
        while j < end && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if bytes.get(j) == Some(&b'=') {
            j += 1;
            while j < end && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if matches!(bytes.get(j), Some(b'"' | b'\'')) {
                let quote = bytes[j];
                let value_start = j;
                j += 1;
                while j < end && bytes[j] != quote {
                    if bytes[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                if j < end {
                    j += 1;
                }
                push_token(out, value_start, j.min(end), "green");
            } else {
                let value_start = j;
                while j < end && !bytes[j].is_ascii_whitespace() && bytes[j] != b'>' {
                    j += 1;
                }
                push_token(out, value_start, j, "green");
            }
        }
    }
}

fn css_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'%')
}

fn css_tokens(source: &str) -> Vec<(Range<usize>, &'static str)> {
    #[derive(Clone, Copy, PartialEq)]
    enum Ctx {
        Selectors,
        Declarations,
    }
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut stack = vec![Ctx::Selectors];
    let mut in_value = false;
    let mut grouping_at_rule = false;
    while i < bytes.len() {
        let c = &source[i..];
        let contexts = *stack.last().unwrap_or(&Ctx::Selectors);
        if c.starts_with("/*") {
            let end = c[2..].find("*/").map_or(bytes.len(), |n| i + 2 + n + 2);
            push_token(&mut out, i, end, "gray");
            i = end;
            continue;
        }
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b && bytes[j] != b'\n' {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            let end = (j + 1).min(bytes.len());
            push_token(&mut out, i, end, "green");
            i = end;
            continue;
        }
        if b == b'{' {
            let grouping = grouping_at_rule || contexts == Ctx::Selectors && at_rule_grouping(&source[..i]);
            stack.push(if contexts == Ctx::Selectors && grouping { Ctx::Selectors } else { Ctx::Declarations });
            grouping_at_rule = false;
            in_value = false;
            // A grouping at-rule at declaration level (CSS nesting) opens selectors.
            if contexts == Ctx::Declarations && at_rule_grouping(&source[..i]) {
                *stack.last_mut().unwrap() = Ctx::Selectors;
            }
            i += 1;
            continue;
        }
        if b == b'}' {
            if stack.len() > 1 {
                stack.pop();
            }
            grouping_at_rule = false;
            in_value = false;
            i += 1;
            continue;
        }
        if contexts == Ctx::Declarations {
            if b == b';' {
                in_value = false;
                i += 1;
                continue;
            }
            if b == b':' && !in_value {
                in_value = true;
                i += 1;
                continue;
            }
            if b == b'!' {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                    j += 1;
                }
                push_token(&mut out, i, j, "red");
                i = j;
                continue;
            }
            if b == b'#' {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
                    j += 1;
                }
                if j > i + 1 {
                    push_token(&mut out, i, j, "orange");
                    i = j;
                    continue;
                }
            }
            if b.is_ascii_digit() || (b == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) || (b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
                let mut j = i + 1;
                while j < bytes.len() && (css_ident(bytes[j]) || bytes[j] == b'.') {
                    j += 1;
                }
                push_token(&mut out, i, j, "orange");
                i = j;
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' || (b == b'-' && bytes.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || *n == b'-')) {
                let mut j = i + 1;
                while j < bytes.len() && css_ident(bytes[j]) {
                    j += 1;
                }
                let color = if in_value {
                    if matches!(&source[i..j].to_ascii_lowercase()[..], "important") { "red" } else { "green" }
                } else {
                    "blue"
                };
                push_token(&mut out, i, j, color);
                i = j;
                continue;
            }
        } else {
            if b == b'@' {
                let mut j = i + 1;
                while j < bytes.len() && css_ident(bytes[j]) {
                    j += 1;
                }
                let name = source[i + 1..j].to_ascii_lowercase();
                grouping_at_rule = matches!(name.as_str(), "media" | "supports" | "layer" | "container" | "keyframes" | "scope" | "document" | "starting-style");
                push_token(&mut out, i, j, "purple");
                i = j;
                continue;
            }
            if b == b'#' || b == b'.' {
                let mut j = i + 1;
                while j < bytes.len() && css_ident(bytes[j]) {
                    j += 1;
                }
                if j > i + 1 {
                    push_token(&mut out, i, j, "orange");
                    i = j;
                    continue;
                }
            }
            if b.is_ascii_digit() {
                let mut j = i + 1;
                while j < bytes.len() && (css_ident(bytes[j]) || bytes[j] == b'.') {
                    j += 1;
                }
                push_token(&mut out, i, j, "orange");
                i = j;
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'-' || b == b':' {
                let mut j = i + 1;
                while j < bytes.len() && (css_ident(bytes[j]) || bytes[j] == b':') {
                    j += 1;
                }
                push_token(&mut out, i, j, "orange");
                i = j;
                continue;
            }
        }
        i += source[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// Whether the selector block just seen opens a grouping at-rule (its contents are
/// selectors again) rather than a declaration block.
fn at_rule_grouping(prefix: &str) -> bool {
    let start = prefix.rfind(['}', ';', '{']).map_or(0, |n| n + 1);
    let header = prefix[start..].trim_start().to_ascii_lowercase();
    let Some(rest) = header.strip_prefix('@') else { return false };
    let name = rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').next().unwrap_or("");
    matches!(name, "media" | "supports" | "layer" | "container" | "keyframes" | "scope" | "document" | "starting-style")
}

fn json_tokens(source: &str, comments: bool) -> Vec<(Range<usize>, &'static str)> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &source[i..];
        if comments && rest.starts_with("//") {
            let end = rest.find('\n').map_or(bytes.len(), |n| i + n);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if comments && rest.starts_with("/*") {
            let end = rest[2..].find("*/").map_or(bytes.len(), |n| i + 2 + n + 2);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if bytes[i] == b'"' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b'"' && bytes[j] != b'\n' {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            let end = (j + 1).min(bytes.len());
            let mut k = end;
            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            let color = if bytes.get(k) == Some(&b':') { "blue" } else { "green" };
            push_token(&mut out, i, end, color);
            i = end;
        } else if bytes[i].is_ascii_digit() || (bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'.' | b'+' | b'-')) {
                j += 1;
            }
            push_token(&mut out, i, j, "orange");
            i = j;
        } else if bytes[i].is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && is_word(bytes[i]) {
                i += 1;
            }
            if matches!(&source[start..i], "true" | "false" | "null") {
                push_token(&mut out, start, i, "purple");
            }
        } else {
            i += source[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

fn yaml_tokens(source: &str) -> Vec<(Range<usize>, &'static str)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let end = at + line.len();
        let body = line.trim_end_matches(['\r', '\n']);
        let bytes = body.as_bytes();
        let mut i = 0;
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'#' {
            if i < bytes.len() {
                push_token(&mut out, at + i, at + body.len(), "gray");
            }
            at = end;
            continue;
        }
        if body[i..].starts_with("---") || body[i..].starts_with("...") {
            push_token(&mut out, at + i, at + body.len(), "gray");
            at = end;
            continue;
        }
        if bytes[i] == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_whitespace) {
            push_token(&mut out, at + i, at + i + 1, "orange");
            i += 1;
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
        }
        // Find a mapping colon outside quotes.
        let mut colon = None;
        let mut quote = None;
        let mut j = i;
        while j < bytes.len() {
            let c = bytes[j];
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == b'"' || c == b'\'' => quote = Some(c),
                None if c == b'#' && (j == i || bytes[j - 1].is_ascii_whitespace()) => break,
                None if c == b':' && (j + 1 == bytes.len() || bytes[j + 1].is_ascii_whitespace()) => {
                    colon = Some(j);
                    break;
                }
                None => {}
            }
            j += 1;
        }
        if let Some(colon) = colon {
            let key_end = at + body[..colon].trim_end().len();
            push_token(&mut out, at + i, key_end, "blue");
            let mut k = colon + 1;
            while k < bytes.len() {
                let c = bytes[k];
                if c == b'#' && (k == 0 || bytes[k - 1].is_ascii_whitespace()) {
                    push_token(&mut out, at + k, at + body.len(), "gray");
                    break;
                }
                if c == b'"' || c == b'\'' {
                    let mut m = k + 1;
                    while m < bytes.len() && bytes[m] != c {
                        m += if bytes[m] == b'\\' { 2 } else { 1 };
                    }
                    let stop = (m + 1).min(bytes.len());
                    push_token(&mut out, at + k, at + stop, "green");
                    k = stop;
                } else if c.is_ascii_digit() || (c == b'-' && bytes.get(k + 1).is_some_and(u8::is_ascii_digit)) {
                    let mut m = k + 1;
                    while m < bytes.len() && (bytes[m].is_ascii_alphanumeric() || bytes[m] == b'.') {
                        m += 1;
                    }
                    push_token(&mut out, at + k, at + m, "orange");
                    k = m;
                } else if c.is_ascii_alphabetic() {
                    let start = k;
                    while k < bytes.len() && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_') {
                        k += 1;
                    }
                    if matches!(&body[start..k], "true" | "false" | "null" | "yes" | "no" | "on" | "off") {
                        push_token(&mut out, at + start, at + k, "purple");
                    }
                } else {
                    k += body[k..].chars().next().map_or(1, char::len_utf8);
                }
            }
        } else {
            // Plain scalar or comment on a line without a mapping.
            let mut k = i;
            while k < bytes.len() {
                let c = bytes[k];
                if c == b'#' && (k == i || bytes[k - 1].is_ascii_whitespace()) {
                    push_token(&mut out, at + k, at + body.len(), "gray");
                    break;
                }
                if c == b'"' || c == b'\'' {
                    let mut m = k + 1;
                    while m < bytes.len() && bytes[m] != c {
                        m += 1;
                    }
                    let stop = (m + 1).min(bytes.len());
                    push_token(&mut out, at + k, at + stop, "green");
                    k = stop;
                } else if c.is_ascii_alphabetic() {
                    let start = k;
                    while k < bytes.len() && bytes[k].is_ascii_alphanumeric() {
                        k += 1;
                    }
                    if matches!(&body[start..k], "true" | "false" | "null" | "yes" | "no" | "on" | "off") {
                        push_token(&mut out, at + start, at + k, "purple");
                    }
                } else {
                    k += body[k..].chars().next().map_or(1, char::len_utf8);
                }
            }
        }
        at = end;
    }
    out
}

fn markdown_tokens(source: &str) -> Vec<(Range<usize>, &'static str)> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut fence: Option<(u8, usize)> = None;
    for line in source.split_inclusive('\n') {
        let end = at + line.len();
        let body = line.trim_end_matches(['\r', '\n']);
        let bytes = body.as_bytes();
        let mut indent = 0;
        while indent < bytes.len() && indent < 4 && bytes[indent] == b' ' {
            indent += 1;
        }
        let marker_len = |ch: u8| -> usize {
            let mut n = 0;
            while indent + n < bytes.len() && bytes[indent + n] == ch {
                n += 1;
            }
            n
        };
        let ticks = marker_len(b'~');
        let backticks = marker_len(b'`');
        let fence_run = if backticks >= 3 { (b'`', backticks) } else if ticks >= 3 { (b'~', ticks) } else { (0, 0) };
        if let Some((ch, len)) = fence {
            push_token(&mut out, at + indent, at + body.len(), "green");
            if fence_run.0 == ch && fence_run.1 >= len {
                fence = None;
            }
            at = end;
            continue;
        }
        if fence_run.1 >= 3 {
            push_token(&mut out, at + indent, at + body.len(), "gray");
            fence = Some(fence_run);
            at = end;
            continue;
        }
        if indent < bytes.len() && bytes[indent] == b'#' {
            let mut n = 0;
            while indent + n < bytes.len() && bytes[indent + n] == b'#' {
                n += 1;
            }
            if indent + n < bytes.len() && bytes[indent + n] == b' ' {
                push_token(&mut out, at + indent, at + body.len(), "blue");
                at = end;
                continue;
            }
        }
        if indent < bytes.len() && bytes[indent] == b'>' {
            push_token(&mut out, at + indent, at + indent + 1, "gray");
        }
        if bytes[indent..].starts_with(b"---") || bytes[indent..].starts_with(b"***") || bytes[indent..].starts_with(b"___") {
            if bytes[indent..].iter().all(|c| matches!(c, b'-' | b'*' | b'_' | b' ')) {
                push_token(&mut out, at + indent, at + body.len(), "gray");
                at = end;
                continue;
            }
        }
        if indent < bytes.len() && matches!(bytes[indent], b'-' | b'*' | b'+') && bytes.get(indent + 1) == Some(&b' ') {
            push_token(&mut out, at + indent, at + indent + 1, "orange");
        }
        let mut i = indent;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'`' {
                let mut n = 0;
                while i + n < bytes.len() && bytes[i + n] == b'`' {
                    n += 1;
                }
                let close = body[i + n..].find(&"`".repeat(n)).map(|k| i + n + k + n);
                let stop = close.map_or(bytes.len(), |k| k);
                push_token(&mut out, at + i, at + stop, "green");
                i = stop;
                continue;
            }
            if (c == b'!' || c == b'[') && (c == b'[' || bytes.get(i + 1) == Some(&b'[')) {
                let start = i;
                let bracket = if c == b'!' { i + 1 } else { i };
                if let Some(rel) = body[bracket..].find(']') {
                    let close_bracket = bracket + rel;
                    if bytes.get(close_bracket + 1) == Some(&b'(') {
                        if let Some(rel_end) = body[close_bracket + 1..].find(')') {
                            let stop = close_bracket + 1 + rel_end + 1;
                            push_token(&mut out, at + start, at + stop, "blue");
                            i = stop;
                            continue;
                        }
                    }
                }
            }
            if matches!(c, b'*' | b'_' | b'~') && bytes.get(i + 1) == Some(&c) {
                push_token(&mut out, at + i, at + i + 2, "orange");
                i += 2;
                continue;
            }
            if matches!(c, b'*' | b'_') {
                push_token(&mut out, at + i, at + i + 1, "orange");
                i += 1;
                continue;
            }
            i += 1;
        }
        at = end;
    }
    out
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn generic_tokens(source: &str, lang: &str) -> Vec<(Range<usize>, &'static str)> {
    let hash_comments = matches!(lang, "python" | "ruby" | "shell" | "bash" | "yaml" | "docker" | "dockerfile" | "r" | "powershell" | "graphql" | "perl" | "toml" | "makefile");
    let dash_comments = matches!(lang, "sql" | "lua" | "haskell" | "elm");
    let slash_comments = !hash_comments && !dash_comments && !matches!(lang, "json" | "graphql");
    let sql = lang == "sql";
    let shell = matches!(lang, "shell" | "bash" | "powershell" | "docker" | "dockerfile");
    let backtick = matches!(lang, "javascript" | "typescript" | "jsx" | "tsx" | "go" | "shell" | "bash" | "powershell");
    let triple_quotes = matches!(lang, "python" | "kotlin" | "scala" | "swift");
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let rest = &source[i..];
        let line_comment = (slash_comments && rest.starts_with("//"))
            || (hash_comments && c == b'#')
            || (dash_comments && rest.starts_with("--"));
        if line_comment {
            let end = rest.find('\n').map_or(bytes.len(), |n| i + n);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if (slash_comments || sql) && rest.starts_with("/*") {
            let end = rest[2..].find("*/").map_or(bytes.len(), |n| i + 2 + n + 2);
            push_token(&mut out, i, end, "gray");
            i = end;
        } else if triple_quotes && (rest.starts_with("\"\"\"") || rest.starts_with("'''")) {
            let quote = &rest[..3];
            let end = rest[3..].find(quote).map_or(bytes.len(), |n| i + 3 + n + 3);
            push_token(&mut out, i, end, "green");
            i = end;
        } else if c == b'"' || c == b'\'' || (c == b'`' && backtick) {
            let multiline = c == b'`' && backtick;
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != c && (multiline || bytes[j] != b'\n') {
                j += if bytes[j] == b'\\' { 2 } else { 1 };
            }
            let end = (j + 1).min(bytes.len());
            // A lone apostrophe in Rust is a lifetime, not a string.
            let rust_lifetime = c == b'\'' && lang == "rust" && !(j < bytes.len() && bytes[j] == c && j - i <= 5);
            if !rust_lifetime {
                push_token(&mut out, i, end, "green");
                i = end;
                continue;
            }
            i += 1;
        } else if shell && c == b'$' {
            let mut j = i + 1;
            if bytes.get(j) == Some(&b'{') {
                j += 1;
                while j < bytes.len() && bytes[j] != b'}' {
                    j += 1;
                }
                if j < bytes.len() {
                    j += 1;
                }
            } else {
                while j < bytes.len() && (is_word(bytes[j]) && bytes[j] != b'_') {
                    j += 1;
                }
            }
            push_token(&mut out, i, j, "orange");
            i = j;
        } else if matches!(lang, "python" | "java" | "typescript" | "javascript" | "kotlin" | "scala" | "swift") && c == b'@' && bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            let mut j = i + 1;
            while j < bytes.len() && (is_word(bytes[j]) || bytes[j] == b'.') {
                j += 1;
            }
            push_token(&mut out, i, j, "blue");
            i = j;
        } else if c.is_ascii_digit() && (i == 0 || !is_word(bytes[i - 1])) {
            let mut j = i;
            while j < bytes.len() && (is_word(bytes[j]) || bytes[j] == b'.') {
                j += 1;
            }
            push_token(&mut out, i, j, "orange");
            i = j;
        } else if is_word(c) && (i == 0 || !is_word(bytes[i - 1])) {
            let mut j = i;
            while j < bytes.len() && is_word(bytes[j]) {
                j += 1;
            }
            let w = &source[i..j];
            let keyword = if sql {
                SQL_KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(w))
                    || matches!(w.to_ascii_lowercase().as_str(), "true" | "false" | "null")
            } else {
                KEYWORDS.contains(&w)
            };
            if keyword {
                push_token(&mut out, i, j, "purple");
            } else if bytes.get(j) == Some(&b'(') || (lang == "rust" && bytes.get(j) == Some(&b'!')) {
                let stop = j + usize::from(bytes.get(j) == Some(&b'!'));
                push_token(&mut out, i, stop, "blue");
                i = stop;
                continue;
            }
            i = j;
        } else {
            i += source[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

const KEYWORDS: &[&str] = &[
    "abstract", "and", "as", "assert", "async", "auto", "await", "begin", "bool", "boolean",
    "break", "byte", "case", "catch", "char", "class", "const", "consteval", "constexpr",
    "constinit", "continue", "def", "default", "defer", "del", "delete", "do", "double", "dyn",
    "elif", "else", "end", "enum", "esac", "except", "export", "extends", "extern", "false",
    "False", "final", "finally", "float", "fn", "for", "from", "func", "function", "global",
    "go", "if", "impl", "import", "in", "inline", "instanceof", "int", "interface", "is", "lambda",
    "let", "local", "long", "loop", "match", "mod", "module", "mut", "namespace", "native", "new",
    "nil", "None", "nonlocal", "noexcept", "not", "null", "nullptr", "object", "operator", "or",
    "override", "package", "pass", "private", "protected", "pub", "public", "raise", "record",
    "ref", "register", "require", "restrict", "return", "sealed", "self", "Self", "short",
    "signed", "sizeof", "static", "strictfp", "struct", "super", "switch", "synchronized",
    "template", "then", "this", "throw", "throws", "trait", "transient", "True", "true", "try",
    "type", "typedef", "typeof", "undefined", "union", "unsafe", "unsigned", "use", "using", "val",
    "var", "virtual", "void", "volatile", "when", "where", "while", "with", "yield", "echo", "fi",
    "done", "fun", "and", "or", "not", "printf", "fmt",
];

const SQL_KEYWORDS: &[&str] = &[
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "join",
    "inner", "left", "right", "full", "outer", "cross", "on", "and", "or", "not", "order", "by",
    "group", "having", "limit", "offset", "union", "all", "distinct", "as", "on", "is", "in",
    "like", "between", "create", "table", "view", "index", "drop", "alter", "primary", "key",
    "foreign", "references", "default", "unique", "check", "constraint", "cascade", "returning",
    "with", "case", "when", "then", "else", "end", "asc", "desc", "exists", "if", "replace",
    "trigger", "begin", "commit", "rollback", "transaction", "grant", "revoke", "true", "false",
    "null",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn colored(source: &str, language: &str) -> Vec<(String, &'static str)> {
        tokens(source, language)
            .into_iter()
            .map(|(range, color)| (source[range].to_owned(), color))
            .collect()
    }

    fn has(source: &str, language: &str, text: &str, color: &str) -> bool {
        colored(source, language)
            .iter()
            .any(|(token, c)| token == text && *c == color)
    }

    #[test]
    fn diff_colours_added_removed_and_hunk_lines() {
        let source = "--- a.txt\n+++ b.txt\n@@ -1 +1 @@\n-old\n+new\n";
        assert!(has(source, "Diff", "--- a.txt", "gray"));
        assert!(has(source, "Diff", "+++ b.txt", "gray"));
        assert!(has(source, "Diff", "@@ -1 +1 @@", "blue"));
        assert!(has(source, "Diff", "-old", "red"));
        assert!(has(source, "Diff", "+new", "green"));
    }

    #[test]
    fn markup_colours_tags_attributes_strings_and_comments() {
        let source = "<div class=\"card\">hi</div><!-- note -->";
        assert!(has(source, "HTML", "div", "blue"));
        assert!(has(source, "HTML", "class", "orange"));
        assert!(has(source, "HTML", "\"card\"", "green"));
        assert!(has(source, "HTML", "<!-- note -->", "gray"));
    }

    #[test]
    fn markdown_colours_headings_code_links_and_emphasis() {
        let source = "# Title\n\nSome `code` and [link](https://x)\n\n**bold**";
        assert!(has(source, "Markdown", "# Title", "blue"));
        assert!(has(source, "Markdown", "`code`", "green"));
        assert!(has(source, "Markdown", "[link](https://x)", "blue"));
        assert!(has(source, "Markdown", "**", "orange"));
    }

    #[test]
    fn css_colours_selectors_properties_values_and_numbers() {
        let source = ".card { color: red; margin: 12px; }";
        assert!(has(source, "CSS", ".card", "orange"));
        assert!(has(source, "CSS", "color", "blue"));
        assert!(has(source, "CSS", "red", "green"));
        assert!(has(source, "CSS", "margin", "blue"));
        assert!(has(source, "CSS", "12px", "orange"));
    }

    #[test]
    fn generic_languages_colour_keywords_functions_strings_and_comments() {
        let source = "fn main() { let s = \"hi\"; // note\n}";
        assert!(has(source, "Rust", "fn", "purple"));
        assert!(has(source, "Rust", "main", "blue"));
        assert!(has(source, "Rust", "let", "purple"));
        assert!(has(source, "Rust", "\"hi\"", "green"));
        assert!(has(source, "Rust", "// note", "gray"));
        assert!(has("SELECT id FROM t WHERE name = 'x'", "SQL", "SELECT", "purple"));
        assert!(has("SELECT id FROM t WHERE name = 'x'", "SQL", "'x'", "green"));
    }

    #[test]
    fn highlight_keeps_text_and_lengths_aligned() {
        let mut segments = vec![Segment { text: "let x = 1;".into(), marks: Vec::new() }];
        let mut lengths = vec![10];
        highlight(&mut segments, &mut lengths, "Rust");
        assert_eq!(segments.iter().map(|s| s.text.len()).sum::<usize>(), 10);
        assert_eq!(lengths, segments.iter().map(|s| s.text.len()).collect::<Vec<_>>());
        assert!(segments.iter().any(|s| s.text == "let" && s.marks.contains(&Mark::Color("purple".into()))));
    }
}
