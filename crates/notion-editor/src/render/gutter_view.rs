//! Hover gutter, block menu, and drop indicator.
use super::*;
use crate::gutter::{self, BlockDrag, BlockMenu, DropSide, MenuSection};

/// The x to hit-test a block drag at, and whether the pointer is over the text column.
/// Like Notion, only the pointer's height picks the drop target: beside the column (in the
/// margin left of the handles, or right of the text) the block at that height is probed at
/// the column's middle, which also reaches rows inside callouts and quotes.
pub(crate) fn drag_probe_x(viewport: [f32; 4], x: f32) -> (f32, bool) {
    let width = (viewport[2] - M::SIDE_PADDING * 2.0).clamp(0.0, M::CONTENT_MAX_WIDTH);
    let middle = viewport[0] + viewport[2] / 2.0;
    let (left, right) = (middle - width / 2.0, middle + width / 2.0);
    if viewport[2] <= 0.0 || (left..right).contains(&x) {
        (x, true)
    } else {
        (middle, false)
    }
}

pub(crate) fn pick_block<S: 'static>(
    tx: &mut rune::Tx,
    root: String,
    point: [f32; 2],
    source: String,
    lens: fn(&mut S) -> EditorMut<'_>,
    viewport: [f32; 4],
) {
    let (probe_x, over_column) = drag_probe_x(viewport, point[0]);
    tx.elements_at_in(root, probe_x, point[1], move |s: &mut S, picked, tx| {
        let state = lens(s);
        if !state
            .editor
            .block_drag
            .as_ref()
            .is_some_and(|d| d.source == source)
        {
            return;
        }
        let ids = visible_ids(
            state.records,
            state.editor.page_id(),
            &state.env.toggles_open,
        );
        if let Some((target, rect)) = picked
            .iter()
            .filter_map(|p| p.key().map(|key| (key, p.rect())))
            .find(|(key, _)| {
                ids.iter().any(|id| id == key) && *key != source && *key != state.editor.page_id()
            })
        {
            // Nesting only into containers (lists, to-dos, toggles), and only when the
            // pointer is clearly right of the target's text start; anywhere else the drop
            // goes between blocks, as in Notion. Beside the column it never nests.
            let container = state.records.block(target).is_some_and(|b| {
                matches!(b.block_type(), "bulleted_list" | "numbered_list" | "to_do" | "toggle")
            });
            let side = if container && over_column && point[0] > rect[0] + M::LIST_INDENT + 20.0 {
                DropSide::Child
            } else if point[1] < rect[1] + rect[3] / 2.0 {
                DropSide::Before
            } else {
                DropSide::After
            };
            state.editor.block_drag = Some(BlockDrag {
                source,
                target: target.to_owned(),
                side,
            });
            tx.instant();
        }
    });
}

/// Top offset that centers the gutter buttons on the block's FIRST text line,
/// below a heading's top margin (Notion aligns +/⋮⋮ with the heading text).
fn handle_top(kind: &str, space_top: f32) -> f32 {
    let line = match kind {
        "header" => 39.0,
        "sub_header" => 31.2,
        "sub_sub_header" => 26.0,
        "header_4" => 23.4,
        "divider" => return (M::DIVIDER_HEIGHT - M::HANDLE_HEIGHT) / 2.0,
        _ => 24.0,
    };
    space_top + M::BLOCK_PADDING_Y + (line - M::HANDLE_HEIGHT) / 2.0
}

