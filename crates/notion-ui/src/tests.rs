use super::*;
use crate::widgets::{MenuAction, menu_key};
use rune::Key;

#[test]
fn palette_resolves_every_annotation_in_both_appearances() {
    for dark in [false, true] {
        let p = Pal::new(dark);
        assert_eq!(p.selection.hex(), "#2383e224");
        assert_eq!(p.notion_color("default"), p.text);
        for name in &NOTION_COLORS[1..] {
            assert_ne!(p.notion_color(name), p.text);
            assert_eq!(p.notion_color(&format!("{name}_background")).a, 1.0);
        }
        assert_eq!(p.notion_color("unknown"), p.text);
        assert_eq!(p.notion_color("unknown_background").a, 0.0);
    }
}

#[test]
fn teal_maps_to_notions_green_for_text_and_background() {
    for dark in [false, true] {
        let p = Pal::new(dark);
        assert_eq!(p.notion_color("teal"), p.notion_color("green"));
        assert_eq!(p.notion_color("teal_background"), p.notion_color("green_background"));
        assert_ne!(p.notion_color("teal"), p.text);
        assert_eq!(p.notion_color("teal_background").a, 1.0);
        assert_eq!(p.color_pair("teal").text, p.color_pair("green").text);
        assert_eq!(p.color_pair("teal").background, p.color_pair("green").background);
    }
}

#[test]
fn menu_handles_empty_and_shortened_results() {
    assert_eq!(menu_key(&Key::Down, 8, 0), None);
    assert_eq!(menu_key(&Key::Escape, 0, 0), Some(MenuAction::Dismiss));
    assert_eq!(menu_key(&Key::Tab, 8, 2), Some(MenuAction::Choose(1)));
    assert_eq!(menu_key(&Key::Down, 8, 2), Some(MenuAction::Highlight(0)));
    assert_eq!(menu_key(&Key::Up, 0, 3), Some(MenuAction::Highlight(2)));
}

#[test]
fn deferred_text_flow_matches_the_previous_frame() {
    use rune::{Env, Runtime, col, text};
    let mut runtime = Runtime::new(
        (None, false),
        |_, _| {
            col()
                .padding(12.0)
                .child(text("sample").key("body").font(TextStyles::BODY).w(80.0))
                .child(text("example").key("protected").secure())
        },
        (140.0, 100.0),
        Env::new(false, 2.0),
    );
    runtime.frame(0.0);
    let presented = runtime.text_flow("body").unwrap();
    assert_eq!(presented.origin, [12.0, 12.0]);
    assert_eq!(presented.scale, 2.0);
    assert!(runtime.text_flow("protected").is_none());
    runtime.update(|_, tx| {
        tx.text_flow("body", |s: &mut (Option<usize>, bool), flow, _| {
            s.0 = flow.map(|p| p.layout.address());
        });
        tx.text_flow("absent", |s: &mut (Option<usize>, bool), flow, _| {
            s.1 = flow.is_none();
        });
    });
    runtime.frame(0.0);
    assert_eq!(runtime.state, (Some(presented.layout.address()), true));
}
