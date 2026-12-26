//! Slash command catalog and fuzzy filtering.
#[derive(Clone, Debug)]
pub(crate) struct Slash {
    pub block: String,
    pub start: usize,
    pub end: usize,
    pub query: String,
    pub selected: usize,
}
#[derive(Clone, Copy)]
pub(crate) struct Command {
    pub title: &'static str,
    pub kind: &'static str,
    pub aliases: &'static str,
}
impl Command {
    /// The Lucide static and short description shown in the slash menu.
    pub fn presentation(self) -> (&'static rune::Icon, &'static str) {
        use notion_ui::icons as i;
        match self.kind {
            "text" => (&i::TYPE, "Just start writing with plain text."),
            "header" => (&i::HEADING_1, "Big section heading.  ⌘⌥1"),
            "sub_header" => (&i::HEADING_2, "Medium section heading.  ⌘⌥2"),
            "sub_sub_header" => (&i::HEADING_3, "Small section heading.  ⌘⌥3"),
            "header_4" => (&i::HEADING_4, "Smallest section heading."),
            "bulleted_list" => (&i::LIST, "Create a simple bulleted list."),
            "numbered_list" => (&i::LIST_ORDERED, "Create a numbered list."),
            "to_do" => (&i::SQUARE_CHECK, "Track tasks with a to-do list."),
            "toggle_header" | "toggle_sub_header" | "toggle_sub_sub_header" | "toggle_header_4" => {
                (&i::CHEVRON_RIGHT, "Hide content inside a heading.")
            }
            "transclusion_container" => (&i::COPY, "Sync content across pages."),
            "toggle" => (&i::CHEVRON_RIGHT, "Hide content inside a toggle."),
            "quote" => (&i::QUOTE, "Capture a quote."),
            "code" => (&i::CODE, "Capture a code snippet."),
            "callout" => (&i::LIGHTBULB, "Make writing stand out."),
            "divider" => (&i::MINUS, "Visually divide blocks."),
            "page" => (&i::FILE_TEXT, "Create a sub-page."),
            "image" => (&i::IMAGE, "Upload an image."),
            "file" => (&i::FILE, "Upload a file."),
            "video" => (&i::FILE_VIDEO, "Upload a video."),
            "audio" => (&i::FILE_AUDIO, "Upload an audio file."),
            "equation" => (&i::SIGMA, "Display a standalone math equation."),
            "table" => (&i::TABLE, "Create a simple table."),
            "table_of_contents" => (&i::LIST, "List the headings on this page."),
            "columns_2" => (&i::COLUMNS_2, "Create a 2-column layout."),
            "columns_3" => (&i::COLUMNS_2, "Create a 3-column layout."),
            "columns_4" => (&i::COLUMNS_2, "Create a 4-column layout."),
            "columns_5" => (&i::COLUMNS_2, "Create a 5-column layout."),
            _ => (&i::TYPE, ""),
        }
    }
}
pub(crate) const COMMANDS: &[Command] = &[
    Command {
        title: "Text",
        kind: "text",
        aliases: "text paragraph plain",
    },
    Command {
        title: "Heading 1",
        kind: "header",
        aliases: "heading 1 h1",
    },
    Command {
        title: "Heading 2",
        kind: "sub_header",
        aliases: "heading 2 h2",
    },
    Command {
        title: "Heading 3",
        kind: "sub_sub_header",
        aliases: "heading 3 h3",
    },
    Command {
        title: "Heading 4",
        kind: "header_4",
        aliases: "heading 4 h4",
    },
    Command {
        title: "Bulleted list",
        kind: "bulleted_list",
        aliases: "bullet bulleted list ul",
    },
    Command {
        title: "Numbered list",
        kind: "numbered_list",
        aliases: "number numbered list ol",
    },
    Command {
        title: "To-do list",
        kind: "to_do",
        aliases: "todo to-do task checkbox",
    },
    Command {
        title: "Toggle list",
        kind: "toggle",
        aliases: "toggle disclosure",
    },
    Command {
        title: "Toggle heading 1",
        kind: "toggle_header",
        aliases: "toggle heading 1 toggleh1",
    },
    Command {
        title: "Toggle heading 2",
        kind: "toggle_sub_header",
        aliases: "toggle heading 2 toggleh2",
    },
    Command {
        title: "Toggle heading 3",
        kind: "toggle_sub_sub_header",
        aliases: "toggle heading 3 toggleh3",
    },
    Command {
        title: "Toggle heading 4",
        kind: "toggle_header_4",
        aliases: "toggle heading 4 toggleh4",
    },
    Command {
        title: "Synced block",
        kind: "transclusion_container",
        aliases: "synced sync transclusion",
    },
    Command {
        title: "Quote",
        kind: "quote",
        aliases: "quote",
    },
    Command {
        title: "Code",
        kind: "code",
        aliases: "code programming",
    },
    Command {
        title: "Callout",
        kind: "callout",
        aliases: "callout",
    },
    Command {
        title: "Block equation",
        kind: "equation",
        aliases: "equation math tex latex formula",
    },
    Command {
        title: "Divider",
        kind: "divider",
        aliases: "divider hr",
    },
    Command {
        title: "Page",
        kind: "page",
        aliases: "page subpage",
    },
    Command { title: "Image", kind: "image", aliases: "image picture photo bild" },
    Command { title: "File", kind: "file", aliases: "file attachment upload datei" },
    Command { title: "Video", kind: "video", aliases: "video movie clip film mp4" },
    Command { title: "Audio", kind: "audio", aliases: "audio music sound recording mp3" },
    Command {
        title: "Table",
        kind: "table",
        aliases: "table grid simple",
    },
    Command {
        title: "Table of contents",
        kind: "table_of_contents",
        aliases: "toc contents outline table of contents",
    },
    Command {
        title: "2 columns",
        kind: "columns_2",
        aliases: "column columns layout two",
    },
    Command {
        title: "3 columns",
        kind: "columns_3",
        aliases: "column columns layout three",
    },
    Command {
        title: "4 columns",
        kind: "columns_4",
        aliases: "column columns layout four",
    },
    Command {
        title: "5 columns",
        kind: "columns_5",
        aliases: "column columns layout five",
    },
];
/// Reuse the command names in the selection toolbar, including toggle headings.
pub(crate) fn block_title(kind: &str, toggleable: bool) -> &'static str {
    if kind == "page_title" {
        return "Page title";
    }
    let kind = match (kind, toggleable) {
        ("header", true) => "toggle_header",
        ("sub_header", true) => "toggle_sub_header",
        ("sub_sub_header", true) => "toggle_sub_sub_header",
        ("header_4", true) => "toggle_header_4",
        _ => kind,
    };
    COMMANDS
        .iter()
        .find(|c| c.kind == kind)
        .map_or("Block", |c| c.title)
}