pub(super) fn wrap<S: 'static>(
    content: El,
    r: &Row,
    space: (f32, f32),
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    root_key: &str,
    menu: &Option<BlockMenu>,
    drag: &Option<BlockDrag>,
) -> El {
    if r.kind == "page_title" {
        return content;
    }
    // The click target follows the hover area: a press anywhere the gutter shows
    // (block padding, beside short lines) places the caret in the block's text,
    // as a press on the text does. Controls inside keep their own handlers.
    let content = if super::text_view::is_text_kind(&r.kind) {
        col()
            .w_full()
            .drag_threshold(0.0)
            .cursor(rune::Cursor::Text)
            .on_drag(super::text_view::text_drag(&r.id, root_key, lens))
            .child(content)
    } else {
        content
    };
    // Pointer-only shared group: the gutter shows on row hover, never from the
    // caret's keyboard focus.
    let group = format!("editor-gutter-{}", r.id);
    let mut wrapper = col()
        .w_full()
        .hover_group_shared(group.clone())
        .hover_group_pointer()
        .child(content);
    if !read_only {
        // A table's row rail sits where the handle would; its handle moves further out.
        let shift = if r.kind == "table" { -16.0 } else { 0.0 };
        let id = r.id.clone();
        let root = root_key.to_owned();
        let plus_id = id.clone();
        let plus_root = root.clone();
        let plus = row()
            .key(format!("gutter-plus-{id}"))
            .size(M::PLUS_SIZE, M::HANDLE_HEIGHT)
            .center()
            .radius(4.0)
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .child(
                row()
                    .hover_group_shared(group.clone())
                    .hover_group_pointer()
                    .child(
                        notion_ui::icons::ic(&notion_ui::icons::PLUS, 16.0, p.text_muted)
                            .group_opacity(0.0, 1.0),
                    ),
            )
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                gutter::insert_below(lens(s), &plus_id, tx.clock());
                tx.focus(plus_root.clone(), false);
                tx.instant();
            });
        let handle_id = id.clone();
        let handle_root = root.clone();
        let handle = row()
            .key(format!("gutter-handle-{id}"))
            .size(M::HANDLE_WIDTH, M::HANDLE_HEIGHT)
            .center()
            .radius(4.0)
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .child(
                row()
                    .hover_group_shared(group.clone())
                    .hover_group_pointer()
                    .child(
                        notion_ui::icons::ic(&notion_ui::icons::GRIP_VERTICAL, 16.0, p.text_muted)
                            .group_opacity(0.0, 1.0),
                    ),
            )
            .drag_threshold(0.0)
            .on_drag(move |s: &mut S, event, tx| {
                if event.cancelled() {
                    let editor = lens(s).editor;
                    editor.block_drag = None;
                    editor.drag_point = None;
                    return;
                }
                match event.phase {
                    rune::Phase::Down => {
                        lens(s).editor.block_drag = Some(BlockDrag {
                            source: handle_id.clone(),
                            target: handle_id.clone(),
                            side: DropSide::After,
                        });
                    }
                    rune::Phase::Move => {
                        let point = event.window_point();
                        let editor = lens(s).editor;
                        editor.drag_point = Some(point);
                        let viewport = editor.viewport;
                        tx.wake_after(std::time::Duration::from_millis(16));
                        pick_block(tx, handle_root.clone(), point, handle_id.clone(), lens, viewport);
                    }
                    rune::Phase::Up => {
                        let state = lens(s);
                        state.editor.drag_point = None;
                        let chosen = state.editor.block_drag.take();
                        if event.dx.abs() < 4.0 && event.dy.abs() < 4.0 {
                            state.editor.block_menu = Some(BlockMenu {
                                id: handle_id.clone(),
                                section: MenuSection::Main,
                            });
                        } else if let Some(chosen) = chosen {
                            gutter::relocate(state, &chosen, tx.clock());
                        }
                        tx.instant();
                    }
                }
            });
        wrapper = wrapper
            .child(
                row()
                    .absolute(M::PLUS_X + shift, handle_top(&r.kind, space.0))
                    .hover_group_shared(group.clone())
                    .hover_group_pointer()
                    .child(plus),
            )
            .child(
                row()
                    .absolute(M::HANDLE_X + shift, handle_top(&r.kind, space.0))
                    .hover_group_shared(group)
                    .hover_group_pointer()
                    .child(handle),
            );
    }
    if let Some(drag) = drag
        .as_ref()
        .filter(|d| d.target == r.id && d.source != r.id)
    {
        let line = if drag.side == DropSide::Before {
            el().absolute(0.0, 0.0).w_full().h(2.0)
        } else {
            el().pin(
                Some(if drag.side == DropSide::Child {
                    M::LIST_INDENT
                } else {
                    0.0
                }),
                None,
                Some(0.0),
                Some(0.0),
            )
            .h(2.0)
        };
        wrapper = wrapper.child(line.key("block-drop-line").fill(p.accent));
    }
    if let Some(menu) = menu.as_ref().filter(|menu| menu.id == r.id) {
        wrapper = wrapper.child(block_menu(r, p, lens, menu));
    }
    wrapper
}

