//! Board view (Kanban): one lane per visible group from the server's `board_columns`
//! reducer, with the view's card properties under each page title. Lanes sit on the shared
//! tinted frame; their cards are the frame's white cards, so boards match the table's look.

use super::chrome::{self, ViewCtx};
use super::{ColumnKind, DbGroup};
use crate::state::AppState;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, TextStyle, col, row, text, tok::Family};

/// Width of one expanded lane and the gap between lanes (narrow enough for five lanes).
const LANE_W: f32 = 224.0;
const LANE_GAP: f32 = 12.0;
/// Notion's board card title is about 15 pt.
const CARD_TITLE: TextStyle = TextStyle::new(15.0, 600.0)
    .family(Family::Named("Inter"))
    .lh(20.0)
    .tracking(-0.04);
/// Inner padding of a tinted lane and between the board edge and the lanes.
const LANE_PAD: f32 = 8.0;
/// A collapsed lane keeps just its chevron and card count.
const COLLAPSED_W: f32 = 48.0;
/// Lane header height; the pill is centered on the frame tint.
const HEADER_H: f32 = 32.0;

/// The board view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let Some(state) = ctx.state(s) else {
        return message(ctx, chrome::loading(pal));
    };
    if state.loading && state.groups.is_empty() {
        return message(ctx, chrome::loading(pal));
    }

    let groups: Vec<&DbGroup> = state.groups.iter().filter(|group| group.visible).collect();
    if groups.is_empty() {
        let (title, detail) = if state.groups.is_empty() {
            ("No groups yet", "This board has no columns to show")
        } else {
            ("No visible groups", "Show a hidden group to see its cards")
        };
        return message(ctx, chrome::note(&icons::SQUARE_KANBAN, title, detail, pal));
    }

    let format = ctx.format(s);
    let group_property = format["board_columns_by"]["property"].as_str().unwrap_or_default();
    let properties = super::view_properties(&s.records, ctx.block_id, ctx.view_id, "board_properties");

    let lane_widths: Vec<f32> = groups
        .iter()
        .map(|group| if is_collapsed(state, group) { COLLAPSED_W } else { LANE_W })
        .collect();
    let min_width = 2.0 * LANE_PAD
        + lane_widths.iter().sum::<f32>()
        + LANE_GAP * (groups.len().saturating_sub(1)) as f32;

    let lanes: Vec<El> = groups
        .iter()
        .zip(&lane_widths)
        .map(|(group, width)| {
            let collapsed = is_collapsed(state, group);
            let (label, color) = super::group_label(&s.records, ctx.block_id, group_property, &group.value);
            let kind = super::property_column(&s.records, ctx.block_id, group_property).map(|column| column.kind);
            let header = lane_header(ctx, group, &label, &color, kind, collapsed, pal);
            let lane_fill = lane_tint(pal, &color);
            if collapsed {
                return col()
                    .key(ctx.key(format!("board-lane-{}", group.key)))
                    .w(*width)
                    .fill(lane_fill)
                    .radius(10.0)
                    .padding(6.0)
                    .child(header);
            }
            let cards: Vec<El> = group
                .rows
                .iter()
                .map(|row_id| card(s, ctx, row_id, &properties, &color, pal))
                .collect();
            col()
                .key(ctx.key(format!("board-lane-{}", group.key)))
                .w(*width)
                .fill(lane_fill)
                .radius(10.0)
                .padding(LANE_PAD)
                .gap(8.0)
                .child(header)
                .children(cards)
                .child(chrome::new_page_row(
                    ctx.key(format!("board-new-page-{}", group.key)),
                    ctx.block_id,
                    ctx.view_id,
                    pal,
                ))
        })
        .collect();

    let board = col()
        .key(ctx.key("board-frame"))
        .w_full()
        .min_w(min_width)
        .padding(LANE_PAD)
        .child(
            row()
                .key(ctx.key("board-lanes"))
                .w_fit()
                .gap(LANE_GAP)
                .children(lanes),
        );
    chrome::body(ctx, board, true)
}

fn is_collapsed(state: &super::DbState, group: &DbGroup) -> bool {
    state.collapsed.iter().any(|key| key == &group.key)
}

/// A board with no lanes (loading, no groups) still sits in the shared frame.
fn message(ctx: &ViewCtx, content: El) -> El {
    let pal = ctx.pal;
    chrome::body(
        ctx,
        col()
            .key(ctx.key("board-frame"))
            .w_full()
            .padding(LANE_PAD)
            .child(
                chrome::card(ctx.key("board-card"), pal)
                    .w_full()
                    .child(content),
            ),
        false,
    )
}

