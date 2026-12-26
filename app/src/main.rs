//! Rotion: the app entry point. State, poll and keyboard routing
//! live here; the shell's views are in shell.rs.

//! The scene fixture is one deep json! literal.
#![recursion_limit = "256"]

mod uploads;

mod activity;
mod blocks_scene;
mod columns_scene;
mod covers;
mod db;
mod diagnostics;
mod file_blocks;
mod flows;
mod fonts;
mod fuzzy;
mod icon_view;
mod image_blocks;
mod live;
mod loading;
mod move_prompt;
mod page_find;
mod page_host;
mod page_scene;
mod palette;
mod preview;
mod quick_find;
mod quick_look;
mod report;
mod scene;
mod session;
mod shell;
mod showcase_scene;
mod sidebar;
mod sidebar_dnd;
mod sidebar_tree;
mod state;
mod tabs;
mod titlebar;
mod toasts;
mod toc_scene;
mod updater;
mod windows;
mod writes;

mod sync;
mod sync_progress;
#[cfg(test)]
mod shell_tests;

use rune::{App, AppSpec, KeyEvent, Titlebar, Tx, Waker};
use state::{AppEvent, AppState};

/// The app spec: fast first frame (no I/O in init), workers start in
/// on_ready, scenes for headless verification.
fn spec() -> AppSpec<AppState> {
    AppSpec {
        scenes: scene::scenes(),
        fonts: notion_ui::style::CHROME_FONTS,
        families: ("Inter", "ui-monospace"),
        min_size: Some((720.0, 480.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Rotion", (1280.0, 800.0), AppState::new, shell::root_view)
    }
}

fn main() {
    // `--version` prints and exits before anything starts: the updater runs a staged build this
    // way once, so macOS checks the new executable before the restart, not during it.
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("rotion {}", updater::VERSION);
        return;
    }
    // Headless scenes and snapshots must not leave a crash report for the real app.
    if !std::env::args().any(|arg| arg.starts_with("--scene") || arg.starts_with("--snap")) {
        report::install_crash_hook();
    }
    let app = App::new(spec())
        .titlebar(Titlebar::new(shell::TITLEBAR_H).traffic_lights(shell::LIGHTS_X, shell::CHROME_INSET))
        .standard_menus()
        .menu_item(rune::MenuItem::new("Check for Updates…", updater::menu_check).id("check-for-updates"))
        .menu_item(
            rune::MenuItem::new("Quick Find", menu_quick_find)
                .id("quick-find")
                .menu("File")
                .key_equivalent(shortcut("cmd+k"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Toggle Sidebar", menu_toggle_sidebar)
                .id("toggle-sidebar")
                .menu("View")
                .key_equivalent(shortcut("cmd+s"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("New Tab", menu_new_tab)
                .id("new-tab")
                .menu("File")
                .key_equivalent(shortcut("cmd+t"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Close Tab", menu_close_tab)
                .id("close-tab")
                .menu("File")
                .key_equivalent(shortcut("cmd+w"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Reopen Closed Tab", menu_reopen_closed_tab)
                .id("reopen-closed-tab")
                .menu("File")
                .key_equivalent(shortcut("cmd+shift+t"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Move Tab to New Window", windows::move_active_tab)
                .id("move-tab-window")
                .menu("File")
                .key_equivalent(shortcut("cmd+shift+n"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("New Subpage", menu_new_subpage)
                .id("new-subpage")
                .menu("File")
                .key_equivalent(shortcut("cmd+n"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Find…", page_find::open)
                .id("find")
                .menu("Edit")
                .key_equivalent(shortcut("cmd+f"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Find Next", menu_find_next)
                .id("find-next")
                .menu("Edit")
                .key_equivalent(shortcut("cmd+g"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Find Previous", menu_find_previous)
                .id("find-previous")
                .menu("Edit")
                .key_equivalent(shortcut("cmd+shift+g"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Back", menu_back)
                .id("nav-back")
                .menu("Navigate")
                .key_equivalent(shortcut("cmd+bracketleft"))
                .keys_first(),
        )
        .menu_item(
            rune::MenuItem::new("Forward", menu_forward)
                .id("nav-forward")
                .menu("Navigate")
                .key_equivalent(shortcut("cmd+bracketright"))
                .keys_first(),
        )
        .on_focus(|s: &mut AppState, focused: bool, tx: &mut Tx| {
            if focused {
                s.focus_refresh(tx);
            }
        })
        .on_ime(|s: &mut AppState, ev: &rune::Ime, tx: &mut Tx| {
            s.phase == state::Phase::Ready && AppState::editor_lens(s).on_ime(ev, tx)
        })
        .on_modifiers(|s: &mut AppState, mods: rune::Mods, _| {
            s.cmd_held = mods.cmd;
        })
        .turn_scope(windows::enter_turn, windows::leave_turn)
        // Closing the main window ends the app, the second window with it (its tabs are saved
        // with the main strip and come back there).
        .on_close(|s: &mut AppState, tx| {
            s.save_for_exit();
            if windows::any_second_open() {
                tx.quit();
            }
        })
        .on_quit(|s: &mut AppState, _| {
            s.save_for_exit();
            updater::install_on_quit(s);
        });

    // The first frame is up: start the slow work (keychain, store) now,
    // never before.
    let handle = app.handle();
    windows::set_main_app(handle.clone());
    let app = app.settle_ready(std::time::Duration::from_secs(90), live::ready);
    app.on_ready(move |window| {
        windows::set_main_window(window.clone());
        handle.update(|s: &mut AppState, tx: &mut Tx| {
            s.start_from_keychain(tx);
            if let Some(crash) = report::take_last_crash() {
                s.toasts.report("Rotion quit unexpectedly last time", crash, tx.clock());
            }
            tx.instant();
        });
    })
    .run();
}

fn shortcut(s: &str) -> rune::Shortcut {
    s.parse().expect("valid shortcut")
}

/// Attaches the waker and the worker event channel.
fn setup(s: &mut AppState, waker: Waker) {
    let (tx, rx) = crossbeam_channel::unbounded::<AppEvent>();
    s.events_tx = Some(tx);
    s.events = Some(rx);
    s.quick_find.remote.set_waker(waker.clone());
    // Pictures, icons and files show in the second window too: their workers wake both.
    let shared = windows::shared_waker(waker.clone());
    s.icons.setup(shared.clone());
    s.images.setup(shared.clone());
    s.files.setup(shared);
    crate::db::properties::init_timezone(waker.clone());
    windows::set_main_waker(waker.clone());
    s.waker = Some(waker);
}

/// The tick: drain workers, apply results, advance timers. Returns true
/// only when visible state changed.
fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut changed = windows::poll_main(s, tx);
    changed |= s.icons.poll();
    changed |= s.images.poll();
    changed |= s.poll_files(tx);
    changed |= s.drain_events(tx);
    changed |= s.drain_pump(tx);
    changed |= s.drain_worker(tx);
    if changed {
        // Pictures, icons, files and server answers land here; the second window may show them.
        windows::wake_seconds();
    }
    changed |= s.drain_quick_find(tx);
    if s.phase == state::Phase::Ready
        && let Some(tab) = s.tabs.active_tab_mut()
    {
        changed |= tab.editor.poll(tx, AppState::editor_lens);
    }
    changed |= s.drain_editor_effects(tx);
    changed |= s.refresh_flattened();
    changed |= s.advance_timers(now, tx);
    changed |= shell::poll_sync_spinner(s, now, tx);
    changed |= sync_progress::poll(s, now, tx);
    changed |= sidebar_dnd::poll(s, now, tx);
    changed |= updater::poll(s, now, tx);
    changed |= live::poll(s, tx);
    changed
}

/// Global shortcuts (headless and when nothing else has focus); the menu
/// items with keys_first route here too.
pub(crate) fn on_key(s: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == rune::Key::Escape && s.sidebar.dnd.drag.is_some() {
        s.sidebar.dnd.drag = None;
        tx.instant();
        return true;
    }
    if s.phase != state::Phase::Ready {
        return false;
    }
    if event.is_command('z') && s.tabs.active_tab().and_then(|t| t.current()).is_some_and(|e| e.location.is_db()) && s.db_undo.is_some() {
        let ops = s.db_undo.take().unwrap();
        s.undo_archive(ops, tx);
        true
    } else if event.is_command('k') || event.is_command('p') {
        menu_quick_find(s, tx);
        true
    } else if event.is_command('f') {
        page_find::open(s, tx);
        true
    } else if event.is_command('g') {
        page_find::step(s, !event.mods.shift, tx);
        true
    } else if event.is_command('n') && event.mods.shift {
        windows::move_active_tab(s, tx);
        true
    } else if s.role.is_second() && ((event.is_command('s') && !event.mods.shift) || event.is_command('\\')) {
        // The second window has no sidebar.
        true
    } else if (event.is_command('s') && !event.mods.shift) || event.is_command('\\') {
        // ⌘S (⌘\ still works); ⌘⇧S stays the editor's strikethrough.
        menu_toggle_sidebar(s, tx);
        true
    } else if event.is_command('t') && event.mods.shift {
        menu_reopen_closed_tab(s, tx);
        true
    } else if event.is_command('t') {
        menu_new_tab(s, tx);
        true
    } else if event.is_command('w') {
        menu_close_tab(s, tx);
        true
    } else if event.is_command('n') {
        menu_new_subpage(s, tx);
        true
    } else if event.is_command('[') {
        menu_back(s, tx);
        true
    } else if event.is_command(']') {
        menu_forward(s, tx);
        true
    } else {
        false
    }
}

/// ⌘K: the search; the chosen page opens in the current tab.
pub fn menu_quick_find(s: &mut AppState, tx: &mut Tx) {
    open_quick_find(s, false, tx);
}

/// Opens the same search palette for ⌘K and ⌘T; `new_tab` only decides
/// where the chosen page opens.
fn open_quick_find(s: &mut AppState, new_tab: bool, tx: &mut Tx) {
    activity::log(if new_tab { "Opened search for a new tab (⌘T)" } else { "Opened search (⌘K)" });
    s.row_menu = None;
    s.tab_menu = None;
    s.workspace_menu = false;
    s.quick_find.open(new_tab);
    s.quick_find_changed();
    tx.focus_when_shown("quick-find-input", false);
    tx.instant();
}

pub fn menu_toggle_sidebar(s: &mut AppState, tx: &mut Tx) {
    activity::log(if s.sidebar_hidden { "Showed the sidebar" } else { "Hid the sidebar" });
    s.sidebar_hidden = !s.sidebar_hidden;
    s.workspace_menu = false;
    s.row_menu = None;
    tx.motion(SIDEBAR_SPRING);
}

/// The sidebar's show/hide spring, shared by the sidebar column and the toggle's glyph.
pub const SIDEBAR_SPRING: rune::Spring = rune::Spring::new(0.24, 0.0);

/// ⌘T / "+": open the search without creating a tab yet; the chosen page
/// then opens in a new tab (closing the search creates nothing).
pub(crate) fn menu_new_tab(s: &mut AppState, tx: &mut Tx) {
    open_quick_find(s, true, tx);
}

fn menu_close_tab(s: &mut AppState, tx: &mut Tx) {
    titlebar::close_tab(s, s.tabs.active, tx);
}

/// ⌘⇧T: reopens the most recently closed tab.
fn menu_reopen_closed_tab(s: &mut AppState, tx: &mut Tx) {
    titlebar::reopen_closed_tab(s, tx);
}

fn menu_new_subpage(s: &mut AppState, tx: &mut Tx) {
    activity::log("New subpage (⌘N)");
    s.new_subpage(tx);
}

fn menu_find_next(s: &mut AppState, tx: &mut Tx) {
    page_find::step(s, true, tx);
}

fn menu_find_previous(s: &mut AppState, tx: &mut Tx) {
    page_find::step(s, false, tx);
}

fn menu_back(s: &mut AppState, tx: &mut Tx) {
    activity::log("Back (⌘[)");
    s.go_history(false, tx);
}

fn menu_forward(s: &mut AppState, tx: &mut Tx) {
    activity::log("Forward (⌘])");
    s.go_history(true, tx);
}
