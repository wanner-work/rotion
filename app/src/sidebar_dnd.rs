//! App-owned sidebar pointer drag. No editor state or clipboard drag is involved.
use crate::{
    sidebar_tree::{self, SectionKind, SidebarRow},
    state::AppState,
};
use notion_model::{
    Operation,
    actions::{self, SidebarParent, SidebarPosition},
};
use notion_ui::{Pal, TextStyles as T};
use rune::{El, Tx, col, el, text};
use std::{cell::Cell, rc::Rc, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
    Inside,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub kind: SectionKind,
    pub row: Option<SidebarRow>,
    pub key: String,
    pub side: Side,
}

#[derive(Clone, Debug)]
pub struct Drag {
    pub source: SidebarRow,
    pub kind: SectionKind,
    pub point: [f32; 2],
    pub target: Option<Target>,
    pub entered: f64,
}

/// A press on a row that has not moved past the drag threshold yet.
#[derive(Clone, Debug)]
pub struct Press {
    pub source: SidebarRow,
    pub kind: SectionKind,
}

const DRAG_THRESHOLD: f32 = 5.0;

#[derive(Clone, Debug, Default)]
pub struct State {
    pub drag: Option<Drag>,
    pub press: Option<Press>,
    pub viewport: [f32; 4],
    pub scroll: Rc<Cell<f32>>,
    pub undo: Option<Vec<Operation>>,
    pub pending: std::collections::HashMap<String, Vec<Operation>>,
}

pub fn row_key(kind: SectionKind, row: &SidebarRow) -> String {
    format!("sb-{}-{}", kind.label(), row.key)
}

fn rows(s: &AppState, kind: SectionKind) -> Vec<SidebarRow> {
    let view = s
        .active_space_view_id()
        .and_then(|id| s.records.space_view(id));
    sidebar_tree::section_rows(&s.records, kind, view.as_ref(), &s.sidebar)
}

/// Convert a visual target into the real parent's content list; sidebar children
/// may be inside a toggle/column and are not necessarily direct page children.
fn destination(
    s: &AppState,
    drag: &Drag,
    target: &Target,
) -> Option<(SidebarParent, SidebarPosition)> {
    if drag.kind == SectionKind::Favorites || target.kind == SectionKind::Favorites {
        return None;
    }
    let view = s.active_space_view_id()?;
    match &target.row {
        None if target.kind == SectionKind::Private => {
            Some((SidebarParent::Private(view.into()), SidebarPosition::First))
        }
        Some(row) if target.side == Side::Inside => Some((
            if row.is_team {
                SidebarParent::Team(row.page_id.clone())
            } else {
                SidebarParent::Page(row.page_id.clone())
            },
            SidebarPosition::Last,
        )),
        Some(row) if !row.is_team => Some((
            actions::sidebar_parent(&s.records, &row.page_id, view).ok()?,
            if target.side == Side::Before {
                SidebarPosition::Before(row.page_id.clone())
            } else {
                SidebarPosition::After(row.page_id.clone())
            },
        )),
        _ => None,
    }
}

pub fn valid(s: &AppState, drag: &Drag, target: &Target) -> bool {
    let Some(view) = s.active_space_view_id() else {
        return false;
    };
    if let Some(row) = &target.row {
        if row.page_id == drag.source.page_id {
            return false;
        }
    }
    if drag.kind == SectionKind::Favorites {
        return target.kind == SectionKind::Favorites
            && target.side != Side::Inside
            && target
                .row
                .as_ref()
                .is_some_and(|r| r.depth == 0 && !r.is_team)
            && actions::is_favorite(&s.records, view, &drag.source.page_id);
    }
    let Some((parent, position)) = destination(s, drag, target) else {
        return false;
    };
    actions::move_sidebar_page(
        &s.records,
        &s.edit_context(),
        view,
        &drag.source.page_id,
        parent,
        position,
    )
    .is_ok()
}

