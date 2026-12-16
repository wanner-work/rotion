//! Second windows: reduced windows next to the main one, as many as wanted. Each shows only its
//! tabs (with "+"), back/forward, a "Main window" button and the page; no sidebar, no update
//! button. Tabs move between all windows as in a browser: a tab dragged out of a strip opens a
//! new window floating under the pointer, a window's only tab carries its window, and a tab
//! dropped onto another window's strip docks there. Also the tab menu and ⇧⌘N.
//!
//! Every window runs an `AppState`. What they share (records, store, sync, caches, workspace,
//! ...) lives in one place at a time: Rune's `turn_scope` moves it into the state of the window
//! whose turn it is and back into a stash after the turn (`swap_shared`). The windows of one
//! event loop take turns, never two at once, so each turn sees the whole shared state. What
//! stays per window: tabs, menus, popovers, quick find, find on page, the image viewer, toasts.
//!
//! Only the main window drains the workers (sync, write pump, caches); a change made in one
//! window's turn (`RecordMap::revision`, toggles) marks every other window dirty and wakes it,
//! so its editor drops stale layouts and redraws.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rune::{App, AppSpec, Titlebar, Tx, Waker};

use crate::state::{AppState, Phase};
use crate::tabs::{MovedTab, TabsSnapshot};

/// Which window an `AppState` belongs to: the main one or a second window (by its id).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    #[default]
    Main,
    Second(u32),
}

impl Role {
    pub fn is_second(self) -> bool {
        matches!(self, Role::Second(_))
    }
}

/// Who holds the shared parts right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Window(Role),
    Stash,
}

impl Default for Holder {
    fn default() -> Self {
        Holder::Window(Role::Main)
    }
}

/// One open second window, as the others see it.
#[derive(Default)]
struct Link {
    /// To bring it to the front, place and close it.
    handle: Option<rune::WindowHandle>,
    waker: Option<Waker>,
    /// Tabs on their way here (and the slot to put them before).
    inbox: Vec<(MovedTab, Option<usize>)>,
    /// Another window changed shared state: drop stale layouts, redraw.
    dirty: bool,
    /// Its tabs and their workspace, saved with the main strip so a quit keeps them (they come
    /// back in the main window).
    strip: Option<(Option<String>, TabsSnapshot)>,
    /// The page it shows, polled for remote changes like the main one's.
    page: Option<String>,
    /// @-mention results (the main window drains the searches).
    mentions: Vec<(u64, Vec<notion_editor::MentionResult>)>,
    /// It closes without handing its tabs back (a tear-off taken back).
    discard: bool,
}

/// Cross-window state; lives on the UI thread only.
#[derive(Default)]
struct Bridge {
    holder: Holder,
    /// Nesting of turns (a turn never starts inside another window's, but guard anyway).
    depth: u32,
    /// The shared parts between turns (only while `holder == Stash`).
    stash: Option<Box<AppState>>,
    /// An empty box reused for the next stash.
    spare: Option<Box<AppState>>,
    /// What the shared state looked like when the current turn began.
    turn_start: (u64, u64),
    /// The open second windows.
    seconds: BTreeMap<u32, Link>,
    next_id: u32,
    main_window: Option<rune::WindowHandle>,
    main_app: Option<rune::AppHandle<AppState>>,
    main_waker: Option<Waker>,
    /// A tab dragged in one window is over another window's strip. That window shows it and
    /// answers with `cross_slot`.
    cross: Option<Cross>,
    /// Where the hovered strip would take the tab.
    cross_slot: Option<usize>,
    /// Tabs on their way to the main window, with their workspace and slot.
    to_main: Vec<(Option<String>, MovedTab, Option<usize>)>,
    dirty_main: bool,
    /// A second window's strip changed: the main window saves all tabs.
    persist_main: bool,
}

/// A dragged tab over a window's strip.
#[derive(Clone, Debug)]
struct Cross {
    target: Role,
    /// The pointer in the target's window points.
    point: [f32; 2],
    location: crate::tabs::Location,
    /// Where the pointer holds the tab, from its left edge.
    grab_in_tab: f32,
}

impl Bridge {
    fn waker(&self, role: Role) -> Option<Waker> {
        match role {
            Role::Main => self.main_waker.clone(),
            Role::Second(id) => self.seconds.get(&id).and_then(|link| link.waker.clone()),
        }
    }
}

thread_local! {
    static BRIDGE: RefCell<Bridge> = RefCell::default();
}

fn with<R>(f: impl FnOnce(&mut Bridge) -> R) -> R {
    BRIDGE.with(|bridge| f(&mut bridge.borrow_mut()))
}

