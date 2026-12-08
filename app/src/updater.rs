//! Over-the-air updates, app side: a check 10 s after launch and every two hours on a worker
//! thread (`notion_update`), the found release downloaded, verified and staged in the background,
//! then a "Restart to update" button in the titlebar. Quitting with an update staged installs it
//! on the way out (opencode-rune's install-on-quit). "Check for Updates…" in the app menu checks
//! at once and reports the result as a toast. Off for a bare `cargo run` binary, headless runs and
//! `NOTION_RUNE_DISABLE_UPDATES=1`.

use crossbeam_channel::{Receiver, unbounded};
use notion_update::mac::{Bundle, Staged};
use rune::Tx;

use crate::state::AppState;

/// This build's version, as releases are tagged (`v0.2.0` ↔ `0.2.0`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Downloading { version: String, done: u64, total: u64 },
    /// Staged: restart (or quit) installs it.
    Ready { version: String },
    /// A newer release exists but this bundle can't replace itself (not in a writable folder).
    Blocked { version: String, why: String },
    Failed(String),
}

enum Msg {
    /// The startup probe: the running bundle, and whether to offer moving it to Applications.
    Started { bundle: Option<Bundle>, offer_move: bool, icon: Option<Vec<u8>> },
    /// The move to Applications finished (the moved bundle's path) or failed.
    Moved(Result<std::path::PathBuf, String>),
    UpToDate { latest: String },
    Progress { version: String, done: u64, total: u64 },
    Staged(Staged),
    Blocked { version: String, why: String },
    Failed(String),
}