pub fn decorate(
    mut row: El,
    s: &AppState,
    item: &SidebarRow,
    pal: &'static Pal,
) -> El {
    let key = item.key.clone();
    let over = s
        .sidebar
        .dnd
        .drag
        .as_ref()
        .and_then(|d| d.target.as_ref())
        .filter(|t| t.key == key);
    if let Some(target) = over {
        if target.side == Side::Inside {
            row = row
                .fill(pal.accent.alpha(0.15))
                .hover_fill(pal.accent.alpha(0.15))
                .child(
                    el().key("sidebar-drop-highlight")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .radius(6.0)
                        .border(1.0, pal.accent.alpha(0.55))
                        .inert(),
                );
        } else {
            row = row.child(
                el().key("sidebar-drop-line")
                    .pin(
                        Some(2.0 + item.depth as f32 * 14.0),
                        (target.side == Side::Before).then_some(0.0),
                        Some(0.0),
                        (target.side == Side::After).then_some(0.0),
                    )
                    .h(2.0)
                    .fill(pal.accent)
                    .inert(),
            );
        }
    }
    if s.sidebar
        .dnd
        .drag
        .as_ref()
        .is_some_and(|d| d.source.key == key)
    {
        row = row.opacity(0.4);
    }
    row
}

pub fn drag_surface(row: El, s: &AppState, item: &SidebarRow, kind: SectionKind) -> El {
    let source = item.clone();
    if item.is_team || (kind == SectionKind::Favorites && item.depth != 0) {
        return row;
    }
    row.cursor(if s.sidebar.dnd.drag.is_some() {
        rune::Cursor::Grabbing
    } else {
        rune::Cursor::Pointer
    })
    .drag_threshold(DRAG_THRESHOLD)
    .on_drag(move |s: &mut AppState, event, tx| {
        if event.cancelled() {
            s.sidebar.dnd.press = None;
            s.sidebar.dnd.drag = None;
            tx.instant();
            return;
        }
        match event.phase {
            rune::Phase::Down => {
                if s.read_only() {
                    return;
                }
                s.row_menu = None;
                s.sidebar.dnd.drag = None;
                s.sidebar.dnd.press = Some(Press {
                    source: source.clone(),
                    kind,
                });
                tx.focus("sidebar-scroll", false);
                tx.instant();
            }
            rune::Phase::Move => {
                if s.sidebar.dnd.drag.is_none() {
                    if event.dx.hypot(event.dy) <= DRAG_THRESHOLD {
                        return;
                    }
                    let Some(press) = s.sidebar.dnd.press.take() else {
                        return;
                    };
                    s.sidebar.dnd.drag = Some(Drag {
                        source: press.source,
                        kind: press.kind,
                        point: event.window_point(),
                        target: None,
                        entered: tx.clock(),
                    });
                }
                if let Some(drag) = &mut s.sidebar.dnd.drag {
                    drag.point = event.window_point();
                }
                pick(s, tx);
                tx.wake_after(Duration::from_millis(16));
                tx.instant();
            }
            rune::Phase::Up => {
                s.sidebar.dnd.press = None;
                // Re-pick at release rather than trusting the previous move's target.
                if let Some(drag) = &mut s.sidebar.dnd.drag {
                    drag.point = event.window_point();
                }
                pick_with(s, tx, true);
            }
        }
    })
}

fn pick(s: &AppState, tx: &mut Tx) {
    pick_with(s, tx, false);
}

fn pick_with(s: &AppState, tx: &mut Tx, release: bool) {
    let Some(drag) = &s.sidebar.dnd.drag else {
        return;
    };
    let point = drag.point;
    tx.elements_at_in(
        "sidebar-scroll",
        point[0],
        point[1],
        move |s: &mut AppState, picked, tx| {
            let Some(mut drag) = s.sidebar.dnd.drag.clone() else {
                return;
            };
            let mut target = None;
            'sections: for kind in [
                SectionKind::Favorites,
                SectionKind::Teamspaces,
                SectionKind::Private,
            ] {
                for mut row in rows(s, kind) {
                    let key = row_key(kind, &row);
                    if let Some(hit) = picked.iter().find(|p| p.key() == Some(key.as_str())) {
                        row.key = key.clone();
                        let rect = hit.rect();
                        let ratio = (point[1] - rect[1]) / rect[3];
                        let side = if row.is_team {
                            Side::Inside
                        } else if kind == SectionKind::Favorites {
                            if ratio < 0.5 {
                                Side::Before
                            } else {
                                Side::After
                            }
                        } else if ratio < 0.25 {
                            Side::Before
                        } else if ratio > 0.75 {
                            Side::After
                        } else {
                            Side::Inside
                        };
                        if side == Side::Inside
                            && !row.is_team
                            && sidebar_tree::needs_fetch(&s.records, &row.page_id)
                        {
                            s.prefetch_page(&row.page_id);
                        }
                        target = Some(Target {
                            kind,
                            row: Some(row),
                            key,
                            side,
                        });
                        break 'sections;
                    }
                }
            }
            if target.is_none()
                && picked
                    .iter()
                    .any(|p| p.key() == Some("section-\"Private\""))
            {
                target = Some(Target {
                    kind: SectionKind::Private,
                    row: None,
                    key: "section-\"Private\"".into(),
                    side: Side::Inside,
                });
            }
            target = target.filter(|t| valid(s, &drag, t));
            if drag.target != target {
                drag.entered = tx.clock();
            }
            drag.target = target;
            s.sidebar.dnd.drag = Some(drag);
            if release {
                finish(s, tx);
            }
            tx.instant();
        },
    );
}