/// Swaps every shared field of two states.
fn swap_shared(a: &mut AppState, b: &mut AppState) {
    macro_rules! swap {
        ($($field:ident),* $(,)?) => { $( std::mem::swap(&mut a.$field, &mut b.$field); )* };
    }
    swap!(
        phase, session, store, logout_job, records, client_id, toggles_open, expanded_page_properties,
        spaces, active_space, sidebar, rebuild, last_synced_at, icons, images, files, updater, wq,
        pending_writes, awaiting_refresh, force_refresh, waiting_uploads, sync, db, db_rows_cache, db_views, prefetched, page_loaded_at, db_queried_at, sidebar_requested,
        page_errors, toggles_version, onboarding, onboarding_note, events_tx, events,
    );
}

fn shared_mark(s: &AppState) -> (u64, u64) {
    (rune::Tracked::untracked(&s.records).revision(), s.toggles_version)
}

/// `turn_scope` enter: the shared parts move into this window's state.
pub fn enter_turn(s: &mut AppState) {
    with(|b| {
        b.depth += 1;
        if b.depth > 1 {
            return;
        }
        if b.holder == Holder::Stash
            && let Some(mut stash) = b.stash.take()
        {
            swap_shared(s, &mut stash);
            b.spare = Some(stash);
            b.holder = Holder::Window(s.role);
        }
        if b.holder == Holder::Window(s.role) {
            b.turn_start = shared_mark(s);
        }
    });
}

/// `turn_scope` leave: the shared parts go back to the stash while a second window is open,
/// and a change made in this turn wakes the other windows.
pub fn leave_turn(s: &mut AppState) {
    let wakes = with(|b| {
        b.depth = b.depth.saturating_sub(1);
        if b.depth > 0 || b.holder != Holder::Window(s.role) {
            return Vec::new();
        }
        let mut wakes = Vec::new();
        if let Role::Second(id) = s.role
            && let Some(link) = b.seconds.get_mut(&id)
        {
            link.page = s.active_location().map(|l| l.page_id().to_owned());
        }
        if shared_mark(s) != b.turn_start {
            if s.role != Role::Main {
                b.dirty_main = true;
                wakes.extend(b.main_waker.clone());
            }
            for (id, link) in b.seconds.iter_mut() {
                if s.role != Role::Second(*id) {
                    link.dirty = true;
                    wakes.extend(link.waker.clone());
                }
            }
        }
        if s.role != Role::Main || !b.seconds.is_empty() {
            let mut stash = b.spare.take().unwrap_or_default();
            swap_shared(s, &mut stash);
            b.stash = Some(stash);
            b.holder = Holder::Stash;
        }
        wakes
    });
    for wake in wakes {
        wake();
    }
}

/// The main window's own handle (its `on_ready`).
pub fn set_main_window(handle: rune::WindowHandle) {
    with(|b| b.main_window = Some(handle));
}

/// The main window's app handle (to bring it to the front) and waker.
pub fn set_main_app(handle: rune::AppHandle<AppState>) {
    with(|b| b.main_app = Some(handle));
}

pub fn set_main_waker(waker: Waker) {
    with(|b| b.main_waker = Some(waker));
}

/// The second windows' wakers for other threads (image decoders, downloads), each with the flag
/// that makes its next poll redraw.
static SECOND_WAKERS: Mutex<Vec<(u32, Arc<AtomicBool>, Waker)>> = Mutex::new(Vec::new());

/// Something the second windows may show changed (a picture decoded, a server answer merged):
/// they redraw. Callable from any thread.
pub fn wake_seconds() {
    let wakers: Vec<Waker> = SECOND_WAKERS
        .lock()
        .map(|all| {
            all.iter()
                .map(|(_, redraw, wake)| {
                    redraw.store(true, Ordering::Relaxed);
                    wake.clone()
                })
                .collect()
        })
        .unwrap_or_default();
    for wake in wakers {
        wake();
    }
}

fn take_redraw(id: u32) -> bool {
    SECOND_WAKERS
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|(i, _, _)| *i == id).map(|(_, redraw, _)| redraw.swap(false, Ordering::Relaxed)))
        .unwrap_or(false)
}

/// The main window's waker for the caches' worker threads, waking the second windows too.
pub fn shared_waker(main: Waker) -> Waker {
    Arc::new(move || {
        main();
        wake_seconds();
    })
}

pub fn any_second_open() -> bool {
    with(|b| !b.seconds.is_empty())
}

/// The pages the second windows show (for the open-page poll).
pub fn second_pages() -> Vec<String> {
    with(|b| b.seconds.values().filter_map(|link| link.page.clone()).collect())
}