/// Rank visible names before aliases without discarding weaker matches.
/// Short queries also find letters inside a name; fuzzy matching needs three characters.
pub(crate) fn matches(query: &str) -> Vec<Command> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return COMMANDS.to_vec();
    }
    let mut matches: Vec<_> = COMMANDS
        .iter()
        .copied()
        .filter_map(|command| {
            let title = command.title.to_lowercase();
            let words: Vec<_> = title
                .split_whitespace()
                .chain(command.aliases.split_whitespace())
                .collect();
            // A bare number ("/2") means the heading level first: "Heading 2" and
            // "Toggle heading 2" end with it, ahead of "2 columns".
            let level = query.chars().all(|c| c.is_ascii_digit())
                && title.split_whitespace().last() == Some(query.as_str());
            let rank = if title == query || level {
                0
            } else if title.starts_with(&query) {
                1
            } else if title.split_whitespace().any(|w| w.starts_with(&query)) {
                2
            } else if title.contains(&query) {
                3
            } else if command.aliases.split_whitespace().any(|w| w == query) {
                4
            } else if command
                .aliases
                .split_whitespace()
                .any(|w| w.starts_with(&query))
            {
                5
            } else if command
                .aliases
                .split_whitespace()
                .any(|w| w.contains(&query))
            {
                6
            } else if query.contains(' ')
                && query
                    .split_whitespace()
                    .all(|q| words.iter().any(|w| w.starts_with(q)))
            {
                7
            } else if query.chars().count() >= 3
                && !query.contains(' ')
                && words.iter().any(|word| {
                    let mut chars = word.chars();
                    query.chars().all(|c| chars.by_ref().any(|w| w == c))
                })
            {
                8
            } else {
                return None;
            };
            Some((rank, command))
        })
        .collect();
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, command)| command).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_titles_rank_before_aliases() {
        assert_eq!(matches("p")[0].kind, "page");
        assert!(matches("p").iter().any(|c| c.kind == "text"));
        assert!(matches("p").iter().any(|c| c.kind == "code"));
        assert_eq!(
            matches("page").iter().map(|c| c.kind).collect::<Vec<_>>(),
            ["page"]
        );
        assert_eq!(matches("text")[0].kind, "text");
        assert_eq!(matches("table")[0].kind, "table");
        assert_eq!(matches("h1")[0].kind, "header");
        assert_eq!(matches("paragraph")[0].kind, "text");
        assert_eq!(matches("  PAGE ")[0].kind, "page");
    }
    #[test]
    fn all_letters_keep_name_substrings_and_rank_name_prefixes_first() {
        for letter in 'a'..='z' {
            let query = letter.to_string();
            let results = matches(&query);
            for command in COMMANDS
                .iter()
                .filter(|c| c.title.to_lowercase().contains(&query))
            {
                assert!(
                    results.iter().any(|c| c.kind == command.kind),
                    "{query}: missing {}",
                    command.title
                );
            }
            if COMMANDS
                .iter()
                .any(|c| c.title.to_lowercase().starts_with(&query))
            {
                assert!(
                    results[0].title.to_lowercase().starts_with(&query),
                    "{query}: expected a name prefix first"
                );
            }
        }
        let results = matches("a");
        let table = results.iter().position(|c| c.kind == "table").unwrap();
        let text = results.iter().position(|c| c.kind == "text").unwrap();
        assert!(table < text, "a visible name match ranks above an alias");
        assert_eq!(matches("t")[0].kind, "text");
        assert_eq!(matches("c")[0].kind, "code");
        assert_eq!(matches("h")[0].kind, "header");
        assert!(matches("ad").iter().any(|c| c.kind == "header"));
        assert_eq!(matches("").len(), COMMANDS.len());
        assert!(!matches("toggle h").is_empty());
        assert!(matches("zzzz").is_empty());
    }
    #[test]
    fn numbers_suggest_headings_before_columns() {
        let kinds = |q| matches(q).iter().map(|c| c.kind).collect::<Vec<_>>();
        assert_eq!(kinds("1")[..2], ["header", "toggle_header"]);
        assert_eq!(kinds("2")[..3], ["sub_header", "toggle_sub_header", "columns_2"]);
        assert_eq!(kinds("3")[..3], ["sub_sub_header", "toggle_sub_sub_header", "columns_3"]);
        assert_eq!(kinds("4")[..3], ["header_4", "toggle_header_4", "columns_4"]);
        assert_eq!(kinds("5")[0], "columns_5");
    }
    #[test]
    fn toolbar_names_the_actual_block() {
        assert_eq!(block_title("bulleted_list", false), "Bulleted list");
        assert_eq!(block_title("header", false), "Heading 1");
        assert_eq!(block_title("header", true), "Toggle heading 1");
        assert_eq!(block_title("page_title", false), "Page title");
    }
}

#[cfg(test)]
mod heading_icon_tests {
    #[test]
    fn heading_four_uses_its_own_icon() {
        let command = super::COMMANDS.iter().find(|c| c.kind == "header_4").unwrap();
        assert_eq!(command.presentation().0.name, "lucide-heading-4");
    }
}