pub fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    if s.sidebar_hidden || s.workspace_menu || s.quick_find.open {
        s.sidebar.dnd.press = None;
        if s.sidebar.dnd.drag.is_some() {
            s.sidebar.dnd.drag = None;
            return true;
        }
    }
    let Some(drag) = s.sidebar.dnd.drag.clone() else {
        return false;
    };
    if let Some(target) = &drag.target {
        if target.side == Side::Inside && now - drag.entered > 0.65 {
            if let Some(row) = &target.row {
                if !s.sidebar.is_expanded(&row.page_id) {
                    s.toggle_sidebar_row(&row.page_id, tx);
                }
            }
        }
    }
    let [x, y, w, h] = s.sidebar.dnd.viewport;
    if drag.point[0] >= x && drag.point[0] <= x + w {
        let dy = if drag.point[1] < y + 32.0 {
            -8.0
        } else if drag.point[1] > y + h - 32.0 {
            8.0
        } else {
            0.0
        };
        if dy != 0.0 {
            tx.scroll_to_y("sidebar-scroll", (s.sidebar.dnd.scroll.get() + dy).max(0.0));
        }
    }
    pick(s, tx);
    tx.wake_after(Duration::from_millis(16));
    true
}

fn finish(s: &mut AppState, tx: &mut Tx) {
    let Some(drag) = s.sidebar.dnd.drag.take() else {
        return;
    };
    let Some(target) = &drag.target else { return };
    if !valid(s, &drag, target) || s.read_only() {
        return;
    }
    let Some(view) = s.active_space_view_id().map(str::to_owned) else {
        return;
    };
    let ctx = s.edit_context();
    let action = if drag.kind == SectionKind::Favorites {
        let row = target.row.as_ref().unwrap();
        actions::reorder_favorite(
            &s.records,
            &ctx,
            &view,
            &drag.source.page_id,
            if target.side == Side::Before {
                SidebarPosition::Before(row.page_id.clone())
            } else {
                SidebarPosition::After(row.page_id.clone())
            },
        )
    } else {
        let Some((parent, position)) = destination(s, &drag, target) else {
            return;
        };
        actions::move_sidebar_page(
            &s.records,
            &ctx,
            &view,
            &drag.source.page_id,
            parent,
            position,
        )
    };
    match action.and_then(|action| {
        s.apply_action(&action, tx)?;
        if target.side == Side::Inside {
            if let Some(row) = &target.row {
                if !s.sidebar.is_expanded(&row.page_id) {
                    s.toggle_sidebar_row(&row.page_id, tx);
                }
            }
        }
        s.sidebar.dnd.undo = Some(action.inverse.clone());
        s.sidebar
            .dnd
            .pending
            .insert(action.transaction.id.clone(), action.inverse.clone());
        for op in &action.transaction.operations {
            s.persist_record(&op.pointer.table, &op.pointer.id);
        }
        s.toasts.show(
            "Sidebar updated",
            Some((
                "Undo".into(),
                crate::toasts::ToastAction::UndoArchive {
                    ops: action.inverse,
                },
            )),
            tx.clock(),
            crate::flows::TOAST_SECS,
        );
        Ok(())
    }) {
        Ok(()) => {}
        Err(err) => s.error("Sidebar", format!("Could not move page: {err}"), tx),
    }
}