/// The second windows' tabs (open there, or on their way back) to save with the main strip of
/// workspace `space`.
pub fn second_tabs_for(space: Option<&str>) -> Vec<MovedTab> {
    with(|b| {
        let mut tabs = Vec::new();
        for link in b.seconds.values() {
            let Some((strip_space, strip)) = link.strip.as_ref() else { continue };
            if strip_space.as_deref() != space {
                continue;
            }
            for (index, (entries, cursor)) in strip.entries.iter().enumerate() {
                if !entries.is_empty() {
                    let pinned = strip.pinned.get(index).copied().unwrap_or(false);
                    tabs.push(MovedTab { entries: entries.clone(), cursor: *cursor, pinned });
                }
            }
        }
        for (tab_space, moved, _) in &b.to_main {
            if tab_space.as_deref() == space {
                tabs.push(moved.clone());
            }
        }
        tabs
    })
}

/// A second window's strip changed: mirror it and have the main window save.
pub fn second_tabs_changed(s: &AppState) {
    let Role::Second(id) = s.role else { return };
    let snapshot = s.tabs.snapshot();
    let wake = with(|b| {
        if let Some(link) = b.seconds.get_mut(&id) {
            link.strip = Some((s.tabs_space.clone(), snapshot));
        }
        b.persist_main = true;
        b.main_waker.clone()
    });
    if let Some(wake) = wake {
        wake();
    }
}

/// @-mention results the main window received; a second window's editor may have asked.
pub fn mention_results(req: u64, results: Vec<notion_editor::MentionResult>) {
    let wakes: Vec<Waker> = with(|b| {
        b.seconds
            .values_mut()
            .filter_map(|link| {
                link.mentions.push((req, results.clone()));
                link.waker.clone()
            })
            .collect()
    });
    for wake in wakes {
        wake();
    }
}

// ======================================================================
// Moving tabs
// ======================================================================

/// Tab menu / ⇧⌘N: a main-window tab gets a new window of its own, a second window's tab goes
/// back to the main window.
pub fn move_tab(s: &mut AppState, index: usize, tx: &mut Tx) {
    crate::activity::log("Moved tab to another window");
    match s.role {
        Role::Main => move_tab_to_new(s, index, tx),
        Role::Second(_) => move_tab_to(s, index, Role::Main, None, tx),
    }
}

/// Tab menu: tab `index` gets a new window of its own.
pub fn move_tab_to_new(s: &mut AppState, index: usize, tx: &mut Tx) {
    s.tab_menu = None;
    s.tab_drag = None;
    let real_tabs = s.tabs.tabs.iter().filter(|tab| tab.current().is_some()).count();
    // A second window's only tab already has a window of its own.
    if s.tabs.tabs.get(index).is_none_or(|tab| tab.current().is_none()) || (s.role.is_second() && real_tabs < 2) {
        return;
    }
    let Some(moved) = s.tabs.take(index) else { return };
    open_second(s, moved);
    s.restore_active_scroll(tx);
    s.open_current_page(tx);
    s.persist_tabs();
    tx.instant();
}

/// Moves tab `index` into `target`'s strip, before its tab `slot` (or at the end).
fn move_tab_to(s: &mut AppState, index: usize, target: Role, slot: Option<usize>, tx: &mut Tx) {
    s.tab_menu = None;
    s.tab_drag = None;
    if target == s.role || s.tabs.tabs.get(index).is_none_or(|tab| tab.current().is_none()) {
        return;
    }
    let Some(moved) = s.tabs.take(index) else { return };
    let space = s.tabs_space.clone();
    let (wake, handle) = with(|b| match target {
        Role::Main => {
            b.to_main.push((space, moved, slot));
            (b.main_waker.clone(), None)
        }
        Role::Second(id) => match b.seconds.get_mut(&id) {
            Some(link) => {
                link.inbox.push((moved, slot));
                (link.waker.clone(), link.handle.clone())
            }
            None => (None, None),
        },
    });
    if let Some(wake) = wake {
        wake();
    }
    match handle {
        Some(handle) => handle.focus(),
        None => focus_main(),
    }
    if s.role.is_second() && s.tabs.tabs.iter().all(|tab| tab.current().is_none()) {
        // The last tab left: the window closes.
        tx.close_window();
    } else {
        s.restore_active_scroll(tx);
        s.open_current_page(tx);
        s.persist_tabs();
    }
    tx.instant();
}

/// The active tab to its own window, or back to the main window (⇧⌘N).
pub fn move_active_tab(s: &mut AppState, tx: &mut Tx) {
    if s.phase != Phase::Ready {
        return;
    }
    move_tab(s, s.tabs.active, tx);
}

/// Brings the main window to the front.
pub fn focus_main() {
    if let Some(app) = with(|b| b.main_app.clone()) {
        app.focus();
    }
}

