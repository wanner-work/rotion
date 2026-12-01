//! Run with --snap gallery.png --theme light (or dark).
use notion_ui::{Pal, TextStyles as T, icons, widgets::*};
use rune::{App, AppSpec, Cx, El, Icon, TextEdit, Tx, col, el, icon, row, text};

const PAGES: [&str; 3] = ["Field notes", "Reading list", "Project index"];
const BLOCKS: [(&str, &Icon, &str); 4] = [
    ("Text", &icons::TYPE, "/text"),
    ("Heading 1", &icons::HEADING_1, "/h1"),
    ("To-do list", &icons::SQUARE_CHECK, "/todo"),
    ("Quote", &icons::QUOTE, "/quote"),
];
struct Gallery {
    page: usize,
    expanded: bool,
    menu: bool,
    active: usize,
    query: TextEdit,
    notice: Option<String>,
}
impl Gallery {
    fn new() -> Self {
        Self {
            page: 0,
            expanded: true,
            menu: true,
            active: 1,
            query: TextEdit::new(""),
            notice: Some("All changes saved locally".into()),
        }
    }
    fn results(&self) -> Vec<usize> {
        let query = self.query.text.to_lowercase();
        BLOCKS
            .iter()
            .enumerate()
            .filter(|(_, (title, _, alias))| {
                title.to_lowercase().contains(&query) || alias.contains(&query)
            })
            .map(|(i, _)| i)
            .collect()
    }
    fn show_menu(&mut self, tx: &mut Tx) {
        self.menu = true;
        self.query = TextEdit::new("");
        self.active = 0;
        tx.focus("filter", true);
    }
    fn action(&mut self, action: MenuAction, tx: &mut Tx) {
        match action {
            MenuAction::Highlight(at) => self.active = at,
            MenuAction::Choose(at) => {
                if let Some(index) = self.results().get(at) {
                    self.notice = Some(format!("Selected “{}”", BLOCKS[*index].0));
                }
                self.menu = false;
                tx.focus("add-block", true);
            }
            MenuAction::Dismiss => {
                self.menu = false;
                tx.focus("add-block", true);
            }
        }
        tx.instant();
    }
}

fn label(p: &Pal, value: &str) -> El {
    text(value).font(T::CHROME_SMALL).color(p.text_muted)
}

fn sidebar(s: &Gallery, p: &Pal) -> El {
    let workspace = row()
        .center_y()
        .h(47.0)
        .gap(9.0)
        .px(8.0)
        .child(
            row()
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .fill(p.text)
                .child(text("R").font(T::CHROME_MEDIUM).color(p.bg)),
        )
        .child(text("Rune Studio").font(T::CHROME_LARGE).color(p.text));
    let search = row()
        .center_y()
        .h(30.0)
        .gap(8.0)
        .px(9.0)
        .radius(6.0)
        .hover_fill(p.hover)
        .on_press_tx(Gallery::show_menu)
        .child(icons::ic(&icons::SEARCH, 15.0, p.text_muted))
        .child(
            text("Block library")
                .font(T::CHROME)
                .color(p.text_muted)
                .grow(1.0),
        )
        .child(kbd(p, "⌘ /"));
    let mut side = col()
        .w(212.0)
        .h_full()
        .px(9.0)
        .fill(p.sidebar_bg)
        .border_sides([0.0, 1.0, 0.0, 0.0], p.border)
        .child(workspace)
        .child(search)
        .child(label(p, "Private").pl(9.0).pt(28.0).pb(6.0));
    for (i, title) in PAGES.iter().enumerate() {
        if i == 1 && !s.expanded {
            continue;
        }
        let action = icon_button(
            p,
            "Insert block",
            icons::ic(&icons::PLUS, 14.0, p.text_muted),
            Gallery::show_menu,
        );
        let item = SidebarRow {
            title,
            title_loading: false,
            depth: usize::from(i == 1),
            selected: i == s.page,
            icon: icons::ic(&icons::FILE_TEXT, 16.0, p.text_muted),
            chevron: (i == 0)
                .then(|| disclosure(p, s.expanded, |s: &mut Gallery, _| s.expanded = !s.expanded)),
            actions: Some(action),
        };
        side = side.child(
            sidebar_row(p, item, move |s: &mut Gallery, _| s.page = i).key(format!("page-{i}")),
        );
    }
    side.child(el().grow(1.0)).child(
        row()
            .h(44.0)
            .px(9.0)
            .center_y()
            .gap(7.0)
            .child(el().size(6.0, 6.0).radius(3.0).fill(p.success))
            .child(label(p, "Local workspace")),
    )
}

fn insert_menu(s: &Gallery, p: &Pal) -> El {
    let items = s
        .results()
        .into_iter()
        .map(|i| {
            let (title, glyph, hint) = BLOCKS[i];
            MenuItem {
                id: title,
                title,
                hint: Some(hint),
                icon: Some(
                    row()
                        .size(24.0, 23.0)
                        .radius(4.0)
                        .border(1.0, p.border)
                        .center()
                        .child(icon(glyph, 15.0).color(p.text_muted)),
                ),
            }
        })
        .collect();
    let field = input(p, &s.query, "Filter blocks…")
        .key("filter")
        .on_edit(|s: &mut Gallery| &mut s.query)
        .on_key_preview(|s: &mut Gallery, e, tx| {
            if let Some(action) = menu_key(&e.key, s.active, s.results().len()) {
                s.action(action, tx);
                true
            } else {
                false
            }
        });
    popover(p)
        .w(249.0)
        .child(
            col()
                .px(4.0)
                .pt(3.0)
                .gap(8.0)
                .pb(6.0)
                .child(field)
                .child(label(p, "Basic blocks").pl(3.0)),
        )
        .child(menu_list(p, items, s.active, Gallery::action))
}