pub fn ghost(s: &AppState, pal: &'static Pal) -> Option<El> {
    let drag = s.sidebar.dnd.drag.as_ref()?;
    Some(
        col()
            .key("sidebar-drag-preview")
            .absolute(drag.point[0] + 14.0, drag.point[1] + 12.0)
            .w(206.0)
            .h(30.0)
            .px(9.0)
            .justify_center()
            .radius(6.0)
            .fill(pal.bg)
            .border(1.0, pal.border)
            .opacity(0.94)
            .inert()
            .child(
                text(&drag.source.title)
                    .font(T::CHROME)
                    .color(pal.text)
                    .truncate(),
            ),
    )
}

/// Definitive server rejection: roll back immediately, then the normal write path
/// resyncs. Do not overwrite a newer queued edit to the same records; its server
/// refresh is authoritative instead. Transport/offline failures retain the queue.
pub fn rollback(s: &mut AppState, ids: &[String]) {
    for id in ids.iter().rev() {
        let Some(ops) = s.sidebar.dnd.pending.remove(id) else {
            continue;
        };
        let newer = s.pending_writes.iter().any(|(pending, pointers)| {
            !ids.contains(pending)
                && ops
                    .iter()
                    .any(|op| pointers.contains(&(op.pointer.table.clone(), op.pointer.id.clone())))
        });
        if !newer && s.records.apply_operations(&ops).is_ok() {
            for op in &ops {
                s.persist_record(&op.pointer.table, &op.pointer.id);
            }
        }
        s.sidebar.dnd.undo = None;
    }
}