/// Opens a new second window holding `tab`, cascaded from this one.
fn open_second(s: &AppState, tab: MovedTab) -> u32 {
    open_second_with(s, tab, None, None)
}

/// Opens a new second window holding `tab`, at `position` (its frame's top-left in desktop
/// pixels: opened under the pointer for a drag, it opens without taking focus) and `size`
/// (physical pixels). Returns its id.
fn open_second_with(s: &AppState, tab: MovedTab, position: Option<(i32, i32)>, size: Option<(u32, u32)>) -> u32 {
    let space = s.tabs_space.clone().or_else(|| s.active_space.clone());
    let id = with(|b| {
        b.next_id += 1;
        let id = b.next_id;
        b.seconds.insert(id, Link { inbox: vec![(tab, None)], ..Link::default() });
        id
    });
    NEW_WINDOW.with(|cell| *cell.borrow_mut() = Some((id, space)));
    let app = App::new(spec())
        .titlebar(Titlebar::new(crate::shell::TITLEBAR_H).traffic_lights(crate::shell::LIGHTS_X, crate::shell::CHROME_INSET))
        .turn_scope(enter_turn, leave_turn)
        .on_ime(|s: &mut AppState, ev: &rune::Ime, tx: &mut Tx| {
            s.phase == Phase::Ready && AppState::editor_lens(s).on_ime(ev, tx)
        })
        .on_modifiers(|s: &mut AppState, mods: rune::Mods, _| {
            s.cmd_held = mods.cmd;
        })
        .on_close(second_closed);
    // Torn out under the pointer, it opens without taking focus: the dragging window keeps the
    // press (losing focus would cancel the drag). Releasing the tab focuses it.
    let app = if position.is_some() { app.open_inactive() } else { app };
    let mut window = rune::WindowSpec::from_app(format!("second-{id}"), app);
    if size.is_some() {
        window.options.physical_size = size;
    }
    match position {
        Some(position) => window.options.position = Some(position),
        // Cascaded from the window it came from.
        None => {
            if let Some(placement) = handle_of(s.role).and_then(|h| h.placement()) {
                let step = (28.0 * placement.scale) as i32;
                window.options.position = Some((placement.position.0 + step, placement.position.1 + step));
            }
        }
    }
    let handle = rune::open_window(window);
    with(|b| {
        if let Some(link) = b.seconds.get_mut(&id) {
            link.handle = Some(handle);
        }
    });
    id
}

thread_local! {
    /// The next second window's id and workspace (its init can't take arguments).
    static NEW_WINDOW: RefCell<Option<(u32, Option<String>)>> = const { RefCell::new(None) };
}

fn spec() -> AppSpec<AppState> {
    AppSpec {
        fonts: notion_ui::style::CHROME_FONTS,
        families: ("Inter", "ui-monospace"),
        min_size: Some((520.0, 400.0)),
        setup: Some(setup_second),
        poll: Some(poll_second),
        on_key: Some(crate::on_key),
        ..AppSpec::new("Rotion", (1040.0, 760.0), new_second, crate::shell::root_view)
    }
}

fn new_second() -> AppState {
    let mut s = AppState::new();
    let (id, space) = NEW_WINDOW.with(|cell| cell.borrow_mut().take()).unwrap_or((0, None));
    s.role = Role::Second(id);
    s.sidebar_hidden = true;
    s.tabs_space = space;
    s.tabs.new_tab();
    s
}

fn setup_second(s: &mut AppState, waker: Waker) {
    s.quick_find.remote.set_waker(waker.clone());
    if let Role::Second(id) = s.role {
        with(|b| {
            if let Some(link) = b.seconds.get_mut(&id) {
                link.waker = Some(waker.clone());
            }
        });
        if let Ok(mut all) = SECOND_WAKERS.lock() {
            all.push((id, Arc::new(AtomicBool::new(false)), waker.clone()));
        }
        // Tabs may have arrived before it could be woken.
        waker();
    }
    s.waker = Some(waker);
}

/// A second window closes: its tabs go back to the main window.
fn second_closed(s: &mut AppState, _tx: &mut Tx) {
    let Role::Second(id) = s.role else { return };
    let space = s.tabs_space.clone();
    let tabs: Vec<MovedTab> = (0..s.tabs.tabs.len()).rev().filter_map(|index| s.tabs.take(index)).collect();
    let wake = with(|b| {
        let link = b.seconds.remove(&id).unwrap_or_default();
        if !link.discard {
            for moved in tabs.into_iter().rev().chain(link.inbox.into_iter().map(|(tab, _)| tab)) {
                if !moved.entries.is_empty() {
                    b.to_main.push((space.clone(), moved, None));
                }
            }
        }
        if b.cross.as_ref().is_some_and(|cross| cross.target == s.role) {
            b.cross = None;
            b.cross_slot = None;
        }
        b.main_waker.clone()
    });
    if let Ok(mut all) = SECOND_WAKERS.lock() {
        all.retain(|(i, _, _)| *i != id);
    }
    if let Some(wake) = wake {
        wake();
    }
}

