//! Native shell composition: a tinted window base, optional base-layer
//! sidebar and one rounded, hairline-edged page panel. Overlays mount at the
//! root so panel clipping never traps them.

use crate::state::{AppState, Phase, RowMenu};
use crate::tabs::Location;
use crate::{palette, session, sidebar, titlebar};
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Cx, El, col, row, text};

pub use crate::titlebar::TITLEBAR_H;

pub fn root_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let pal = Pal::from_cx(cx);
    match s.phase {
        Phase::Launching => session::launching_view(s, cx),
        Phase::Onboarding => session::onboarding_view(s, cx),
        Phase::Ready => shell(s, cx, pal),
    }
}

fn shell(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let body = row()
        .key("shell-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(notion_ui::style::SHELL_GUTTER)
        .pt(notion_ui::style::SHELL_GUTTER)
        .pb(notion_ui::style::SHELL_GUTTER)
        .gap(if s.sidebar_hidden { 0.0 } else { notion_ui::style::SHELL_GUTTER })
        .child(sidebar::sidebar_view(s, cx, pal))
        .child(page_panel(s, cx, pal));

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .on_paste_content(|s: &mut AppState, content, tx| {
            if matches!(s.tabs.active_tab().and_then(|tab| tab.current()).map(|entry| &entry.location), Some(Location::Page(_))) {
                AppState::editor_lens(s).on_paste(content, tx);
            }
        })
        .fill(pal.sidebar_bg)
        .child(titlebar::titlebar_view(s, cx, pal))
        .child(body);
    if s.workspace_menu {
        root = root.child(
            sidebar::workspace_menu(s, pal)
                .anchored("workspace-switcher", rune::Side::Top, rune::Align::Start, 6.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.workspace_menu = false;
                    tx.instant();
                }),
        );
    }
    if let Some(menu) = s.row_menu.clone() {
        root = root.child(
            sidebar::row_menu(s, &menu, pal)
                .anchored(menu.row_key.clone(), rune::Side::Bottom, rune::Align::End, 6.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.row_menu = None;
                    tx.instant();
                }),
        );
    }
    if s.quick_find.open {
        root = root.child(palette::overlay(s, pal));
    }
    root.child(toast_stack(s, pal))
}

fn page_panel(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    col()
        .key("page-panel")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .fill(pal.bg)
        .radius(notion_ui::style::PANEL_RADIUS)
        .border(1.0, pal.border)
        .clip_soft(0.0)
        .motion(rune::Spring::new(0.24, 0.0))
        .child(panel_header(s, pal))
        .child(crate::page_host::page_view(s, cx, pal).grow(1.0).min_h(0.0))
}

fn panel_header(s: &AppState, pal: &'static Pal) -> El {
    let mut header = row()
        .key("page-header")
        .w_full()
        .h(48.0)
        .pl(12.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .child(breadcrumbs(s, pal).grow(1.0).shrink().min_w(0.0));
    header = header.children(status_chip(s, pal));
    if let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current()) {
        let id = entry.location.page_id();
        if s.records.get("block", id).is_some() && s.sync.refreshing_page(id) {
            header = header.child(crate::loading::spinner(14.0, pal.text_faint).key("page-refresh"));
        }
    }
    if let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current()) {
        let page_id = entry.location.page_id().to_owned();
        header = header.child(
            widgets::icon_button(
                pal,
                "Page actions",
                icons::ic(&icons::MORE_HORIZONTAL, 16.0, pal.text_muted),
                move |s: &mut AppState, tx| {
                    s.row_menu = Some(RowMenu { page_id: page_id.clone(), row_key: "page-more".into() });
                    s.workspace_menu = false;
                    tx.instant();
                },
            )
            .key("page-more")
            .no_window_drag(),
        );
    }
    header
}

