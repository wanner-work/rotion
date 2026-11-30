//! The app shell: unified titlebar with the tab strip, the content area
//! with breadcrumbs, and the root-mounted overlays (workspace menu, row
//! menu, quick find, toasts).

use crate::quick_find::{FindHit, QuickFind};
use crate::state::{AppState, Phase};
use crate::tabs::Location;
use crate::{page_host, session, sidebar};
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, Cx, El, Icon, Key, KeyEvent, ScrollSpec, Tx, col, row, text};

/// The titlebar's height (macOS traffic lights sit inside it).
pub const TITLEBAR_H: f32 = 44.0;

/// The root view: phase-switched.
pub fn root_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let pal = Pal::from_cx(cx);
    match s.phase {
        Phase::Launching => session::launching_view(s, cx),
        Phase::Onboarding => session::onboarding_view(s, cx),
        Phase::Ready => shell(s, cx, &pal),
    }
}

fn shell(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(pal.bg)
        .child(titlebar(s, cx, pal))
        .child(
            row()
                .key("shell-body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(sidebar::sidebar_view(s, cx, pal))
                .child(
                    col()
                        .key("content")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .fill(pal.bg)
                        .child(breadcrumbs(s, pal))
                        .child(page_host::page_view(s, cx, pal)),
                ),
        );
    if s.workspace_menu {
        root = root.child(
            sidebar::workspace_menu(s, pal)
                .anchored("workspace-switcher", rune::Side::Bottom, rune::Align::Start, 4.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.workspace_menu = false;
                    tx.instant();
                }),
        );
    }
    if let Some(menu) = s.row_menu.clone() {
        root = root.child(
            sidebar::row_menu(s, &menu, pal)
                .anchored(menu.row_key.clone(), rune::Side::Bottom, rune::Align::End, 4.0)
                .modal_tx(true, |s: &mut AppState, tx| {
                    s.row_menu = None;
                    tx.instant();
                }),
        );
    }
    if s.quick_find.open {
        root = root.child(quick_find_overlay(s, pal));
    }
    root = root.child(toast_stack(s, pal));
    root
}

// ----------------------------------------------------------------------
// Titlebar: traffic-light inset, quick find, tab strip, new tab.
// ----------------------------------------------------------------------

fn titlebar(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let lights = cx.titlebar_inset();
    let leading = (lights + 10.0).max(16.0);
    let mut bar = row()
        .key("titlebar")
        .w_full()
        .h(TITLEBAR_H)
        .pl(leading)
        .pr(10.0)
        .gap(8.0)
        .center_y()
        .fill(pal.sidebar_bg)
        .window_drag();

    // Quick find trigger.
    bar = bar.child(
        row()
            .key("quick-find-button")
            .role("button")
            .label("Quick find")
            .h(28.0)
            .px(9.0)
            .gap(7.0)
            .center_y()
            .radius(6.0)
            .fill(pal.surface)
            .border(1.0, pal.border)
            .hover_fill(pal.hover)
            .on_press_tx(|s: &mut AppState, tx| {
                s.quick_find.open(false);
                tx.instant();
            })
            .child(icons::ic(&icons::SEARCH, 14.0, pal.text_faint))
            .child(text("Search").font(T::CHROME).color(pal.text_faint))
            .child(widgets::kbd(pal, "⌘P")),
    );

    // Tab strip.
    let mut strip = row().key("tab-strip").grow(1.0).min_w(0.0).gap(4.0);
    for (index, _tab) in s.tabs.tabs.iter().enumerate() {
        let active = index == s.tabs.active;
        let title = tab_title(s, index);
        strip = strip.child(
            rune::memo(
                format!("tab-{index}"),
                (title.clone(), active),
                move || {
                    row()
                        .key(format!("tab-{index}"))
                        .role("tab")
                        .label(title.clone())
                        .h(28.0)
                        .px(9.0)
                        .gap(6.0)
                        .center_y()
                        .radius(6.0)
                        .fill(if active { pal.surface } else { Color::TRANSPARENT })
                        .border(1.0, if active { pal.border } else { Color::TRANSPARENT })
                        .hover_fill(if active { pal.surface } else { pal.hover })
                        .on_press_tx(move |s: &mut AppState, tx| {
                            if s.tabs.active != index {
                                s.tabs.save_active_scroll();
                                s.tabs.active = index;
                                s.open_current_page(tx);
                                tx.instant();
                            }
                        })
                        .child(
                            text(title)
                                .font(T::CHROME_MEDIUM)
                                .color(if active { pal.text } else { pal.text_muted })
                                .truncate()
                                .grow(1.0),
                        )
                        .child(
                            row()
                                .key("tab-close")
                                .size(16.0, 16.0)
                                .center()
                                .radius(4.0)
                                .hover_fill(pal.active)
                                .role("button")
                                .label("Close tab")
                                .no_window_drag()
                                .on_press_tx(move |s: &mut AppState, tx| {
                                    s.tabs.close(index);
                                    s.open_current_page(tx);
                                    s.persist_tabs();
                                    tx.instant();
                                })
                                .child(icons::ic(&icons::X, 12.0, pal.text_faint)),
                        )
                },
            ),
        );
    }
    bar = bar.child(strip);

    // New tab.
    bar = bar.child(
        row()
            .key("new-tab")
            .role("button")
            .label("New tab")
            .size(28.0, 28.0)
            .center()
            .radius(6.0)
            .hover_fill(pal.hover)
            .no_window_drag()
            .on_press_tx(|s: &mut AppState, tx| {
                s.tabs.new_tab();
                s.quick_find.open(true);
                s.persist_tabs();
                tx.instant();
            })
            .child(icons::ic(&icons::PLUS, 15.0, pal.text_muted)),
    );
    bar
}