/// Closes second window `id` without handing its tabs back.
fn discard_second(id: u32) {
    let handle = with(|b| {
        b.seconds.get_mut(&id).and_then(|link| {
            link.discard = true;
            link.handle.clone()
        })
    });
    if let Some(handle) = handle {
        handle.close();
    }
}

/// The second window's "Main window" button: its tabs go back, it closes.
pub fn back_to_main(_s: &mut AppState, tx: &mut Tx) {
    crate::activity::log("Sent tabs back to the main window");
    focus_main();
    tx.close_window();
}

// ======================================================================
// Dragging tabs between windows (as Chrome's TabDragController does)
// ======================================================================
//
// A dragged tab is attached to a strip or drags a window. Attached to its own strip it reorders
// there. When the pointer leaves the strip (15 pt of vertical magnetism), it detaches: a new
// window the size of this one opens under the pointer with the tab and follows it (a second
// window's only tab drags its own window instead). Over another window's strip (the topmost
// window under the pointer, never the dragged one) it attaches there: the dragged window hides,
// the hovered window comes to the front and the tab shows in its strip, the tabs making room.
// Leaving that strip detaches again. Released attached, the tab lands in that strip; released
// detached, the window stays where it is. Escape puts everything back. Hovering a window (not
// its strip) for 750 ms while dragging a window brings that window to the front.
//
// The pointer stays with the window where the drag began (a focus change would end the drag),
// so nothing here takes focus before the release: windows open inactive, hide by turning
// transparent and come forward without activating.

/// Where a tab drag stands towards the windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragMode {
    /// Attached to its own strip: reordering there.
    #[default]
    Strip,
    /// Detached: dragging its window.
    Window,
    /// Attached to another window's strip.
    Over(Role),
}

/// The windows' part of a tab drag.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowDrag {
    pub mode: DragMode,
    /// The window the detached tab drags: a new one opened for it, or this one when it is a
    /// second window's only tab.
    floating: Option<Role>,
    /// This window's frame position at the start (Escape puts a dragged window back there).
    origin: Option<(i32, i32)>,
    /// The window (not its strip) hovered while dragging a window, and since when.
    hovering: Option<(Role, f64)>,
}

/// Vertical magnetism of a strip: how far above and below it the pointer still counts as on it.
const MAGNETISM: f32 = 15.0;
/// Where a second window's first tab starts (after the traffic lights), so a window opened under
/// the pointer has the tab right there.
const SECOND_FIRST_TAB_X: f32 = 90.0;
/// How long a window must be hovered while dragging a window before it comes to the front.
const BRING_TO_FRONT_SECS: f64 = 0.75;

fn handle_of(role: Role) -> Option<rune::WindowHandle> {
    with(|b| match role {
        Role::Main => b.main_window.clone(),
        Role::Second(id) => b.seconds.get(&id).and_then(|link| link.handle.clone()),
    })
}

/// Every window, the main one and the second ones.
fn all_windows() -> Vec<Role> {
    let mut roles = vec![Role::Main];
    roles.extend(with(|b| b.seconds.keys().map(|id| Role::Second(*id)).collect::<Vec<_>>()));
    roles
}

/// A desktop point in `role`'s window points, when it lies within the window's content.
fn local_in(role: Role, screen: (i32, i32)) -> Option<[f32; 2]> {
    let placement = handle_of(role)?.placement()?;
    if placement.minimized || placement.scale <= 0.0 {
        return None;
    }
    let scale = placement.scale;
    let x = (screen.0 - placement.content_position.0) as f64 / scale;
    let y = (screen.1 - placement.content_position.1) as f64 / scale;
    let w = placement.content_size.0 as f64 / scale;
    let h = placement.content_size.1 as f64 / scale;
    (x >= 0.0 && y >= -(MAGNETISM as f64) && x <= w && y <= h).then_some([x as f32, y as f32])
}

/// Whether a point (window points) is on that window's tab strip, with the magnetism.
fn on_strip(point: [f32; 2]) -> bool {
    point[1] >= -MAGNETISM && point[1] <= crate::shell::TITLEBAR_H + MAGNETISM
}

