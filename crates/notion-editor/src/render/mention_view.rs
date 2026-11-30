//! Inline mention search popup.
use super::*;
pub(super) fn wrap<S: 'static>(
    content: El,
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    mention: &Option<crate::mention::MentionMenu>,
) -> El {
    let Some(menu) = mention.as_ref().filter(|m| m.block == r.id) else {
        return content;
    };
    let mut panel = col()
        .key("mention-menu")
        .absolute(0.0, 30.0)
        .w(300.0)
        .padding(5.0)
        .radius(6.0)
        .fill(p.bg)
        .border(1.0, p.border)
        .shadow(3.0, 12.0, p.shadow)
        .raise()
        .child(
            text("Mention a page, person, or date")
                .font(T::CHROME_SMALL)
                .color(p.text_muted)
                .px(8.0)
                .py(5.0),
        );
    for (index, result) in menu
        .results
        .iter()
        .enumerate()
        .skip(menu.selected.saturating_sub(5))
        .take(7)
    {
        use notion_ui::icons as icons;
        let fallback = match result.kind {
            crate::MentionKind::Page => &icons::FILE_TEXT,
            crate::MentionKind::User => &icons::USER,
            crate::MentionKind::Date => &icons::CALENDAR,
        };
        let icon = match result.icon.clone() {
            Some(emoji) => text(emoji).font(T::BODY).color(p.text_muted),
            None => icons::ic(fallback, 16.0, p.text_muted),
        };
        panel = panel.child(
            row()
                .key(format!("mention-result-{index}"))
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(4.0)
                .fill(if index == menu.selected {
                    p.hover
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(row().w(25.0).center().child(icon))
                .child(text(result.title.clone()).font(T::CHROME).color(p.text))
                .on_press_tx(move |s: &mut S, tx| {
                    crate::mention::accept(lens(s), index, tx.clock());
                    tx.instant();
                }),
        );
    }
    col().w_full().child(content).child(panel)
}
