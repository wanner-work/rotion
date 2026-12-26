//! Page icons: the picker state, the emoji catalogue and the edits (Notion's
//! "Add icon" / icon picker on the page header).
use crate::EditorMut;
use notion_model::actions;
use std::cell::RefCell;

/// Emoji added after this Unicode version may not be in the system emoji font yet.
const NEWEST: emojis::UnicodeVersion = emojis::UnicodeVersion::new(15, 0);
/// Recently picked emoji, most recent first (per app session, shared by all pages).
const RECENT_MAX: usize = 24;
thread_local! {
    static RECENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Recently picked Notion icons (names) and the last colour, like Notion's Icons tab.
    static RECENT_ICONS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static LAST_COLOR: RefCell<&'static str> = const { RefCell::new("gray") };
}

/// Notion's icon colours: name in the URL, swatch in light and dark mode (as notion.so draws them).
pub(crate) const COLORS: &[(&str, u32, u32)] = &[
    ("gray", 0x55534E, 0xD3D3D3),
    ("lightgray", 0xA6A299, 0x7F7F7F),
    ("brown", 0x9F6B53, 0xAA755F),
    ("yellow", 0xCB912F, 0xCA8E1B),
    ("orange", 0xD9730D, 0xD87620),
    ("green", 0x448361, 0x2D9964),
    ("blue", 0x337EA9, 0x2E7CD1),
    ("purple", 0x9065B0, 0x8D5BC1),
    ("pink", 0xC14C8A, 0xC94079),
    ("red", 0xD44C47, 0xCD4945),
];

/// A built-in Notion icon as stored in `page_icon`.
pub(crate) fn notion_icon(name: &str, color: &str) -> String {
    format!("/icons/{name}_{color}.svg")
}
/// `/icons/rocket_blue.svg` → (`rocket`, `blue`).
pub(crate) fn parse_notion_icon(icon: &str) -> Option<(&str, &'static str)> {
    let stem = icon.strip_prefix("/icons/")?.split('?').next()?.strip_suffix(".svg")?;
    let (name, color) = stem.rsplit_once('_')?;
    let color = COLORS.iter().map(|c| c.0).find(|c| *c == color)?;
    Some((name, color))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IconTab {
    Emoji,
    Icons,
    Link,
}

#[derive(Clone, Debug)]
pub(crate) struct IconPicker {
    /// The page whose icon is being picked.
    pub block: String,
    pub tab: IconTab,
    pub filter: rune_edit::TextEdit,
    pub link: rune_edit::TextEdit,
    /// The colour the Icons tab shows and sets.
    pub color: &'static str,
}
impl IconPicker {
    /// Opens on the tab of the current icon: a Notion icon opens Icons in its colour.
    pub fn new(block: &str, current: Option<&str>) -> Self {
        let notion = current.and_then(parse_notion_icon);
        Self {
            block: block.to_owned(),
            tab: if notion.is_some() { IconTab::Icons } else { IconTab::Emoji },
            filter: rune_edit::TextEdit::new(""),
            link: rune_edit::TextEdit::new(""),
            color: notion.map(|n| n.1).unwrap_or_else(|| LAST_COLOR.with(|c| *c.borrow())),
        }
    }
}

/// The Icons tab's sections (names): Recent and all icons, or the matches for `query`
/// (every word must appear in the name; `-` counts as a space).
pub(crate) fn icon_sections(query: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let all = crate::notion_icons::NAMES;
    if !words.is_empty() {
        let found: Vec<&'static str> = all.iter().copied().filter(|n| words.iter().all(|w| n.contains(w.replace(' ', "-").as_str()))).collect();
        return if found.is_empty() { Vec::new() } else { vec![("Results", found)] };
    }
    let mut out = Vec::new();
    let recent: Vec<&'static str> = RECENT_ICONS.with(|r| r.borrow().iter().filter_map(|n| all.iter().copied().find(|a| a == n)).collect());
    if !recent.is_empty() {
        out.push(("Recent", recent));
    }
    out.push(("Icons", all.to_vec()));
    out
}

fn mix(seed: f64) -> u64 {
    let mut x = seed.to_bits() ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^ (x >> 33)
}

/// A random Notion icon in `color`.
pub(crate) fn random_notion_icon(seed: f64, color: &str) -> String {
    let names = crate::notion_icons::NAMES;
    notion_icon(names[(mix(seed) % names.len() as u64) as usize], color)
}

/// How a stored `page_icon` is drawn: as text (an emoji) or as an image the host loads.
pub(crate) fn is_emoji(icon: &str) -> bool {
    !icon.is_empty() && !is_image(icon)
}
pub(crate) fn is_image(icon: &str) -> bool {
    // `notion://custom_emoji/<space>/<emoji>`: a workspace's custom emoji, an image the host
    // resolves (any other `notion://` reference also stays out of the text).
    icon.starts_with("http://")
        || icon.starts_with("https://")
        || icon.starts_with('/')
        || icon.starts_with("attachment:")
        || icon.starts_with("notion://")
}

/// One titled group of the picker grid.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub title: &'static str,
    pub emoji: Vec<&'static str>,
}