/// The block menu surface: leading icons, right-aligned hints and submenu
/// chevrons, popover styling.
fn block_menu<S: 'static>(
    r: &Row,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    menu: &BlockMenu,
) -> El {
    use notion_ui::icons;
    let mut panel = notion_ui::widgets::popover(p)
        .key("block-menu")
        .absolute(M::HANDLE_X, 29.0)
        .w(232.0)
        .radius(10.0)
        .raise()
        // Click outside (or Esc) dismisses the menu, like Notion.
        .modal_tx(true, move |s: &mut S, tx| {
            lens(s).editor.block_menu = None;
            tx.instant();
        });
    match menu.section {
        MenuSection::Main => {
            for (icon, label, key, section) in [
                (
                    &icons::REFRESH_CW,
                    "Turn into",
                    "block-menu-turn",
                    MenuSection::TurnInto,
                ),
                (
                    &icons::PALETTE,
                    "Color",
                    "block-menu-color",
                    MenuSection::Color,
                ),
            ] {
                let id = r.id.clone();
                panel = panel.child(
                    menu_item(
                        p,
                        Some(icons::ic(icon, 16.0, p.text_muted)),
                        label,
                        None,
                        Some(icons::ic(&icons::CHEVRON_RIGHT, 14.0, p.text_faint)),
                    )
                    .key(key)
                    .cursor(rune::Cursor::Pointer).on_press(move |s: &mut S| {
                        lens(s).editor.block_menu = Some(BlockMenu {
                            id: id.clone(),
                            section,
                        })
                    }),
                );
            }
            let id = r.id.clone();
            panel = panel.child(
                menu_item(
                    p,
                    Some(icons::ic(&icons::COPY, 16.0, p.text_muted)),
                    "Duplicate",
                    Some("⌘D"),
                    None,
                )
                .key("block-menu-duplicate")
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                    gutter::duplicate(lens(s), &id, tx.clock());
                    tx.instant();
                }),
            );
            let id = r.id.clone();
            panel = panel.child(
                menu_item(
                    p,
                    Some(icons::ic(&icons::TRASH_2, 16.0, p.text_muted)),
                    "Delete",
                    Some("Del"),
                    None,
                )
                .key("block-menu-delete")
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                    gutter::delete(lens(s), &id, tx.clock());
                    tx.instant();
                }),
            );
        }
        MenuSection::TurnInto => {
            for command in crate::menus::COMMANDS {
                if command.kind == "table" { continue; }
                let id = r.id.clone();
                let kind = command.kind;
                let (icon, _) = command.presentation();
                panel = panel.child(
                    menu_item(
                        p,
                        Some(icons::ic(icon, 15.0, p.text_muted)),
                        command.title,
                        None,
                        None,
                    )
                    .key(format!("block-turn-{kind}"))
                    .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                        gutter::turn(lens(s), &id, kind, tx.clock());
                        tx.instant();
                    }),
                );
            }
        }
        MenuSection::Color => {
            for color in notion_ui::NOTION_COLORS {
                let id = r.id.clone();
                let swatch = el()
                    .size(12.0, 12.0)
                    .radius(6.0)
                    .fill(p.notion_color(color));
                panel = panel.child(
                    menu_item(p, Some(swatch), color, None, None)
                        .key(format!("block-color-{color}"))
                        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                            gutter::color(lens(s), &id, color, tx.clock());
                            tx.instant();
                        }),
                );
            }
            panel = panel.child(
                text("Background")
                    .font(T::CHROME_SMALL)
                    .color(p.text_muted)
                    .px(8.0)
                    .py(5.0),
            );
            for color in notion_ui::NOTION_COLORS
                .into_iter()
                .filter(|c| *c != "default")
            {
                let id = r.id.clone();
                let value = format!("{color}_background");
                let key = format!("block-color-{value}");
                let swatch = el()
                    .size(12.0, 12.0)
                    .radius(6.0)
                    .fill(p.notion_color(&value));
                panel = panel.child(
                    menu_item(p, Some(swatch), &format!("{color} background"), None, None)
                        .key(key)
                        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S, tx| {
                            gutter::color(lens(s), &id, &value, tx.clock());
                            tx.instant();
                        }),
                );
            }
        }
    }
    panel.max_h(400.0).scroll(ScrollSpec {
        stick_bottom: false,
    })
}

/// One menu row: leading icon or swatch, label, right-aligned muted hint or a
/// trailing submenu chevron.
fn menu_item(
    p: &Pal,
    icon: Option<El>,
    label: &str,
    hint: Option<&str>,
    trailing: Option<El>,
) -> El {
    let mut item = row()
        .w_full()
        .h(30.0)
        .px(8.0)
        .items_center()
        .gap(8.0)
        .radius(5.0)
        .hover_fill(p.hover);
    if let Some(icon) = icon {
        item = item.child(row().w(18.0).center().child(icon));
    }
    item = item.child(text(label).font(T::CHROME).color(p.text));
    item = item.child(match (hint, trailing) {
        (Some(hint), _) => row()
            .grow(1.0)
            .justify_end()
            .child(text(hint).font(T::CHROME_SMALL).color(p.text_faint)),
        (None, Some(chevron)) => row().grow(1.0).justify_end().child(chevron),
        (None, None) => row().grow(1.0),
    });
    item
}