/// A labelled grid of every icon in the vended Lucide set.
fn icon_grid(p: &Pal) -> El {
    let caption = rune::TextStyle::new(9.0, 440.0).family(rune::tok::Family::Named("Inter"));
    let mut grid = col().gap(10.0);
    for chunk in icons::ALL.chunks(8) {
        let mut line = row().gap(2.0);
        for (name, static_icon) in chunk {
            line = line.child(
                col()
                    .key(format!("icon-{name}"))
                    .size(64.0, 42.0)
                    .center()
                    .gap(3.0)
                    .radius(5.0)
                    .hover_fill(p.hover)
                    .help(*name)
                    .child(icon(*static_icon, 18.0).color(p.text_muted))
                    .child(
                        text(name.to_lowercase().replace('_', "-"))
                            .font(caption)
                            .color(p.text_faint)
                            .truncate(),
                    ),
            );
        }
        grid = grid.child(line);
    }
    col()
        .pt(16.0)
        .gap(8.0)
        .child(label(p, "ICONS · LUCIDE 1.84 · STROKE 1.75"))
        .child(grid)
}

fn page(s: &Gallery, p: &Pal) -> El {
    let tab_bar = row()
        .h(46.0)
        .px(10.0)
        .center_y()
        .gap(4.0)
        .fill(p.sidebar_bg)
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .children(PAGES.iter().enumerate().map(|(i, title)| {
            tab_item(p, title, s.page == i, move |s: &mut Gallery, _| s.page = i)
        }));
    let details = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .child(text("Page details").font(T::H3).color(p.text))
        .child(label(p, "Collection").pt(5.0))
        .child(
            row()
                .gap(5.0)
                .child(pill(p, "Research", "blue"))
                .child(pill(p, "Writing", "purple")),
        )
        .child(label(p, "Status").pt(2.0))
        .child(pill(p, "In progress", "green"));
    let add = icon_button(
        p,
        "Insert block",
        icons::ic(&icons::PLUS, 16.0, p.text_muted),
        Gallery::show_menu,
    )
    .key("add-block")
    .border(1.0, p.border);
    let mut tools = row().items_start().gap(24.0).child(details);
    if s.menu {
        tools = tools.child(insert_menu(s, p));
    }
    let description = [
        "A working notebook for observations, references, and ideas.",
        "Books, essays, and papers to return to.",
        "An overview of ongoing work across the studio.",
    ][s.page];
    let body = col()
        .px(44.0)
        .pt(39.0)
        .gap(9.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(icons::ic(&icons::FILE_TEXT, 15.0, p.text_muted))
                .child(label(p, "Studio notebook   /   Private")),
        )
        .child(text(PAGES[s.page]).font(T::TITLE).color(p.text))
        .child(text(description).font(T::BODY).color(p.text_muted).wrap())
        .child(icon_grid(p))
        .child(
            row()
                .mt(13.0)
                .pl(14.0)
                .py(1.0)
                .border_sides([0.0, 0.0, 0.0, 3.0], p.text_muted)
                .child(
                    text("Write it down while it’s fresh.")
                        .font(T::QUOTE)
                        .color(p.text),
                ),
        )
        .child(
            row()
                .mt(15.0)
                .h(29.0)
                .center_y()
                .child(label(p, "WORKSPACE TOOLS").grow(1.0))
                .child(add),
        )
        .child(el().h(1.0).fill(p.border))
        .child(tools.pt(4.0));
    let mut main = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(p.bg)
        .child(tab_bar)
        .child(
            col()
                .grow(1.0)
                .min_h(0.0)
                .scroll(Default::default())
                .child(body),
        );
    if let Some(message) = &s.notice {
        let dismiss = icon_button(
            p,
            "Dismiss",
            icons::ic(&icons::X, 14.0, p.text_muted),
            |s: &mut Gallery, _| s.notice = None,
        );
        main = main.child(row().justify_end().pr(18.0).pb(15.0).child(toast(
            p,
            message,
            Some(dismiss),
        )));
    }
    main
}

fn view(s: &Gallery, cx: &mut Cx<Gallery>) -> El {
    let p = Pal::from_cx(cx);
    row()
        .w_full()
        .h_full()
        .fill(p.bg)
        .child(sidebar(s, p))
        .child(page(s, p))
}

fn main() {
    let spec = AppSpec {
        fonts: notion_ui::style::CHROME_FONTS,
        min_size: Some((700.0, 460.0)),
        on_key: Some(|s: &mut Gallery, e, tx| {
            if e.is_command('/') {
                s.show_menu(tx);
                true
            } else {
                false
            }
        }),
        ..AppSpec::new("Notion Rune · Gallery", (900.0, 600.0), Gallery::new, view)
    };
    App::new(spec).srgb_blend(true).run();
}