fn group_title(group: emojis::Group) -> &'static str {
    use emojis::Group as G;
    match group {
        G::SmileysAndEmotion | G::PeopleAndBody => "People",
        G::AnimalsAndNature => "Animals and nature",
        G::FoodAndDrink => "Food and drink",
        G::Activities => "Activity",
        G::TravelAndPlaces => "Travel and places",
        G::Objects => "Objects",
        G::Symbols => "Symbols",
        G::Flags => "Flags",
    }
}

fn catalogue() -> impl Iterator<Item = &'static emojis::Emoji> {
    emojis::iter().filter(|e| e.unicode_version() <= NEWEST)
}

/// The picker's sections: Recent and Notion's categories, or the matches for `query`
/// (every word must appear in the emoji's name or one of its shortcodes).
pub(crate) fn sections(query: &str) -> Vec<Section> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if !words.is_empty() {
        let found: Vec<&'static str> = catalogue()
            .filter(|e| {
                let name = e.name().to_lowercase();
                words.iter().all(|w| name.contains(w.as_str()) || e.shortcodes().any(|s| s.contains(w.as_str())))
            })
            .map(|e| e.as_str())
            .collect();
        return if found.is_empty() { Vec::new() } else { vec![Section { title: "Results", emoji: found }] };
    }
    let mut out: Vec<Section> = Vec::new();
    let recent = RECENT.with(|r| r.borrow().clone());
    if !recent.is_empty() {
        out.push(Section {
            title: "Recent",
            emoji: recent.iter().filter_map(|s| emojis::get(s)).map(|e| e.as_str()).collect(),
        });
    }
    for emoji in catalogue() {
        let title = group_title(emoji.group());
        match out.last_mut() {
            Some(section) if section.title == title => section.emoji.push(emoji.as_str()),
            _ => out.push(Section { title, emoji: vec![emoji.as_str()] }),
        }
    }
    out
}

/// A random emoji, like Notion's "Add icon" and the picker's Random button (no flags,
/// nothing too new for the system font).
pub(crate) fn random_emoji(seed: f64) -> &'static str {
    let pool: Vec<&'static str> = catalogue()
        .filter(|e| !matches!(e.group(), emojis::Group::Flags | emojis::Group::Symbols))
        .map(|e| e.as_str())
        .collect();
    pool[(mix(seed) % pool.len() as u64) as usize]
}

fn remember(icon: &str) {
    if let Some((name, color)) = parse_notion_icon(icon) {
        LAST_COLOR.with(|c| *c.borrow_mut() = color);
        RECENT_ICONS.with(|r| {
            let mut r = r.borrow_mut();
            r.retain(|n| n != name);
            r.insert(0, name.to_owned());
            r.truncate(RECENT_MAX);
        });
        return;
    }
    if !is_emoji(icon) {
        return;
    }
    RECENT.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|e| e != icon);
        r.insert(0, icon.to_owned());
        r.truncate(RECENT_MAX);
    });
}

/// Set (or with `None` remove) the icon of `page`, undoable, and close the picker.
pub(crate) fn set_icon(mut state: EditorMut<'_>, page: &str, icon: Option<&str>, now: f64) {
    state.editor.icon_picker = None;
    if state.env.read_only {
        return;
    }
    if state.records.block(page).and_then(|b| b.icon()) == icon {
        return;
    }
    if let Some(icon) = icon {
        remember(icon);
    }
    let action = actions::set_page_icon(state.records, &state.env.ctx, page, icon);
    crate::input::run_action(&mut state, action, now);
}

/// "Add icon": a random emoji at once, like Notion; click it to choose another.
pub(crate) fn add_random(state: EditorMut<'_>, page: &str, now: f64) {
    set_icon(state, page, Some(random_emoji(now)), now);
}

/// The Link tab's Submit: an image URL as the icon.
pub(crate) fn submit_link(mut state: EditorMut<'_>, now: f64) {
    let Some(picker) = state.editor.icon_picker.clone() else { return };
    let url = picker.link.text.trim().to_owned();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        state.editor.effects.push(crate::EditorEffect::Toast("Paste a link to an image (https://…)".into()));
        return;
    }
    set_icon(state.reborrow(), &picker.block, Some(&url), now);
}

/// Enter in the filter: the first match.
pub(crate) fn pick_first(state: EditorMut<'_>, now: f64) {
    let Some(picker) = state.editor.icon_picker.clone() else { return };
    if picker.tab == IconTab::Icons {
        if let Some(name) = icon_sections(&picker.filter.text).into_iter().flat_map(|s| s.1).next() {
            set_icon(state, &picker.block, Some(&notion_icon(name, picker.color)), now);
        }
        return;
    }
    let first = sections(&picker.filter.text).into_iter().flat_map(|s| s.emoji).next();
    if let Some(emoji) = first {
        set_icon(state, &picker.block, Some(emoji), now);
    }
}