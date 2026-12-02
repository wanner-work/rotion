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
        if !rune::is_headless() && !notion_update::disabled() {
            u.bundle = Bundle::current();
        }
        match &u.bundle {
            Some(bundle) => {
                let bundle = bundle.clone();
                std::thread::spawn(move || bundle.sweep());
                u.next_check = Some(now + notion_update::initial_delay().as_secs_f64());
            }
            None => log::info!("updater: off (not running from an app bundle, headless, or disabled)"),
        }
    }
    let mut changed = drain(s, tx);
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
            Msg::Progress { version, done, total } => u.status = Status::Downloading { version, done, total },
            Msg::UpToDate { latest } => {
                u.status = Status::Idle;
                done = true;
                report = Some(format!("Notion (Rune) {VERSION} is up to date (latest release: {latest})"));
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
    s.tabs.save_active_scroll();
    s.persist_tabs();
    match bundle.apply(&staged).and_then(|()| bundle.spawn_relaunch_helper()) {
        Ok(()) => {
            log::info!("updater: {} is in place; restarting", staged.version);
            tx.quit();
        }
        Err(why) => {
            log::warn!("updater: couldn't install {}: {why}", staged.version);
            s.updater.status = Status::Failed(why.clone());
            s.toast(format!("Couldn't install the update: {why}"), tx);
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