/// The topmost of our windows under a desktop point, but none of `skip`, with the point in it.
fn window_at(screen: (i32, i32), skip: &[Role]) -> Option<(Role, [f32; 2])> {
    let hits: Vec<(Role, [f32; 2], Option<u32>)> = all_windows()
        .into_iter()
        .filter(|role| !skip.contains(role))
        .filter_map(|role| {
            let point = local_in(role, screen)?;
            Some((role, point, handle_of(role).and_then(|h| h.window_number())))
        })
        .collect();
    let order = front_to_back();
    hits.into_iter()
        .min_by_key(|(_, _, number)| number.and_then(|n| order.iter().position(|o| *o == n as isize)).unwrap_or(usize::MAX))
        .map(|(role, point, _)| (role, point))
}

/// Our visible windows' numbers, frontmost first.
#[cfg(target_os = "macos")]
fn front_to_back() -> Vec<isize> {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return Vec::new() };
    // No options: this app's visible windows on this space.
    let numbers = objc2_app_kit::NSWindow::windowNumbersWithOptions(objc2_app_kit::NSWindowNumberListOptions(0), mtm);
    numbers.map(|numbers| numbers.iter().map(|n| n.integerValue()).collect()).unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn front_to_back() -> Vec<isize> {
    Vec::new()
}

/// Runs `f` with `role`'s AppKit window.
#[cfg(target_os = "macos")]
fn with_ns_window(role: Role, f: impl FnOnce(&objc2_app_kit::NSWindow)) {
    use rune::raw_window_handle::RawWindowHandle;
    let Some(handle) = handle_of(role) else { return };
    let _ = handle.with_raw_handle(|raw| {
        if let RawWindowHandle::AppKit(appkit) = raw.as_raw() {
            // SAFETY: the UI thread; the view lives while the handle lends it.
            let view: &objc2_app_kit::NSView = unsafe { appkit.ns_view.cast().as_ref() };
            if let Some(window) = view.window() {
                f(&window);
            }
        }
    });
}

/// Hides or shows a window by its transparency: it keeps the pointer of a drag it began, and
/// showing it again never activates it.
fn set_shown(role: Role, shown: bool) {
    #[cfg(target_os = "macos")]
    with_ns_window(role, |window| window.setAlphaValue(if shown { 1.0 } else { 0.0 }));
    #[cfg(not(target_os = "macos"))]
    if let Some(handle) = handle_of(role) {
        handle.set_visible(shown);
    }
}

/// Brings a window to the front without activating it (that would end the drag).
fn bring_to_front(role: Role) {
    #[cfg(target_os = "macos")]
    with_ns_window(role, |window| window.orderFront(None));
}

/// Puts `role`'s window so that the point `grab` (window points) sits under `screen`.
fn place_under(role: Role, screen: (i32, i32), grab: [f32; 2], scale: f64) {
    if let Some(handle) = handle_of(role) {
        handle.set_position(frame_under(screen, grab, scale));
    }
}

fn frame_under(screen: (i32, i32), grab: [f32; 2], scale: f64) -> (i32, i32) {
    (screen.0 - (grab[0] as f64 * scale).round() as i32, screen.1 - (grab[1] as f64 * scale).round() as i32)
}

/// Tells a window that a tab hovers its strip (or that none does any more), and wakes it.
fn set_cross(cross: Option<Cross>) {
    let wakes = with(|b| {
        let before = b.cross.as_ref().map(|c| c.target);
        let after = cross.as_ref().map(|c| c.target);
        if before != after {
            b.cross_slot = None;
        }
        b.cross = cross;
        [before.and_then(|role| b.waker(role)), after.and_then(|role| b.waker(role))]
    });
    for wake in wakes.into_iter().flatten() {
        wake();
    }
}