fn tab_title(s: &AppState, index: usize) -> String {
    let Some(tab) = s.tabs.tabs.get(index) else { return "New tab".into() };
    let Some(entry) = tab.current() else { return "New tab".into() };
    let id = entry.location.page_id();
    let title = s
        .records
        .get("block", id)
        .map(|record| {
            record.value["properties"]["title"]
                .as_array()
                .map(|segments| {
                    segments
                        .iter()
                        .filter_map(|segment| segment[0].as_str())
                        .collect::<String>()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    if title.is_empty() {
        if entry.location.is_db() { "Database".into() } else { "Untitled".into() }
    } else {
        title
    }
}

// ----------------------------------------------------------------------
// Breadcrumbs in the page header area.
// ----------------------------------------------------------------------

fn breadcrumbs(s: &AppState, pal: &'static Pal) -> El {
    let Some(entry) = s.tabs.active_tab().and_then(|tab| tab.current().cloned()) else {
        return row().key("breadcrumbs").w_full().h(30.0);
    };
    let id = entry.location.page_id().to_owned();
    // Walk the parent chain (closest first).
    let mut chain: Vec<(String, String)> = Vec::new();
    let mut current = Some(id);
    let mut guard = 0;
    while let Some(block_id) = current
        && guard < 10
    {
        guard += 1;
        let Some(record) = s.records.get("block", &block_id) else { break };
        let title = record
            .value["properties"]["title"]
            .as_array()
            .map(|segments| {
                segments
                    .iter()
                    .filter_map(|segment| segment[0].as_str())
                    .collect::<String>()
            })
            .unwrap_or_default();
        let title = if title.is_empty() { "Untitled".to_owned() } else { title };
        chain.push((block_id.clone(), title));
        current = record.value["parent_id"].as_str().map(str::to_owned);
    }
    chain.reverse();
    let workspace = s
        .spaces
        .iter()
        .find(|space| Some(&space.id) == s.active_space.as_ref())
        .map(|space| space.name.clone());
    let had_workspace = workspace.is_some();

    let mut row_el = row()
        .key("breadcrumbs")
        .w_full()
        .h(30.0)
        .px(96.0)
        .gap(4.0)
        .center_y();
    if let Some(workspace) = workspace {
        row_el = row_el.child(
            text(workspace)
                .font(T::CHROME_SMALL)
                .color(pal.text_faint)
                .truncate(),
        );
    }
    for (block_id, title) in chain {
        if had_workspace || !chain_starts_at_zero(&block_id, &title) {
            row_el = row_el.child(
                text("/").font(T::CHROME_SMALL).color(pal.text_faint),
            );
        }
        let owned = block_id.clone();
        row_el = row_el.child(
            text(title)
                .key(format!("crumb-{block_id}"))
                .font(T::CHROME_SMALL)
                .color(pal.text_muted)
                .truncate()
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.open_location(Location::Page(owned.clone()), false, tx);
                })
                .hover_fill(pal.hover)
                .radius(4.0),
        );
    }
    row_el
}

fn chain_starts_at_zero(_block_id: &str, _title: &str) -> bool {
    false
}

// ----------------------------------------------------------------------
// Quick find overlay.
// ----------------------------------------------------------------------

fn quick_find_overlay(s: &AppState, pal: &'static Pal) -> El {
    let overlay = col()
        .key("quick-find-overlay")
        .w_full()
        .h_full()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let scrim = col()
        .key("qf-scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(Color::BLACK.alpha(0.18));
    let dialog = quick_find_dialog(s, pal).modal_tx(true, |s: &mut AppState, tx| {
        s.quick_find.close();
        tx.instant();
    });
    overlay
        .child(scrim)
        .child(row().key("qf-slot").w_full().pt(72.0).center().child(dialog))
}

fn quick_find_dialog(s: &AppState, pal: &'static Pal) -> El {
    let field = rune::text_input(&s.quick_find.query, T::CHROME_LARGE)
        .key("quick-find-input")
        .label("Search pages")
        .single_line()
        .grow(1.0)
        .px(0.0)
        .py(12.0)
        .color(pal.text)
        .placeholder("Search pages…", pal.text_faint)
        .caret(pal.caret, pal.text_selection)
        .on_edit(|s: &mut AppState| &mut s.quick_find.query)
        .on_input_change(|s: &mut AppState, tx| {
            s.quick_find_changed();
            tx.request_poll();
        })
        .on_input_key(|s: &mut AppState, event: &KeyEvent, tx: &mut Tx| quick_find_key(s, event, tx));

    let mut list = col().w(560.0).max_h(330.0).gap(2.0).py(4.0);
    if s.quick_find.hits.is_empty() {
        list = list.child(
            row().w_full().h(36.0).px(10.0).center_y().child(
                text("No results")
                    .font(T::CHROME)
                    .color(pal.text_faint),
            ),
        );
    }
    for (index, hit) in s.quick_find.hits.iter().enumerate() {
        list = list.child(find_row(s, hit, index == s.quick_find.selected, pal));
    }
    let footer = row()
        .w(560.0)
        .h(34.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .child(kbd_keys(pal, &[&icons::ARROW_UP, &icons::ARROW_DOWN]))
        .child(text("navigate").font(T::CHROME_SMALL).color(pal.text_faint))
        .child(kbd_keys(pal, &[&icons::CORNER_DOWN_LEFT]))
        .child(
            text(if s.quick_find.new_tab { "open in new tab" } else { "open" })
                .font(T::CHROME_SMALL)
                .color(pal.text_faint),
        )
        .child(kbd_keys(pal, &[&icons::COMMAND, &icons::CORNER_DOWN_LEFT]))
        .child(text("new tab").font(T::CHROME_SMALL).color(pal.text_faint));

    let search_row = row()
        .w_full()
        .h(46.0)
        .px(14.0)
        .gap(10.0)
        .center_y()
        .child(icons::ic(&icons::SEARCH, 17.0, pal.text_faint))
        .child(field);
    col()
        .key("quick-find")
        .radius(10.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .shadow(8.0, 28.0, pal.shadow)
        .child(search_row)
        .child(
            col()
                .key("qf-list")
                .w(560.0)
                .max_h(330.0)
                .py(4.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(list.grow(1.0)),
        )
        .child(footer)
}

fn find_row(s: &AppState, hit: &FindHit, selected: bool, pal: &'static Pal) -> El {
    let page_id = hit.page_id.clone();
    let title = hit.title.clone();
    let breadcrumb = hit.breadcrumb.clone().unwrap_or_default();
    let new_tab = s.quick_find.new_tab;
    row()
        .key(format!("qf-{}", hit.page_id))
        .role("option")
        .label(title.clone())
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(if selected { pal.active } else { Color::TRANSPARENT })
        .hover_fill(pal.hover)
        .on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Page(page_id.clone()), new_tab, tx);
            s.quick_find.close();
        })
        .child(match &hit.icon {
            Some(icon) => text(icon.clone()).font(T::CHROME).color(pal.text_muted),
            None => icons::ic(&icons::FILE_TEXT, 16.0, pal.text_muted),
        })
        .child(
            hit_title(hit, selected, pal)
                .font(T::CHROME)
                .color(if selected { pal.text } else { pal.text_muted })
                .truncate()
                .grow(1.0),
        )
        .children((!breadcrumb.is_empty()).then(|| {
            text(breadcrumb)
                .font(T::CHROME_SMALL)
                .color(pal.text_faint)
                .truncate()
                .w_fit()
        }))
}

/// The hit title with matched ranges emphasised.
fn hit_title(hit: &FindHit, selected: bool, pal: &Pal) -> El {
    if hit.ranges.is_empty() {
        return text(hit.title.clone());
    }
    let spans: Vec<rune::Span> = hit
        .ranges
        .iter()
        .map(|&(start, end)| {
            let mut span = rune::Span::new(start, end);
            span.weight = Some(600.0);
            span.color = Some(if selected { pal.text } else { pal.accent });
            span
        })
        .collect();
    rune::rich(hit.title.clone(), spans)
}

/// Keyboard handling inside the quick find field.
pub fn quick_find_key(s: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    match (&event.key, event.mods) {
        (Key::Escape, _) => {
            s.quick_find.close();
            tx.instant();
            true
        }
        (Key::Down, _) => {
            let moved = s.quick_find.move_selection(1);
            if moved {
                tx.instant();
            }
            moved
        }
        (Key::Up, _) => {
            let moved = s.quick_find.move_selection(-1);
            if moved {
                tx.instant();
            }
            moved
        }
        (Key::Enter, mods) => {
            let new_tab = s.quick_find.new_tab || mods.cmd;
            if let Some(hit) = s.quick_find.selected_hit().cloned() {
                let location = QuickFind::open_location(&hit);
                s.open_location(location, new_tab, tx);
                s.quick_find.close();
            } else if let Some(hit) = s.quick_find.hits.first().cloned() {
                let location = QuickFind::open_location(&hit);
                s.open_location(location, new_tab, tx);
                s.quick_find.close();
            }
            true
        }
        _ => false,
    }
}

// ----------------------------------------------------------------------
// Toasts, pinned bottom-right.
// ----------------------------------------------------------------------

/// True when a toast action is an archive undo.
fn action_is_undo(action: &crate::toasts::ToastAction) -> bool {
    matches!(action, crate::toasts::ToastAction::UndoArchive { .. })
}

/// The inverse ops of an undo action (empty for other actions).
fn undo_ops(action: &crate::toasts::ToastAction) -> Vec<notion_model::Operation> {
    match action {
        crate::toasts::ToastAction::UndoArchive { ops } => ops.clone(),
    }
}

/// A keycap holding small stroke icons (arrows, Return, Command).
fn kbd_keys(pal: &'static Pal, keys: &[&'static Icon]) -> El {
    row()
        .px(4.0)
        .h(18.0)
        .gap(2.0)
        .center()
        .radius(4.0)
        .border(1.0, pal.border)
        .children(keys.iter().map(|key| icons::ic(key, 12.0, pal.text_muted)))
}

fn toast_stack(s: &AppState, pal: &'static Pal) -> El {
    let mut stack = col()
        .key("toast-stack")
        .w(340.0)
        .gap(8.0)
        .pin(None, None, Some(20.0), Some(20.0));
    for toast in s.toasts.active().iter().rev() {
        let id = toast.id;
        let action = toast.action.as_ref().map(|(label, toast_action)| {
            let action = toast_action.clone();
            row()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(5.0)
                .hover_fill(pal.active)
                .role("button")
                .label(label.clone())
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.toasts.dismiss(id);
                    if action_is_undo(&action) {
                        let ops = undo_ops(&action);
                        s.undo_archive(ops, tx);
                    }
                })
                .child(text(label.clone()).font(T::CHROME_SMALL).color(pal.accent))
        });
        let close = widgets::icon_button(
            pal,
            "Dismiss",
            icons::ic(&icons::X, 12.0, pal.text_faint),
            move |s: &mut AppState, tx| {
                s.toasts.dismiss(id);
                tx.instant();
            },
        )
        .size(20.0, 20.0);
        let controls = row()
            .gap(2.0)
            .center_y()
            .children(action)
            .child(close);
        stack = stack.child(widgets::toast(pal, &toast.message, Some(controls)));
    }
    stack
}