#[derive(Default)]
pub struct Updater {
    pub status: Status,
    /// The running bundle; `None` keeps the updater off.
    bundle: Option<Bundle>,
    started: bool,
    rx: Option<Receiver<Msg>>,
    /// App-clock seconds of the next automatic check.
    next_check: Option<f64>,
    /// The running check came from the menu: report its result.
    manual: bool,
    staged: Option<Staged>,
    /// The "Move to Applications?" dialog, while shown.
    pub move_prompt: Option<MovePrompt>,
    /// The bundle's icon, decoded for the move dialog.
    pub app_icon: Option<rune::Image>,
    icon_cache: Option<rune::ImageCache>,
    /// The "What's new" dialog after an update, and its notes worker.
    pub whats_new: crate::whats_new::WhatsNew,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MovePrompt {
    pub dont_ask: bool,
    /// The copy is running (an administrator prompt may be up).
    pub busy: bool,
    pub error: Option<String>,
}

impl Updater {
    pub fn enabled(&self) -> bool {
        self.bundle.is_some()
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// The release page of `version` (Blocked: the user downloads it there).
    pub fn release_page(version: &str) -> String {
        format!("https://github.com/{}/releases/tag/v{version}", notion_update::REPO)
    }
}

/// The poll step: starts the updater on the first tick, drains the worker, runs the timer.
pub fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let u = &mut s.updater;
    if !u.started {
        u.started = true;
        if rune::is_headless() {
            return false;
        }
        // Reading the bundle runs PlistBuddy and codesign: off the UI thread.
        let (sender, rx) = unbounded();
        let waker = s.waker.clone();
        u.rx = Some(rx);
        std::thread::Builder::new()
            .name("updater-start".into())
            .spawn(move || {
                let bundle = Bundle::current();
                let offer_move = bundle.as_ref().is_some_and(notion_update::move_app::should_offer);
                let icon = bundle.as_ref().filter(|_| offer_move).and_then(|b| std::fs::read(b.path.join("Contents/Resources/icon.icns")).ok());
                if let Some(bundle) = &bundle {
                    bundle.sweep();
                }
                sender.send(Msg::Started { bundle, offer_move, icon }).ok();
                if let Some(waker) = &waker {
                    waker();
                }
            })
            .ok();
    }
    let mut changed = crate::whats_new::poll(s, tx);
    changed |= drain(s, tx);
    let u = &mut s.updater;
    if let Some(due) = u.next_check {
        if now >= due && !u.busy() && !matches!(u.status, Status::Ready { .. }) {
            u.next_check = Some(now + notion_update::INTERVAL.as_secs_f64());
            changed |= start_check(s, false);
        }
        if let Some(due) = s.updater.next_check {
            tx.wake_at(due);
        }
    }
    changed
}

fn drain(s: &mut AppState, tx: &mut Tx) -> bool {
    let Some(rx) = s.updater.rx.clone() else { return false };
    let mut changed = false;
    let mut done = false;
    let mut report: Option<String> = None;
    while let Ok(msg) = rx.try_recv() {
        changed = true;
        let u = &mut s.updater;
        match msg {
            Msg::Started { bundle, offer_move, icon } => {
                done = true;
                let show_move = offer_move;
                match &bundle {
                    Some(b) if !notion_update::disabled() => {
                        log::info!("updater: on ({}, team {:?})", b.path.display(), b.team);
                        u.next_check = Some(tx.clock() + notion_update::initial_delay().as_secs_f64());
                    }
                    _ => log::info!("updater: off (not running from an app bundle, or disabled)"),
                }
                let updates_on = bundle.is_some() && !notion_update::disabled();
                u.bundle = bundle;
                if updates_on {
                    crate::whats_new::start(s);
                }
                if show_move {
                    show_move_prompt(s, icon);
                }
            }
            Msg::Moved(result) => {
                done = true;
                match result {
                    Ok(moved) => {
                        let finish = u.bundle.as_ref().map(|b| notion_update::move_app::finish_move(b, &moved));
                        match finish {
                            Some(Ok(())) => {
                                log::info!("moved to {}; restarting there", moved.display());
                                s.save_for_exit();
                                tx.quit();
                                return true;
                            }
                            Some(Err(why)) => if let Some(p) = &mut u.move_prompt { p.busy = false; p.error = Some(why) },
                            None => {}
                        }
                    }
                    Err(why) if why == "cancelled" => if let Some(p) = &mut u.move_prompt { p.busy = false },
                    Err(why) => if let Some(p) = &mut u.move_prompt { p.busy = false; p.error = Some(why) },
                }
            }
            Msg::Progress { version, done, total } => u.status = Status::Downloading { version, done, total },
            Msg::UpToDate { latest } => {
                u.status = Status::Idle;
                done = true;
                report = Some(format!("Rotion {VERSION} is up to date (latest release: {latest})"));
            }
            Msg::Staged(staged) => {
                let version = staged.version.clone();
                log::info!("updater: {version} is staged at {}", staged.app.display());
                u.staged = Some(staged);
                u.status = Status::Ready { version: version.clone() };
                done = true;
                report = Some(format!("Update {version} is ready: restart to install it"));
            }
            Msg::Blocked { version, why } => {
                log::warn!("updater: {version} can't install here: {why}");
                u.status = Status::Blocked { version: version.clone(), why: why.clone() };
                done = true;
                report = Some(format!("Update {version} is available. {why}"));
            }
            Msg::Failed(why) => {
                crate::activity::log("Update failed");
                log::warn!("updater: {why}");
                u.status = Status::Failed(why.clone());
                done = true;
                report = Some(format!("Update failed: {why}"));
            }
        }
    }
    if done {
        let manual = std::mem::take(&mut s.updater.manual);
        s.updater.rx = None;
        if !matches!(s.updater.status, Status::Checking | Status::Downloading { .. }) && report.is_none() {
            return changed;
        }
        // An automatic check speaks up only when an update is ready.
        if let Some(message) = report
            && (manual || matches!(s.updater.status, Status::Ready { .. }))
        {
            s.toast(message, tx);
        }
    }
    changed
}

/// Starts a check (and, when a newer release exists, its download) on a worker thread.
fn start_check(s: &mut AppState, manual: bool) -> bool {
    let Some(bundle) = s.updater.bundle.clone() else { return false };
    if s.updater.busy() {
        return false;
    }
    let (sender, rx) = unbounded();
    let waker = s.waker.clone();
    let wake = move || {
        if let Some(waker) = &waker {
            waker();
        }
    };
    s.updater.rx = Some(rx);
    s.updater.manual = manual;
    s.updater.status = Status::Checking;
    std::thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            let send = |msg: Msg| {
                sender.send(msg).ok();
                wake();
            };
            let found = match notion_update::check(VERSION) {
                Ok(Some(found)) => found,
                Ok(None) => {
                    let latest = notion_update::fetch_manifest(VERSION).map(|m| m.version).unwrap_or_else(|_| VERSION.into());
                    return send(Msg::UpToDate { latest });
                }
                Err(why) => return send(Msg::Failed(why)),
            };
            log::info!("updater: {} is available (running {VERSION})", found.version);
            if let Err(why) = bundle.check_replaceable() {
                return send(Msg::Blocked { version: found.version, why });
            }
            let last = std::sync::atomic::AtomicU64::new(0);
            let progress = |done: u64, total: u64| {
                // About every 2 %, so the titlebar doesn't redraw per packet.
                let step = (total / 50).max(1);
                if done == total || done >= last.load(std::sync::atomic::Ordering::Relaxed) + step {
                    last.store(done, std::sync::atomic::Ordering::Relaxed);
                    send(Msg::Progress { version: found.version.clone(), done, total });
                }
            };
            match bundle.stage(&found, VERSION, &progress) {
                Ok(staged) => send(Msg::Staged(staged)),
                Err(why) => send(Msg::Failed(why)),
            }
        })
        .ok();
    true
}

