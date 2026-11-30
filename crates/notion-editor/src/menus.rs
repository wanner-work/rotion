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
        title: "Divider",
        kind: "divider",
        aliases: "divider hr",
    },
    Command {
        title: "Page",
        kind: "page",
        aliases: "page subpage",
    },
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
            command.aliases.split_whitespace().any(|word| {
                let mut chars = word.chars();
                query.chars().all(|c| chars.by_ref().any(|w| w == c))
            })
        })
        .collect()
}