/// A tab drag moved. Returns true when the windows handle it (detached, or attached to another
/// strip); false leaves it to the own strip's reordering.
pub fn drag_moved(s: &mut AppState, event: &rune::Drag, tx: &mut Tx) -> bool {
    let (Some(mut drag), Some(screen)) = (s.tab_drag.clone(), event.screen_point()) else { return false };
    if s.phase != Phase::Ready || s.tabs.tabs.get(drag.source).is_none_or(|tab| tab.current().is_none()) {
        return false;
    }
    let role = s.role;
    let own = handle_of(role).and_then(|h| h.placement());
    let scale = own.as_ref().map(|p| p.scale).filter(|s| *s > 0.0).unwrap_or(2.0);
    let mut win = drag.win;
    if win.origin.is_none() {
        win.origin = own.as_ref().map(|p| p.position);
    }
    // A second window's only tab: dragging it drags its window from the start.
    let real_tabs = s.tabs.tabs.iter().filter(|tab| tab.current().is_some()).count();
    if win.floating.is_none() && role.is_second() && real_tabs == 1 {
        win.floating = Some(role);
        win.mode = DragMode::Window;
    }
    let skip: Vec<Role> = win.floating.into_iter().collect();
    let under = window_at(screen, &skip);
    let strip = under.filter(|(_, point)| on_strip(*point));
    let location = s.tabs.tabs[drag.source].current().map(|entry| entry.location.clone());
    match strip {
        // Its own strip: attached there again (a window dragged for it hides).
        Some((target, _)) if target == role => {
            if let Some(floating) = win.floating {
                set_shown(floating, false);
            }
            win.mode = DragMode::Strip;
            set_cross(None);
        }
        Some((target, point)) => {
            if let Some(floating) = win.floating {
                set_shown(floating, false);
            }
            if win.mode != DragMode::Over(target) {
                bring_to_front(target);
            }
            win.mode = DragMode::Over(target);
            set_cross(location.map(|location| Cross { target, point, location, grab_in_tab: drag.grab_in_tab }));
        }
        None => {
            set_cross(None);
            let grab = match win.floating {
                Some(floating) if floating == role => drag.grab,
                _ => [SECOND_FIRST_TAB_X + drag.grab_in_tab, drag.grab[1]],
            };
            match win.floating {
                Some(floating) => {
                    place_under(floating, screen, grab, scale);
                    if win.mode != DragMode::Window {
                        set_shown(floating, true);
                    }
                }
                // Detached for the first time: a window of its own opens under the pointer.
                None => win.floating = Some(Role::Second(open_for_drag(s, &drag, frame_under(screen, grab, scale)))),
            }
            win.mode = DragMode::Window;
            // Hovering another window for a while brings it to the front.
            let now = tx.clock();
            win.hovering = match (under.map(|(role, _)| role), win.hovering) {
                (Some(hovered), Some((was, since))) if hovered == was => {
                    if now - since >= BRING_TO_FRONT_SECS {
                        bring_to_front(hovered);
                        Some((hovered, f64::INFINITY))
                    } else {
                        Some((was, since))
                    }
                }
                (Some(hovered), _) => Some((hovered, now)),
                (None, _) => None,
            };
        }
    }
    let ours = win.mode != DragMode::Strip;
    drag.away = ours && win.floating != Some(role);
    if ours {
        drag.target = None;
        drag.offset = 0.0;
    }
    drag.win = win;
    s.tab_drag = Some(drag);
    ours
}

/// Opens a window the size of this one under the pointer with a copy of the dragged tab; the
/// original leaves this strip if the drag ends with the tab there. Returns the window's id.
fn open_for_drag(s: &mut AppState, drag: &crate::titlebar::TabDrag, position: (i32, i32)) -> u32 {
    let tab = &mut s.tabs.tabs[drag.source];
    tab.save_scroll();
    let copy = MovedTab { entries: tab.entries.clone(), cursor: tab.cursor, pinned: false };
    let size = handle_of(s.role).and_then(|h| h.placement()).map(|p| p.content_size);
    open_second_with(s, copy, Some(position), size)
}

/// A tab drag ended. Returns true when the windows took it; false leaves the drop to the strip.
pub fn drag_released(s: &mut AppState, _event: &rune::Drag, tx: &mut Tx) -> bool {
    let Some(drag) = s.tab_drag.clone() else { return false };
    let win = drag.win;
    let slot = with(|b| b.cross_slot);
    set_cross(None);
    let opened = win.floating.filter(|floating| *floating != s.role);
    match win.mode {
        DragMode::Strip => {
            if let Some(Role::Second(id)) = opened {
                discard_second(id);
            }
            return false;
        }
        DragMode::Over(target) => {
            s.tab_drag = None;
            if let Some(Role::Second(id)) = opened {
                discard_second(id);
            }
            move_tab_to(s, drag.source, target, slot, tx);
        }
        DragMode::Window => {
            s.tab_drag = None;
            match opened {
                // The copy lives in the new window now: the original leaves this strip.
                Some(floating) => {
                    s.tabs.take(drag.source);
                    activate(floating);
                    if s.role.is_second() && s.tabs.tabs.iter().all(|tab| tab.current().is_none()) {
                        tx.close_window();
                    } else {
                        s.restore_active_scroll(tx);
                        s.open_current_page(tx);
                        s.persist_tabs();
                    }
                }
                None => activate(s.role),
            }
        }
    }
    tx.animated();
    true
}

/// Escape or a lost pointer: everything goes back where it was.
pub fn drag_cancelled(s: &mut AppState) {
    set_cross(None);
    let Some(drag) = s.tab_drag.as_ref() else { return };
    let win = drag.win;
    match win.floating {
        Some(Role::Second(id)) if Role::Second(id) != s.role => discard_second(id),
        Some(own) => {
            set_shown(own, true);
            if let (Some(origin), Some(handle)) = (win.origin, handle_of(own)) {
                handle.set_position(origin);
            }
        }
        None => {}
    }
}