fn breadcrumbs(s: &AppState, pal: &'static Pal) -> El {
    let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current().cloned()) else {
        return row().key("breadcrumbs").h(28.0).center_y().child(
            text("New tab").font(T::CHROME_MEDIUM).color(pal.text_muted),
        );
    };
    let location = entry.location.clone();
    let id = location.page_id().to_owned();

    let mut chain: Vec<(String, String)> = Vec::new();
    let mut current = Some(id);
    let mut guard = 0;
    while let Some(block_id) = current && guard < 10 {
        guard += 1;
        let Some(record) = s.records.get("block", &block_id) else { break };
        let title = s.records.display_title(&block_id);
        chain.push((block_id.clone(), if title.is_empty() { "Untitled".into() } else { title }));
        current = record.value["parent_id"].as_str().map(str::to_owned);
        // A database entry's parent is its collection: show the database block that
        // holds it (like Notion) and continue from there.
        if record.value["parent_table"].as_str() == Some("collection") {
            current = current
                .and_then(|collection| s.records.get("collection", &collection))
                .and_then(|collection| collection.value["parent_id"].as_str().map(str::to_owned));
        }
    }
    chain.reverse();
    let last = chain.len().saturating_sub(1);
    let mut crumbs = row().key("breadcrumbs").min_w(0.0).h(30.0).center_y();
    let mut first = true;

    // Workspace: rounded avatar + muted name (like the reference: "[N] notion / … / [icon] Current").
    if let Some(space) = s.spaces.iter().find(|space| Some(&space.id) == s.active_space.as_ref()) {
        crumbs = crumbs.child(
            row()
                .key("crumb-workspace")
                .h(28.0)
                .px(6.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .shrink()
                .min_w(0.0)
                .child(crate::icon_view::workspace(s, space.icon.as_deref(), &space.name, &space.id, pal, 18.0))
                .child(text(space.name.clone()).font(T::CHROME).color(pal.text_muted).truncate().max_w(160.0)),
        );
        first = false;
    }
    for (index, (block_id, title)) in chain.into_iter().enumerate() {
        let active = index == last;
        if !first {
            crumbs = crumbs.child(slash(pal));
        }
        first = false;
        let mut item = row()
            .key(format!("crumb-{block_id}"))
            .h(28.0)
            .px(6.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .hover_fill(pal.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .role("button")
            .label(title.clone())
            .max_w(if active { 360.0 } else { 200.0 })
            .shrink()
            .min_w(0.0)
            .no_window_drag();
        if active {
            // Only the current page carries its icon, like the reference.
            let icon = titlebar::page_icon(s, &location)
                .map(|icon| crate::icon_view::page(s, Some(&icon), location.page_id(), pal, 18.0))
                .unwrap_or_else(|| {
                    icons::ic(if location.is_db() { &icons::TABLE } else { &icons::FILE_TEXT }, 16.0, pal.text_muted)
                });
            item = item.child(icon);
        }
        let target = block_id.clone();
        crumbs = crumbs.child(
            item.cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                let is_db = s.records.block(&target).is_some_and(|b| {
                    matches!(b.block_type(), "collection_view_page" | "collection_view")
                });
                let location = if is_db { Location::Db(target.clone()) } else { Location::Page(target.clone()) };
                s.open_location(location, tx.mods().cmd, tx);
            })
            .child(
                text(title)
                    .font(if active { T::CHROME_MEDIUM } else { T::CHROME })
                    .color(if active { pal.text } else { pal.text_muted })
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            ),
        );
    }
    crumbs
}

fn slash(pal: &Pal) -> El {
    // Equal breathing room on both sides of the separator (items already carry 6pt padding).
    text("/").font(T::CHROME).color(pal.text_faint).px(4.0)
}

fn status_chip(s: &AppState, pal: &'static Pal) -> Option<El> {
    let (icon, label) = if s.wq.is_read_only() {
        (&icons::LOCK, "Sync error".to_owned())
    } else if s.wq.needs_login() {
        (&icons::LOCK, "Logged out".to_owned())
    } else if s.wq.is_offline() {
        (&icons::WIFI_OFF, if s.wq.pending > 0 { format!("Offline – {} changes pending", s.wq.pending) } else { "Offline".into() })
    } else if s.wq.pending > 0 {
        (&icons::CLOUD_OFF, "Syncing…".to_owned())
    } else {
        (&icons::CHECK, "All changes synced".to_owned())
    };
    Some(
        row()
            .key("sync-status")
            .h(24.0)
            .px(8.0)
            .gap(6.0)
            .center_y()
            .radius(6.0)
            .fill(pal.hover)
            .child(icons::ic(icon, 13.0, pal.text_muted))
            .child(text(label).font(T::CHROME_SMALL).color(pal.text_muted)),
    )
}

fn action_is_undo(action: &crate::toasts::ToastAction) -> bool {
    matches!(action, crate::toasts::ToastAction::UndoArchive { .. })
}

fn undo_ops(action: &crate::toasts::ToastAction) -> Vec<notion_model::Operation> {
    match action {
        crate::toasts::ToastAction::UndoArchive { ops } => ops.clone(),
    }
}

fn toast_stack(s: &AppState, pal: &'static Pal) -> El {
    let mut stack = col()
        .key("toast-stack")
        .w(360.0)
        .gap(8.0)
        .pin(None, None, Some(18.0), Some(18.0));
    for toast in s.toasts.active().iter().rev() {
        let id = toast.id;
        let action = toast.action.as_ref().map(|(label, toast_action)| {
            let action = toast_action.clone();
            row()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(pal.hover)
                .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
                .role("button")
                .label(label.clone())
                .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                    s.toasts.dismiss(id);
                    if action_is_undo(&action) {
                        let ops = undo_ops(&action);
                        s.undo_archive(ops, tx);
                    }
                })
                .child(text(label.clone()).font(T::CHROME_SMALL).color(pal.text))
        });
        let close = widgets::icon_button(
            pal,
            "Dismiss",
            icons::ic(&icons::X, 13.0, pal.text_faint),
            move |s: &mut AppState, tx| {
                s.toasts.dismiss(id);
                tx.instant();
            },
        )
        .size(22.0, 22.0);
        let controls = row().gap(3.0).center_y().children(action).child(close);
        stack = stack.child(widgets::toast(pal, &toast.message, Some(controls)).w_full());
    }
    stack
}