/// The column's tinted background: the option colour, or the neutral frame tint.
fn lane_tint(pal: &'static Pal, color: &str) -> Color {
    let pair = pal.color_pair(color);
    if pair.background.a == 0.0 {
        pal.table_frame_bg
    } else {
        pair.background
    }
}

/// A card's background is slightly tinted by its group's colour.
fn card_tint(pal: &'static Pal, color: &str) -> Color {
    let pair = pal.color_pair(color);
    if pair.background.a == 0.0 {
        pal.table_card_bg
    } else {
        pal.table_card_bg.mix(pair.background, 0.35)
    }
}

/// A lane header: the group's coloured pill (with a status dot), its muted count and the
/// collapse control.
fn lane_header(
    ctx: &ViewCtx,
    group: &DbGroup,
    label: &str,
    color: &str,
    kind: Option<ColumnKind>,
    collapsed: bool,
    pal: &'static Pal,
) -> El {
    let count = match group.count {
        Some(count) if count.fract().abs() < f64::EPSILON => format!("{}", count as i64),
        Some(count) => format!("{count}"),
        None => group.rows.len().to_string(),
    };
    let header = row()
        .key(ctx.key(format!("board-header-{}", group.key)))
        .w_full()
        .h(HEADER_H)
        .px(2.0)
        .center_y()
        .hover_group();
    if collapsed {
        return header
            .gap(4.0)
            .child(collapse_button(ctx, &group.key, true, pal))
            .child(text(count).font(T::CHROME_SMALL).color(pal.text_muted));
    }
    let pill = if kind == Some(ColumnKind::Status) {
        chrome::status_pill(pal, label, color)
    } else {
        widgets::pill(pal, label, color)
    };
    header
        .gap(8.0)
        .child(pill.max_w(184.0))
        .child(text(count).font(T::CHROME_SMALL).color(pal.text_muted))
        .child(row().grow(1.0))
        .child(collapse_button(ctx, &group.key, false, pal))
}

/// Toggles the lane in `DbState::collapsed`.
fn collapse_button(ctx: &ViewCtx, group_key: &str, collapsed: bool, pal: &'static Pal) -> El {
    let block = ctx.block_id.to_owned();
    let key = group_key.to_owned();
    let header_key = ctx.key(format!("board-header-{group_key}"));
    let label = if collapsed { "Expand lane" } else { "Collapse lane" };
    row()
        .key(ctx.key(format!("board-collapse-{group_key}")))
        .role("button")
        // Quiet until the lane header is hovered or the control has keyboard focus;
        // a collapsed lane keeps its expand chevron visible.
        .group_opacity(if collapsed { 1.0 } else { 0.0 }, 1.0)
        .group_focus_within(header_key)
        .opacity_motion(notion_ui::style::HOVER_FADE)
        .label(label)
        .help(label)
        .size(20.0, 20.0)
        .center()
        .radius(5.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            if let Some(state) = s.db.get_mut(&block) {
                if let Some(index) = state.collapsed.iter().position(|entry| entry == &key) {
                    state.collapsed.remove(index);
                } else {
                    state.collapsed.push(key.clone());
                }
            }
            tx.instant();
        })
        .child(icons::ic(
            if collapsed { &icons::CHEVRON_RIGHT } else { &icons::CHEVRON_LEFT },
            14.0,
            pal.text_faint,
        ))
}