/// Brings a window to the front and gives it focus (after a drag).
fn activate(role: Role) {
    match role {
        Role::Main => focus_main(),
        Role::Second(_) => {
            if let Some(handle) = handle_of(role) {
                handle.focus();
            }
        }
    }
}

/// This window's strip as a drop target: while a tab from another window hovers it, the tab
/// shows under the pointer and the tabs make room where it would land.
fn poll_drop_target(s: &mut AppState, _tx: &mut Tx) -> bool {
    let role = s.role;
    let Some(cross) = with(|b| b.cross.clone().filter(|cross| cross.target == role)) else {
        return s.incoming.take().is_some();
    };
    let geo = s.tab_geo.borrow().clone();
    let empty = s.tabs.tabs.iter().all(|tab| tab.current().is_none());
    let count = if empty { 0 } else { geo.lefts.len().min(s.tabs.tabs.len()) };
    let width = geo.widths.get(geo.pinned).copied().filter(|w| *w > 0.0).unwrap_or(200.0);
    let x = cross.point[0] - geo.list_x - cross.grab_in_tab;
    let middle = x + width / 2.0;
    let pinned = geo.pinned.min(count);
    let slot = pinned + (pinned..count).filter(|&index| geo.lefts[index] + geo.widths[index] / 2.0 < middle).count();
    with(|b| b.cross_slot = Some(slot));
    s.incoming = Some(crate::titlebar::Incoming { location: cross.location, x: x.max(-geo.list_x), width, slot });
    true
}

// ======================================================================
// Polls
// ======================================================================

/// The main window's part: tabs coming back, changes from the second windows, saving.
pub fn poll_main(s: &mut AppState, tx: &mut Tx) -> bool {
    let (incoming, dirty, persist) = with(|b| {
        (std::mem::take(&mut b.to_main), std::mem::take(&mut b.dirty_main), std::mem::take(&mut b.persist_main))
    });
    let mut changed = dirty | poll_drop_target(s, tx);
    if dirty {
        s.notify_editor_page_changed();
    }
    if !incoming.is_empty() {
        changed = true;
        let mut shown = false;
        for (space, moved, slot) in incoming {
            if space.is_none() || space == s.tabs_space {
                s.tabs.insert_moved(moved, slot, !shown);
                shown = true;
            } else if let Some(space) = space {
                let mut tabs = s.parked_tabs.remove(&space).map(crate::tabs::Tabs::restore).unwrap_or_default();
                tabs.insert_moved(moved, None, false);
                s.parked_tabs.insert(space, tabs.snapshot());
            }
        }
        if shown {
            s.restore_active_scroll(tx);
            s.open_current_page(tx);
        }
        s.persist_tabs();
        tx.instant();
    } else if persist {
        s.persist_tabs();
    }
    changed
}

/// A second window's tick: no workers (the main window drains them), only its own tabs.
fn poll_second(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let Role::Second(id) = s.role else { return false };
    match s.phase {
        Phase::Ready => {}
        // Signed out (or the session expired): the main window shows the login.
        Phase::Onboarding => {
            tx.close_window();
            return false;
        }
        Phase::Launching => return false,
    }
    let (incoming, dirty, mentions) = with(|b| match b.seconds.get_mut(&id) {
        Some(link) => (std::mem::take(&mut link.inbox), std::mem::take(&mut link.dirty), std::mem::take(&mut link.mentions)),
        None => Default::default(),
    });
    let mut changed = dirty || take_redraw(id);
    changed |= poll_drop_target(s, tx);
    if let Some(tab) = s.tabs.active_tab_mut() {
        for (req, results) in mentions {
            tab.editor.set_mention_results(req, results);
            changed = true;
        }
    }
    if dirty {
        s.notify_editor_page_changed();
    }
    // The main window switched workspaces: these tabs belong to the old one.
    if s.tabs_space.is_some() && s.active_space != s.tabs_space {
        tx.close_window();
        return true;
    }
    if !incoming.is_empty() {
        changed = true;
        let count = incoming.len();
        for (index, (moved, slot)) in incoming.into_iter().enumerate() {
            s.tabs.insert_moved(moved, slot, index + 1 == count);
        }
        s.restore_active_scroll(tx);
        s.open_current_page(tx);
        s.persist_tabs();
        tx.instant();
    }
    if let Some(tab) = s.tabs.active_tab_mut() {
        changed |= tab.editor.poll(tx, AppState::editor_lens);
    }
    changed |= s.drain_editor_effects(tx);
    changed |= s.drain_quick_find(tx);
    changed |= s.refresh_flattened();
    changed |= crate::sync_progress::poll(s, now, tx);
    if let Some(due) = s.toasts.advance(now) {
        changed = true;
        tx.wake_at(due);
    }
    changed
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod tests;