/// App menu › Check for Updates…
pub fn menu_check(s: &mut AppState, tx: &mut Tx) {
    match &s.updater.status {
        _ if !s.updater.enabled() => s.toast("Updates are off for this build (it doesn't run from an app bundle)", tx),
        Status::Ready { version } => {
            let message = format!("Update {version} is ready: restart to install it");
            s.toast(message, tx)
        }
        _ if s.updater.busy() => {
            s.updater.manual = true;
            s.toast("Checking for updates…", tx);
        }
        _ => {
            start_check(s, true);
            s.toast("Checking for updates…", tx);
        }
    }
}

/// The titlebar's button: swap the staged bundle in and start it again once this process exits.
pub fn restart_to_update(s: &mut AppState, tx: &mut Tx) {
    let (Some(bundle), Some(staged)) = (s.updater.bundle.clone(), s.updater.staged.take()) else { return };
    s.save_for_exit();
    match bundle.apply(&staged).and_then(|()| bundle.spawn_relaunch_helper()) {
        Ok(()) => {
            log::info!("updater: {} is in place; restarting", staged.version);
            tx.quit();
        }
        Err(why) => {
            log::warn!("updater: couldn't install {}: {why}", staged.version);
            s.updater.status = Status::Failed(why.clone());
            s.error("Updates", format!("Couldn't install the update: {why}"), tx);
        }
    }
}

/// The app quits with an update staged: put it in place, without starting it.
pub fn install_on_quit(s: &mut AppState) {
    let (Some(bundle), Some(staged)) = (s.updater.bundle.clone(), s.updater.staged.take()) else { return };
    match bundle.apply(&staged) {
        Ok(()) => log::info!("updater: installed {} on quit", staged.version),
        Err(why) => log::warn!("updater: couldn't install {} on quit: {why}", staged.version),
    }
}

/// Opens the release page in the browser (a bundle that can't replace itself).
pub fn open_release_page(version: &str) {
    std::process::Command::new("/usr/bin/open").arg(Updater::release_page(version)).spawn().ok();
}
/// "Move to Applications Folder": copy on a worker (an administrator prompt may block it).
pub fn move_to_applications(s: &mut AppState, tx: &mut Tx) {
    let Some(bundle) = s.updater.bundle.clone() else { return };
    if s.updater.busy() || s.updater.move_prompt.as_ref().is_none_or(|p| p.busy) {
        return;
    }
    if let Some(p) = &mut s.updater.move_prompt {
        p.busy = true;
        p.error = None;
    }
    let (sender, rx) = unbounded();
    let waker = s.waker.clone();
    s.updater.rx = Some(rx);
    std::thread::Builder::new()
        .name("move-to-applications".into())
        .spawn(move || {
            sender.send(Msg::Moved(notion_update::move_app::copy_to_applications(&bundle))).ok();
            if let Some(waker) = &waker {
                waker();
            }
        })
        .ok();
    tx.instant();
}

/// "Do Not Move" (and "Don't ask again" when ticked).
pub fn dismiss_move(s: &mut AppState, tx: &mut Tx) {
    if s.updater.move_prompt.as_ref().is_some_and(|p| p.busy) {
        return;
    }
    s.updater.app_icon = None;
    s.updater.icon_cache = None;
    if s.updater.move_prompt.take().is_some_and(|p| p.dont_ask)
        && let Some(bundle) = &s.updater.bundle
    {
        notion_update::move_app::suppress(bundle);
    }
    tx.instant();
}

/// Shows the move dialog (with `icon`, the bundle's `.icns` bytes, when there).
pub fn show_move_prompt(s: &mut AppState, icon: Option<Vec<u8>>) {
    let u = &mut s.updater;
    u.move_prompt = Some(MovePrompt::default());
    if let Some(bytes) = icon {
        let waker: rune::Waker = s.waker.clone().unwrap_or_else(|| std::sync::Arc::new(|| {}));
        let cache = rune::ImageCache::new(waker);
        u.app_icon = Some(cache.load_scaled(bytes, 84.0, 2.0));
        u.icon_cache = Some(cache);
    }
}