/// One page card: icon and title, then the view's visible property values.
fn card(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    properties: &[super::Column],
    color: &str,
    pal: &'static Pal,
) -> El {
    let mut title_row = row().w_full().gap(6.0).center_y();
    if chrome::has_icon(s, row_id) {
        title_row = title_row.child(chrome::row_icon(s, row_id, 16.0, pal));
    }
    title_row = title_row.child(
        text(chrome::row_title(s, row_id))
            .font(CARD_TITLE)
            .color(pal.text)
            .wrap()
            .grow(1.0)
            .min_w(0.0),
    );

    let mut el = chrome::card(ctx.key(format!("board-card-{row_id}")), pal)
        .w_full()
        .fill(card_tint(pal, color))
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .hover_fill(pal.hover)
        .hover_border(pal.border_strong)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .child(title_row);
    let values: Vec<El> = properties
        .iter()
        .filter_map(|column| chrome::value_el(s, row_id, column, pal))
        .collect();
    if !values.is_empty() {
        el = el.child(col().w_full().gap(4.0).children(values));
    }
    chrome::row_menu(chrome::opens_row(el, row_id, pal), row_id, ctx.block_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::Location;

    fn scene(view: &str, inline: bool) -> rune::Runtime<AppState> {
        let mut state = AppState::default();
        crate::db::views_scene::install(&mut state, view, inline);
        let mut rt = rune::Runtime::new(
            state,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    fn rect(rt: &rune::Runtime<AppState>, suffix: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|el| el.key.as_deref().is_some_and(|key| key == suffix || key.ends_with(suffix)))
            .unwrap_or_else(|| panic!("missing element {suffix}"))
            .rect
    }

    #[test]
    fn lanes_and_cards_are_tinted_by_their_group_color() {
        let pal = Pal::new(true);
        assert_ne!(lane_tint(pal, "blue"), lane_tint(pal, "default"));
        assert_ne!(lane_tint(pal, "purple"), lane_tint(pal, "blue"));
        assert_ne!(card_tint(pal, "blue"), card_tint(pal, "default"));
        assert_ne!(card_tint(pal, "blue"), card_tint(pal, "green"));
        assert!((CARD_TITLE.size - 15.0).abs() < 0.01);
    }

    #[test]
    fn board_renders_lanes_cards_and_new_page_rows() {
        let rt = scene("board", false);
        // Three visible status lanes, in server order, each with its count and cards.
        let elements = rt.elements();
        for (key, count) in [
            ("status:by_option-Not started", 5),
            ("status:by_option-In progress", 3),
            ("status:by_option-Done", 2),
        ] {
            let lane = elements
                .iter()
                .find(|el| el.key.as_deref() == Some(format!("board-lane-{key}").as_str()))
                .unwrap_or_else(|| panic!("missing lane {key}"));
            assert_eq!(lane.rect[2], LANE_W, "{key} width");
            let header = elements
                .iter()
                .find(|el| el.key.as_deref() == Some(format!("board-header-{key}").as_str()))
                .expect("lane header");
            assert!(
                elements.iter().any(|el| {
                    el.text.as_deref() == Some(count.to_string().as_str())
                        && el.rect[0] >= header.rect[0]
                        && el.rect[0] <= header.rect[0] + header.rect[2]
                        && el.rect[1] >= header.rect[1]
                        && el.rect[1] <= header.rect[1] + header.rect[3]
                }),
                "count {count} in {key} header"
            );
        }
        let first = rect(&rt, "board-lane-status:by_option-Not started");
        let second = rect(&rt, "board-lane-status:by_option-In progress");
        let third = rect(&rt, "board-lane-status:by_option-Done");
        assert!(first[0] < second[0] && second[0] < third[0]);
        assert!((second[0] - (first[0] + first[2]) - LANE_GAP).abs() < 0.01);
        // The Done lane holds exactly its two cards plus the new-page row.
        for id in ["pt-6", "pt-2"] {
            let card = rect(&rt, &format!("board-card-{id}"));
            assert!(card[2] <= LANE_W + 0.01, "{id} card fits its lane");
            assert!(card[0] >= third[0] - 0.01);
        }
        assert!(rt.find("board-new-page-status:by_option-Done").is_some());
        // Assign is the only visible board property: cards with an assignee show its name.
        let elements = rt.elements();
        let assignee = elements
            .iter()
            .find(|el| el.text.as_deref() == Some("Alex Morgan"))
            .expect("assignee pill text");
        let card = elements
            .iter()
            .find(|el| el.key.as_deref() == Some("board-card-pt-8"))
            .expect("pt-8 card");
        assert!(assignee.rect[1] >= card.rect[1] && assignee.rect[1] < card.rect[1] + card.rect[3]);
    }

    #[test]
    fn board_priority_shows_tags_and_due_on_cards() {
        let rt = scene("board-priority", false);
        for key in [
            "board-lane-select:High",
            "board-lane-select:Low",
            "board-lane-select:Medium",
            "board-lane-select:uncategorized",
        ] {
            assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some(key)), "{key}");
        }
        let high = rect(&rt, "board-lane-select:High");
        let uncategorized = rect(&rt, "board-lane-select:uncategorized");
        assert!(uncategorized[0] > high[0]);
        // The fixture has no covers in the scene; cards still render title, tags and due.
        let elements = rt.elements();
        let card = elements
            .iter()
            .find(|el| el.key.as_deref() == Some("board-card-pt-7"))
            .expect("pt-7 card");
        assert!(card.rect[2] <= LANE_W + 0.01);
        let inside = |text: &str| {
            elements.iter().any(|el| {
                el.text.as_deref() == Some(text)
                    && el.rect[0] >= card.rect[0]
                    && el.rect[0] <= card.rect[0] + card.rect[2]
                    && el.rect[1] >= card.rect[1]
                    && el.rect[1] <= card.rect[1] + card.rect[3]
            })
        };
        assert!(inside("Bug") && inside("Backend"), "one pill per tag on the card");
        assert!(inside("December 16, 2026"), "due date on card");
    }

    #[test]
    fn clicking_a_card_opens_the_page_and_new_page_adds_a_row() {
        let mut rt = scene("board", false);
        let (x, y) = rt.find("board-card-pt-10").expect("card pt-10");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(matches!(rt.state.tabs.active_tab().and_then(|tab| tab.current()).map(|entry| entry.location.clone()), Some(Location::Page(page)) if page == "pt-10"));

        let mut rt = scene("board", false);
        let before = rt.state.db["db-pt"].rows.len();
        let (x, y) = rt.find("board-new-page-status:by_option-Done").expect("new page row");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.db["db-pt"].rows.len() > before);
    }

    #[test]
    fn collapse_and_expand_a_lane_through_state() {
        let mut rt = scene("board", false);
        assert!(rt.find("board-collapse-status:by_option-Done").is_some());
        let (x, y) = rt.find("board-collapse-status:by_option-Done").expect("collapse button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.db["db-pt"].collapsed.iter().any(|key| key == "status:by_option-Done"));
        assert!(rt.find("board-card-pt-6").is_none(), "collapsed lane hides its cards");
        let done = rect(&rt, "board-lane-status:by_option-Done");
        assert_eq!(done[2], COLLAPSED_W);
        let (x, y) = rt.find("board-collapse-status:by_option-Done").expect("expand button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.2);
        assert!(!rt.state.db["db-pt"].collapsed.iter().any(|key| key == "status:by_option-Done"));
        assert!(rt.find("board-card-pt-6").is_some());
    }

    #[test]
    fn inline_board_scrolls_sideways_inside_the_page() {
        let rt = scene("board", true);
        let frame = rect(&rt, "db-pt:board-frame");
        assert!(frame[2] >= 3.0 * LANE_W + 2.0 * LANE_GAP + 2.0 * LANE_PAD - 0.01);
        assert!(rt.find("db-pt:board-frame").is_some());
        let body = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("db-pt:db-body"))
            .expect("inline body scroller");
        assert_eq!(body.scroll_axes, [true, false], "inline board scrolls sideways only");
        let full = scene("board", false);
        let body = full
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("db-body"))
            .expect("full-page body scroller");
        assert_eq!(body.scroll_axes, [true, true], "full board scrolls both ways");
    }

    #[test]
    fn empty_groups_keep_their_lane_and_no_groups_shows_a_note() {
        let state_with = |edit: &dyn Fn(&mut AppState)| {
            let mut state = AppState::default();
            crate::db::views_scene::install(&mut state, "board", false);
            edit(&mut state);
            rune::Runtime::new(
                state,
                crate::shell::root_view,
                (1440.0, 900.0),
                rune::Env::new(true, 1.0),
            )
        };
        let mut rt = state_with(&|state: &mut AppState| {
            state.db.get_mut("db-pt").unwrap().groups.push(DbGroup {
                key: "status:by_option-Blocked".into(),
                value: serde_json::json!({"type": "status", "value": {"type": "by_option", "option": "Blocked"}}),
                visible: true,
                rows: Vec::new(),
                has_more: false,
                count: Some(0.0),
                aggregations: serde_json::Value::Null,
            });
        });
        rt.frame(0.0);
        let lane = rect(&rt, "board-lane-status:by_option-Blocked");
        assert_eq!(lane[2], LANE_W);
        assert!(rt.find("board-new-page-status:by_option-Blocked").is_some());
        assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("0")));

        let mut state = AppState::default();
        crate::db::views_scene::install(&mut state, "board", false);
        state.db.get_mut("db-pt").unwrap().groups.clear();
        let mut rt = rune::Runtime::new(
            state,
            crate::shell::root_view,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("board-card").is_some(), "quiet note card in the frame");
        assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("No groups yet")));
    }
}
