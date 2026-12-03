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
            "header_4" => (&i::TYPE, "Smallest section heading."),
            "bulleted_list" => (&i::LIST, "Create a simple bulleted list."),
            "numbered_list" => (&i::LIST_ORDERED, "Create a numbered list."),
            "to_do" => (&i::SQUARE_CHECK, "Track tasks with a to-do list."),
            "toggle_header" | "toggle_sub_header" | "toggle_sub_sub_header" | "toggle_header_4" => (&i::CHEVRON_RIGHT, "Hide content inside a heading."),
            "transclusion_container" => (&i::COPY, "Sync content across pages."),
            "toggle" => (&i::CHEVRON_RIGHT, "Hide content inside a toggle."),
            "quote" => (&i::QUOTE, "Capture a quote."),
            "code" => (&i::CODE, "Capture a code snippet."),
            "callout" => (&i::LIGHTBULB, "Make writing stand out."),
            "divider" => (&i::MINUS, "Visually divide blocks."),
            "page" => (&i::FILE_TEXT, "Create a sub-page."),
            "equation" => (&i::SIGMA, "Display a standalone math equation."),
            "table" => (&i::TABLE, "Create a simple table."),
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
    Command { title: "Toggle heading 1", kind: "toggle_header", aliases: "toggle heading 1 toggleh1" },
    Command { title: "Toggle heading 2", kind: "toggle_sub_header", aliases: "toggle heading 2 toggleh2" },
    Command { title: "Toggle heading 3", kind: "toggle_sub_sub_header", aliases: "toggle heading 3 toggleh3" },
    Command { title: "Toggle heading 4", kind: "toggle_header_4", aliases: "toggle heading 4 toggleh4" },
    Command { title: "Synced block", kind: "transclusion_container", aliases: "synced sync transclusion" },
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
    Command { title: "Block equation", kind: "equation", aliases: "equation math tex latex formula" },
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
    Command { title: "Table", kind: "table", aliases: "table grid simple" },
];
pub(crate) fn matches(query: &str) -> Vec<Command> {
    let query = query.to_lowercase();
    COMMANDS
        .iter()
        .copied()
        .filter(|command| {
            if query.is_empty() {
                return true;
            }
            if query.contains(' ') { return query.split_whitespace().all(|q| format!("{} {}", command.title.to_lowercase(), command.aliases).contains(q)); }
            command.aliases.split_whitespace().any(|word| {
                let mut chars = word.chars();
                query.chars().all(|c| chars.by_ref().any(|w| w == c))
            })
        })
        .collect()
}