/// Complete, isolated fixture for scripted pointer drags (no session or network).
pub fn fixture(s: &mut AppState) {
    crate::scene::install_world(s);
    use notion_model::{Pointer, Record};
    use serde_json::json;
    for id in [
        "page-home",
        "page-notes",
        "page-db",
        "page-projects",
        "page-roadmap",
        "page-lab",
        "page-team",
    ] {
        let Some(old) = s.records.get("block", id) else {
            continue;
        };
        let mut value = old.value.clone();
        value["space_id"] = json!("space-1");
        if value.get("content").is_none() {
            value["content"] = json!([]);
        }
        if value.get("parent_id").is_none() {
            value["parent_id"] = json!("space-1");
            value["parent_table"] = json!("space");
        }
        if id == "page-team" {
            value["parent_id"] = json!("team-1");
            value["parent_table"] = json!("team");
        }
        s.records
            .insert(Pointer::block(id, "space-1"), Record::new(value, None));
    }
    let view = s.records.get("space_view", "sv-1").unwrap();
    let mut value = view.value.clone();
    value["bookmarked_pages"] = json!(["page-projects", "page-home"]);
    value["private_pages"] = json!(["page-home", "page-notes", "page-db", "page-projects"]);
    s.records.insert(
        Pointer::new("space_view", "sv-1", Some("space-1".into())),
        Record::new(value, None),
    );
    s.sidebar.expanded.insert("team-1".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    fn runtime() -> Runtime<AppState> {
        let mut s = AppState::new();
        fixture(&mut s);
        let mut rt = Runtime::new(
            s,
            crate::shell::root_view,
            (1280.0, 800.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        rt
    }
    fn drag(rt: &mut Runtime<AppState>, from: &str, to: &str) -> [f32; 2] {
        let (x, y) = rt.find(from).unwrap();
        let (tx, ty) = rt.find(to).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(tx, ty);
        rt.frame(0.1);
        rt.frame(0.2);
        [tx, ty]
    }
    #[test]
    fn pointer_nests_page_updates_tree_and_undo_restores_it() {
        let mut rt = runtime();
        let [x, y] = drag(
            &mut rt,
            "sb-Private-page-page-notes",
            "sb-Private-page-page-home",
        );
        assert!(rt.state.sidebar.dnd.drag.as_ref().unwrap().target.is_some());
        assert_eq!(
            rt.state
                .sidebar
                .dnd
                .drag
                .as_ref()
                .unwrap()
                .target
                .as_ref()
                .unwrap()
                .side,
            Side::Inside
        );
        rt.pointer_up(x, y);
        rt.frame(0.3);
        rt.frame(0.4);
        assert!(rt.state.sidebar.dnd.drag.is_none());
        assert_eq!(
            rt.state.records.block("page-notes").unwrap().parent_id(),
            Some("page-home")
        );
        assert!(
            rows(&rt.state, SectionKind::Private)
                .iter()
                .any(|r| r.page_id == "page-notes" && r.depth == 1)
        );
        let ops = rt.state.sidebar.dnd.undo.clone().unwrap();
        rt.update(move |s, tx| s.undo_archive(ops.clone(), tx));
        rt.frame(0.5);
        assert_eq!(
            rt.state.records.block("page-notes").unwrap().parent_table(),
            Some("space")
        );
        assert!(
            rows(&rt.state, SectionKind::Private)
                .iter()
                .any(|r| r.page_id == "page-notes")
        );
    }
    #[test]
    fn favorites_cannot_move_pages_into_tree_and_escape_cancels() {
        let mut rt = runtime();
        let [x, y] = drag(
            &mut rt,
            "sb-Favorites-page-page-home",
            "sb-Private-page-page-notes",
        );
        assert!(rt.state.sidebar.dnd.drag.as_ref().unwrap().target.is_none());
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert_eq!(
            rt.state.records.block("page-home").unwrap().parent_table(),
            Some("space")
        );
        drag(
            &mut rt,
            "sb-Private-page-page-notes",
            "sb-Private-page-page-home",
        );
        rt.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.4);
        assert!(rt.state.sidebar.dnd.drag.is_none());
        rt.pointer_up(x, y);
        rt.frame(0.5);
        assert_eq!(
            rt.state.records.block("page-notes").unwrap().parent_table(),
            Some("space")
        );
    }
    #[test]
    fn rejected_drop_rolls_back_without_waiting_for_network() {
        let mut rt = runtime();
        let [x, y] = drag(
            &mut rt,
            "sb-Private-page-page-notes",
            "sb-Private-page-page-home",
        );
        rt.pointer_up(x, y);
        rt.frame(0.3);
        let ids: Vec<_> = rt.state.sidebar.dnd.pending.keys().cloned().collect();
        assert_eq!(ids.len(), 1);
        rollback(&mut rt.state, &ids);
        assert_eq!(
            rt.state.records.block("page-notes").unwrap().parent_table(),
            Some("space")
        );
        assert!(rt.state.sidebar.dnd.undo.is_none());
    }

    #[test]
    fn pointer_favorite_reorder_shows_line_and_updates_only_bookmarks() {
        let mut rt = runtime();
        let (x, y) = rt.find("sb-Favorites-page-page-home").unwrap();
        // Upper part of the first favorite row: drops before it.
        let (_, first_y) = rt.find("sb-Favorites-page-page-projects").unwrap();
        let target_y = first_y - 10.0;
        rt.pointer_down(x, y);
        rt.pointer_move(120.0, target_y);
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(
            rt.state
                .sidebar
                .dnd
                .drag
                .as_ref()
                .unwrap()
                .target
                .as_ref()
                .unwrap()
                .side,
            Side::Before
        );
        assert!(rt.find("sidebar-drop-line").is_some());
        rt.pointer_up(120.0, target_y);
        rt.frame(0.3);
        assert_eq!(
            rt.state
                .records
                .space_view("sv-1")
                .unwrap()
                .bookmarked_pages()
                .collect::<Vec<_>>(),
            ["page-home", "page-projects"]
        );
        assert_eq!(
            rt.state.records.block("page-home").unwrap().parent_table(),
            Some("space")
        );
    }

    #[test]
    fn favorite_toggle_retires_stale_reorder_undo() {
        let mut rt = runtime();
        let (x, y) = rt.find("sb-Favorites-page-page-home").unwrap();
        // Upper part of the first favorite row: drops before it.
        let (_, first_y) = rt.find("sb-Favorites-page-page-projects").unwrap();
        let target_y = first_y - 10.0;
        rt.pointer_down(x, y);
        rt.pointer_move(120.0, target_y);
        rt.frame(0.1);
        rt.frame(0.2);
        rt.pointer_up(120.0, target_y);
        rt.frame(0.3);
        assert!(rt.state.sidebar.dnd.undo.is_some());
        rt.update(|s, tx| s.toggle_favorite("page-notes", tx));
        rt.frame(0.4);
        assert!(rt.state.sidebar.dnd.undo.is_none());
        assert!(rt.state.toasts.active().iter().all(|t| t.action.is_none()));
        assert_eq!(
            rt.state.records.space_view("sv-1").unwrap().bookmarked_pages().collect::<Vec<_>>(),
            ["page-notes", "page-home", "page-projects"]
        );
    }

    #[test]
    fn hovering_closed_target_expands_without_releasing() {
        let mut rt = runtime();
        drag(
            &mut rt,
            "sb-Private-page-page-notes",
            "sb-Private-page-page-home",
        );
        assert!(!rt.state.sidebar.is_expanded("page-home"));
        rt.update(|s, tx| {
            poll(s, 1.0, tx);
        });
        rt.frame(1.0);
        assert!(rt.state.sidebar.is_expanded("page-home"));
        assert!(rt.state.sidebar.dnd.drag.is_some());
    }

    #[test]
    fn ordinary_click_still_opens_page_without_a_drag() {
        let mut rt = runtime();
        let (x, y) = rt.find("sb-Private-page-page-notes").unwrap();
        rt.pointer_down(x, y);
        rt.frame(0.05);
        assert!(rt.state.sidebar.dnd.drag.is_none());
        assert!(rt.find("sidebar-drag-preview").is_none());
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.current_page(), Some("page-notes"));
        assert!(rt.state.sidebar.dnd.drag.is_none());
        assert!(rt.state.sidebar.dnd.press.is_none());
        assert!(rt.state.sidebar.dnd.pending.is_empty());
    }

    #[test]
    fn drag_state_starts_only_past_the_threshold() {
        let mut rt = runtime();
        let (x, y) = rt.find("sb-Private-page-page-notes").unwrap();
        rt.pointer_down(x, y);
        rt.frame(0.05);
        assert!(rt.state.sidebar.dnd.drag.is_none());
        assert!(rt.find("sidebar-drag-preview").is_none());
        // Movement below the drag threshold stays a press.
        rt.pointer_move(x + 2.0, y + 2.0);
        rt.frame(0.1);
        assert!(rt.state.sidebar.dnd.drag.is_none());
        assert!(rt.find("sidebar-drag-preview").is_none());
        // Crossing the threshold starts the drag and shows the ghost.
        rt.pointer_move(x + 12.0, y);
        rt.frame(0.2);
        assert!(rt.state.sidebar.dnd.drag.is_some());
        assert!(rt.find("sidebar-drag-preview").is_some());
        rt.pointer_up(x + 12.0, y);
        rt.frame(0.3);
        assert!(rt.state.sidebar.dnd.drag.is_none());
        assert!(rt.state.sidebar.dnd.press.is_none());
        assert!(rt.find("sidebar-drag-preview").is_none());
    }

    #[test]
    fn pointer_moves_private_page_to_team_and_preserves_favorite_list() {
        let mut rt = runtime();
        let [x, y] = drag(
            &mut rt,
            "sb-Private-page-page-notes",
            "sb-Teamspaces-team-team-1",
        );
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert_eq!(
            rt.state.records.block("page-notes").unwrap().parent_table(),
            Some("team")
        );
        assert!(
            rows(&rt.state, SectionKind::Teamspaces)
                .iter()
                .any(|r| r.page_id == "page-notes")
        );
        assert_eq!(
            rt.state
                .records
                .space_view("sv-1")
                .unwrap()
                .bookmarked_pages()
                .collect::<Vec<_>>(),
            ["page-projects", "page-home"]
        );
    }

    #[test]
    fn edge_hover_scrolls_while_pointer_is_stationary() {
        let mut rt = runtime();
        rt.update(|s,tx| {
            use notion_model::{Pointer,Record};
            use serde_json::json;
            let mut value=s.records.get("space_view","sv-1").unwrap().value.clone();
            for n in 0..40 {
                let id=format!("extra-{n}");
                s.records.insert(Pointer::block(&id,"space-1"),Record::new(json!({"id":id,"type":"page","alive":true,"space_id":"space-1","parent_id":"space-1","parent_table":"space","content":[]}),None));
                value["private_pages"].as_array_mut().unwrap().push(json!(id));
            }
            s.records.insert(Pointer::new("space_view","sv-1",Some("space-1".into())),Record::new(value,None));
            tx.instant();
        });
        rt.frame(0.05);
        drag(
            &mut rt,
            "sb-Private-page-page-notes",
            "sb-Private-page-page-home",
        );
        for n in 0..8 {
            rt.update(move |s, tx| {
                let v = s.sidebar.dnd.viewport;
                s.sidebar.dnd.drag.as_mut().unwrap().point = [120.0, v[1] + v[3] - 5.0];
                poll(s, 0.4 + n as f64 * 0.02, tx);
            });
            rt.frame(0.4 + n as f64 * 0.02);
        }
        assert!(rt.state.sidebar.dnd.scroll.get() > 0.0);
    }
}
