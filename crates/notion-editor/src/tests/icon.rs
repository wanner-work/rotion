//! Page icon: header icon, "Add icon", picker, undo.
use super::*;

fn tap(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.05);
}
fn icon(s: &State) -> Option<String> {
    s.records.block("page").unwrap().icon().map(str::to_owned)
}
fn with_icon(value: &str) -> Runtime<State> {
    let mut s = state();
    let mut page = s.records.get("block", "page").unwrap().value.clone();
    page["format"] = json!({"page_icon": value});
    s.records.insert(Pointer::block("page", "space"), Record::new(page, None));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}
fn committed_icon(s: &State) -> bool {
    s.editor.effects.iter().any(|e| matches!(e, EditorEffect::Commit { transactions, .. }
        if transactions.iter().flat_map(|t| &t.operations).any(|o| o.path == ["format"] && o.args.get("page_icon").is_some())))
}

#[test]
fn sections_group_like_notion_and_filter_by_name() {
    let all = crate::icon::sections("");
    let titles: Vec<_> = all.iter().map(|s| s.title).collect();
    assert_eq!(titles.first(), Some(&"People"));
    assert!(titles.contains(&"Animals and nature") && titles.contains(&"Flags"));
    assert_eq!(titles.iter().filter(|t| **t == "People").count(), 1, "smileys and people are one section");
    let found = crate::icon::sections("rocket");
    assert!(found[0].emoji.contains(&"🚀"));
    assert!(crate::icon::sections("no such emoji at all").is_empty());
    assert!(crate::icon::is_emoji(crate::icon::random_emoji(1.5)));
}

#[test]
fn custom_emoji_icon_is_an_image_not_text() {
    let custom = "notion://custom_emoji/0dd972c4-057d-413e-abaa-dfb4a161d119/18fb710a-2ac4-80e3-88d7-007a9c6ce4a4";
    assert!(crate::icon::is_image(custom) && !crate::icon::is_emoji(custom));
    let rt = with_icon(custom);
    assert!(rt.find("page-icon").is_some());
}

#[test]
fn add_icon_sets_a_random_emoji() {
    let mut rt = Runtime::new(state(), view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("page-icon").is_none());
    tap(&mut rt, "page-add-icon");
    let set = icon(&rt.state).expect("an icon");
    assert!(crate::icon::is_emoji(&set));
    assert!(committed_icon(&rt.state));
    assert!(rt.find("page-icon").is_some());
    assert!(rt.find("page-add-icon").is_none());
}

#[test]
fn picker_picks_filters_removes_and_undoes() {
    let mut rt = with_icon("🌻");
    tap(&mut rt, "page-icon");
    assert!(rt.state.editor.icon_picker.is_some());
    assert!(rt.find("icon-picker").is_some());
    for c in "rocket".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    assert_eq!(rt.state.editor.icon_picker.as_ref().unwrap().filter.text, "rocket");
    tap(&mut rt, "icon-emoji-🚀");
    assert_eq!(icon(&rt.state).as_deref(), Some("🚀"));
    assert!(rt.state.editor.icon_picker.is_none());
    assert!(committed_icon(&rt.state));
    // Undo works without a caret in the page.
    send(&mut rt, Key::Command('z'), Mods { cmd: true, ..Mods::default() });
    assert_eq!(icon(&rt.state).as_deref(), Some("🌻"));
    // Recently used comes first.
    assert_eq!(crate::icon::sections("")[0].title, "Recent");

    tap(&mut rt, "page-icon");
    tap(&mut rt, "icon-picker-remove");
    assert_eq!(icon(&rt.state), None);
    assert!(rt.find("page-add-icon").is_some());
}

#[test]
fn link_tab_sets_an_image_icon_and_escape_closes() {
    let mut rt = with_icon("🌻");
    tap(&mut rt, "page-icon");
    tap(&mut rt, "icon-picker-tab-Link");
    for c in "https://example.com/i.png".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(icon(&rt.state).as_deref(), Some("https://example.com/i.png"));
    tap(&mut rt, "page-icon");
    send(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.editor.icon_picker.is_none());
    assert_eq!(icon(&rt.state).as_deref(), Some("https://example.com/i.png"));
}

#[test]
fn read_only_pages_show_the_icon_without_controls() {
    let mut rt = with_icon("🌻");
    rt.state.env.read_only = true;
    rt.frame(0.1);
    tap(&mut rt, "page-icon");
    assert!(rt.state.editor.icon_picker.is_none());
    let mut rt = Runtime::new(state(), view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.state.env.read_only = true;
    rt.frame(0.0);
    assert!(rt.find("page-add-icon").is_none());
}
thread_local! {
    static LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
fn hooked_view(s: &State, cx: &mut Cx<State>) -> El {
    let env = EditorEnv { ctx: &s.env.ctx, toggles_open: &s.env.toggles_open, read_only: s.env.read_only };
    let hooks = EditorHooks {
        icon: Some(|_: &State, icon: &str, _: &str, size: f32, _: bool| {
            LOADED.with(|l| l.get()).then(|| rune::el().size(size, size).key(format!("img-{icon}")))
        }),
        ..EditorHooks::default()
    };
    s.editor.view_with_hooks(&s.records, &env, notion_ui::Pal::from_cx(cx), cx, lens, hooks)
}

#[test]
fn icons_tab_shows_notion_icons_in_the_chosen_colour() {
    let mut s = state();
    let mut page = s.records.get("block", "page").unwrap().value.clone();
    page["format"] = json!({"page_icon": "/icons/rocket_blue.svg"});
    s.records.insert(Pointer::block("page", "space"), Record::new(page, None));
    let mut rt = Runtime::new(s, hooked_view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    tap(&mut rt, "page-icon");
    // A Notion icon opens the Icons tab in its colour.
    let picker = rt.state.editor.icon_picker.clone().unwrap();
    assert_eq!((picker.tab, picker.color), (crate::icon::IconTab::Icons, "blue"));
    assert!(rt.find("notion-icon-123").is_some());
    assert!(rt.find("img-/icons/123_blue.svg").is_none());
    // Icons arriving later appear without reopening the picker.
    LOADED.with(|l| l.set(true));
    rt.invalidate(); // the host's icon poll marks state changed
    rt.frame(0.1);
    rt.frame(0.2);
    assert!(rt.find("img-/icons/123_blue.svg").is_some(), "loaded icons redraw in the grid");
    tap(&mut rt, "icon-color-red");
    assert!(rt.find("img-/icons/123_red.svg").is_some());
    for c in "rocket".chars() {
        send(&mut rt, Key::Text(c.to_string()), Mods::default());
    }
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(icon(&rt.state).as_deref(), Some("/icons/rocket_red.svg"));
    assert_eq!(crate::icon::parse_notion_icon("/icons/arrow-right_lightgray.svg?mode=dark"), Some(("arrow-right", "lightgray")));
    assert_eq!(crate::icon::icon_sections("")[0], ("Recent", vec!["rocket"]));
}
