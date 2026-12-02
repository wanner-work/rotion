//! macOS: the running `.app` replaces itself. A verified download is unpacked into a private
//! folder under `~/Library/Caches/<bundle id>/Updates`, checked again (bundle id, version, code
//! signature's integrity) and swapped in atomically on Restart or quit (the old bundle comes back
//! when the move fails). Restart hands off to a detached shell helper that waits for this process
//! to exit before reopening the swapped bundle without `-n`, so a pinned Dock tile is reused
//! (opencode-rune's `mac.rs`). A bare `cargo` binary never updates; a bundle this user can't
//! replace (translocated, read-only) reports why instead.

use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Manifest;

static SEQ: AtomicU64 = AtomicU64::new(1);

/// The running app bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub path: PathBuf,
    pub id: String,
    /// The executable inside the bundle, relative to it.
    pub exe_rel: PathBuf,
    /// The Developer ID team that signed it; `None` for an ad-hoc signed build.
    pub team: Option<String>,
}

/// An update unpacked, verified and ready to swap in.
#[derive(Clone, Debug)]
pub struct Staged {
    pub version: String,
    /// The private stage folder (removed after the swap).
    pub dir: PathBuf,
    /// The unpacked `.app` inside it.
    pub app: PathBuf,
}

impl Bundle {
    /// The bundle this process runs from, `None` for a bare binary (`cargo run`).
    pub fn current() -> Option<Bundle> {
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let app = bundle_root_from_exe(&exe)?;
        let exe_rel = exe.strip_prefix(&app).ok()?.to_path_buf();
        let id = plist_field(&app.join("Contents/Info.plist"), "CFBundleIdentifier").ok()?;
        let team = team_of(&app);
        Some(Bundle { path: app, id, exe_rel, team })
    }

    /// `~/Library/Caches/<id>/Updates`.
    pub fn updates_dir(&self) -> PathBuf {
        let home = crate::env("HOME").unwrap_or_else(|| "/tmp".into());
        PathBuf::from(home).join("Library/Caches").join(&self.id).join("Updates")
    }

    /// Why this bundle can't replace itself, if it can't.
    pub fn check_replaceable(&self) -> Result<(), String> {
        let app = &self.path;
        if app.components().any(|c| c.as_os_str() == "AppTranslocation") {
            return Err("Move the app to Applications so it can update itself.".into());
        }
        let parent = app.parent().ok_or("The app has no parent folder.")?;
        let probe = parent.join(format!(".notion-rune-update-probe-{}", std::process::id()));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .map(drop)
            .and_then(|()| std::fs::remove_file(&probe))
            .map_err(|_| format!("{} is not writable.", parent.display()))?;
        if !Command::new("/bin/test").arg("-w").arg(app).status().is_ok_and(|s| s.success()) {
            return Err(format!("{} is not writable.", app.display()));
        }
        Ok(())
    }

    /// Removes stage folders and swap leftovers of processes that are gone.
    pub fn sweep(&self) {
        sweep_old_stages(&self.updates_dir());
        sweep_swap_leftovers(&self.path);
    }

    /// Downloads, unpacks and verifies `m`; `progress` hears the download's bytes.
    pub fn stage(&self, m: &Manifest, running_version: &str, progress: &dyn Fn(u64, u64)) -> Result<Staged, String> {
        self.check_replaceable()?;
        let root = self.updates_dir();
        std::fs::create_dir_all(&root).map_err(|e| format!("could not create the update folder: {e}"))?;
        let dir = root.join(format!("stage-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).map_err(|e| format!("could not create the stage folder: {e}"))?;
        let result = (|| {
            let archive = dir.join("update.zip");
            crate::download(m, running_version, &archive, progress)?;
            let unpacked = dir.join("unpacked");
            std::fs::create_dir_all(&unpacked).map_err(|e| format!("could not create the unpack folder: {e}"))?;
            let out = Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(&archive)
                .arg(&unpacked)
                .output()
                .map_err(|e| format!("failed to run ditto: {e}"))?;
            if !out.status.success() {
                return Err(format!("could not unpack the update: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            std::fs::remove_file(&archive).ok();
            let app = find_app_bundle(&unpacked)?;
            // Nothing quarantines what this process downloads itself; clear it anyway so
            // Gatekeeper never stops the relaunch of an ad-hoc signed bundle.
            Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&app).output().ok();
            self.verify(&app, &m.version)?;
            first_run(&app.join(&self.exe_rel));
            Ok(Staged { version: m.version.clone(), dir: dir.clone(), app })
        })();
        if result.is_err() {
            std::fs::remove_dir_all(&dir).ok();
        }
        result
    }

    /// The staged bundle is this app (same id and executable), at the promised version, and its
    /// code signature is intact. A Developer ID signed app only takes an update its own team
    /// signed and Apple notarized (Gatekeeper accepts it); an ad-hoc build takes either, the
    /// manifest's Ed25519 signature vouching for it.
    pub fn verify(&self, app: &Path, version: &str) -> Result<(), String> {
        let plist = app.join("Contents/Info.plist");
        let id = plist_field(&plist, "CFBundleIdentifier")?;
        if id != self.id {
            return Err(format!("update bundle id {id} does not match {}", self.id));
        }
        let staged_version = plist_field(&plist, "CFBundleShortVersionString")?;
        if staged_version != version {
            return Err(format!("update bundle version {staged_version} does not match {version}"));
        }
        if !app.join(&self.exe_rel).is_file() {
            return Err(format!("update bundle has no {}", self.exe_rel.display()));
        }
        let cs = Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep"])
            .arg(app)
            .output()
            .map_err(|e| format!("failed to run codesign: {e}"))?;
        if !cs.status.success() {
            return Err(format!("the update's code signature is broken: {}", String::from_utf8_lossy(&cs.stderr).trim()));
        }
        let Some(team) = &self.team else { return Ok(()) };
        let requirement = format!("anchor apple generic and identifier \"{}\" and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"{team}\"", self.id);
        let cs = Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep"])
            .arg(format!("-R={requirement}"))
            .arg(app)
            .output()
            .map_err(|e| format!("failed to run codesign: {e}"))?;
        if !cs.status.success() {
            return Err(format!("the update is not signed with Developer ID team {team}: {}", String::from_utf8_lossy(&cs.stderr).trim()));
        }
        let gk = Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(app)
            .output()
            .map_err(|e| format!("failed to run spctl: {e}"))?;
        if !gk.status.success() {
            return Err(format!("Gatekeeper rejected the update: {}", String::from_utf8_lossy(&gk.stderr).trim()));
        }
        Ok(())
    }

    /// Swaps `staged` in place of the running bundle. The process keeps running from the old
    /// files (already mapped) until it quits.
    pub fn apply(&self, staged: &Staged) -> Result<(), String> {
        if !staged.app.exists() {
            return Err("the staged update is gone".into());
        }
        let result = swap(&staged.app, &self.path);
        std::fs::remove_dir_all(&staged.dir).ok();
        result
    }

    /// Starts a detached helper that waits for this process to exit, then opens the bundle.
    pub fn spawn_relaunch_helper(&self) -> Result<(), String> {
        let pid = std::process::id().to_string();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", RELAUNCH_HELPER_SCRIPT, "notion-rune-relaunch"])
            .arg(&pid)
            .arg(&self.path)
            .current_dir("/")
            .env_remove("RUNE_RELAUNCH_AFTER")
            .env_remove("RUNE_INSTANCE_HANDED")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        cmd.spawn().map(drop).map_err(|e| format!("could not start the relaunch helper: {e}"))
    }
}

/// Waits (up to 30 s) for the old process to exit and leave Launch Services, then opens the
/// swapped bundle without `-n`, so macOS reuses a pinned Dock tile.
const RELAUNCH_HELPER_SCRIPT: &str = r#"pid="$1"
bundle="$2"
i=0
while /bin/kill -0 "$pid" 2>/dev/null; do
    i=$((i + 1))
    if [ "$i" -ge 600 ]; then
        exit 0
    fi
    /bin/sleep 0.05
done
if [ -x /usr/bin/lsappinfo ]; then
    j=0
    while /usr/bin/lsappinfo find "pid=$pid" 2>/dev/null | /usr/bin/grep -q "ASN:"; do
        j=$((j + 1))
        if [ "$j" -ge 40 ]; then
            break
        fi
        /bin/sleep 0.05
    done
fi
/bin/sleep 0.1
attempt=0
while [ "$attempt" -lt 10 ]; do
    /usr/bin/open --env "RUNE_RELAUNCH_AFTER=$pid" "$bundle" && exit 0
    attempt=$((attempt + 1))
    /bin/sleep 0.15
done
"#;

pub fn bundle_root_from_exe(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()? != "Contents" {
        return None;
    }
    let app = contents.parent()?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}

/// The `TeamIdentifier` of a bundle's signature, `None` when ad-hoc signed.
pub fn team_of(app: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/codesign").args(["--display", "--verbose=2"]).arg(app).output().ok()?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    text.lines().find_map(|line| {
        let team = line.strip_prefix("TeamIdentifier=")?.trim();
        (team != "not set" && !team.is_empty()).then(|| team.to_owned())
    })
}

fn plist_field(plist: &Path, key: &str) -> Result<String, String> {
    let out = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Print :{key}")])
        .arg(plist)
        .output()
        .map_err(|e| format!("failed to run PlistBuddy: {e}"))?;
    if !out.status.success() {
        return Err(format!("Info.plist has no {key}"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn find_app_bundle(into: &Path) -> Result<PathBuf, String> {
    let entries = std::fs::read_dir(into).map_err(|e| format!("could not read the unpacked update: {e}"))?;
    // file_type() does not follow symlinks: a symlinked top-level .app is refused.
    let mut apps: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.path().extension().is_some_and(|x| x == "app"))
        .map(|e| e.path())
        .collect();
    if apps.len() != 1 {
        return Err(format!("expected 1 .app in the update, found {}", apps.len()));
    }
    Ok(apps.remove(0))
}

/// macOS checks a new executable the first time a process starts from it (about a second for a
/// large binary). Running the staged one once here (`--version` prints and exits) moves that cost
/// out of the restart. Failures change nothing.
fn first_run(exe: &Path) {
    use std::time::{Duration, Instant};
    let Ok(mut child) = Command::new(exe).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return };
    let deadline = Instant::now() + Duration::from_secs(20);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= deadline {
            child.kill().ok();
            child.wait().ok();
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Atomically swaps `staged` into `dest`, restoring `dest` if the final move fails. Unique
/// sibling names per process, so a leftover never blocks a later update.
fn swap(staged: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest.parent().ok_or("app has no parent folder")?;
    let name = dest.file_name().ok_or("app has no file name")?.to_string_lossy();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let incoming = parent.join(format!(".{name}.update-{pid}-{seq}"));
    let outgoing = parent.join(format!(".{name}.previous-{pid}-{seq}"));
    for path in [&incoming, &outgoing] {
        if std::fs::symlink_metadata(path).is_ok() {
            return Err(format!("unexpected path already exists at {}", path.display()));
        }
    }
    move_bundle(staged, &incoming).map_err(|e| format!("could not stage the update in {}: {e}", parent.display()))?;
    if let Err(e) = move_bundle(dest, &outgoing) {
        std::fs::remove_dir_all(&incoming).ok();
        return Err(format!("could not move the current app aside: {e}"));
    }
    if let Err(e) = move_bundle(&incoming, dest) {
        move_bundle(&outgoing, dest).ok();
        std::fs::remove_dir_all(&incoming).ok();
        return Err(format!("could not move the update into place: {e}"));
    }
    std::fs::remove_dir_all(&outgoing).ok();
    // Launch Services learns the new version (icon, Info.plist) at once.
    Command::new("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
        .args(["-f"])
        .arg(dest)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok();
    Ok(())
}

fn move_bundle(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            let st = Command::new("/usr/bin/ditto").arg(from).arg(to).status()?;
            if !st.success() {
                std::fs::remove_dir_all(to).ok();
                return Err(io::Error::other("ditto failed across volumes"));
            }
            std::fs::remove_dir_all(from)
        }
        other => other,
    }
}

fn pid_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    match Command::new("/bin/kill").args(["-0", &pid.to_string()]).output() {
        Ok(out) if out.status.success() => true,
        Ok(out) => String::from_utf8_lossy(&out.stderr).contains("Operation not permitted"),
        Err(_) => true,
    }
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir())
}

fn sweep_old_stages(root: &Path) {
    if !is_real_dir(root) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix("stage-")) else { continue };
        let live = rest.split_once('-').and_then(|(pid, _)| pid.parse::<u32>().ok()).is_some_and(pid_alive);
        if !live && is_real_dir(&entry.path()) {
            std::fs::remove_dir_all(entry.path()).ok();
        }
    }
}

fn sweep_swap_leftovers(app: &Path) {
    let Some(parent) = app.parent() else { return };
    let Some(name) = app.file_name().and_then(|n| n.to_str()) else { return };
    let Ok(entries) = std::fs::read_dir(parent) else { return };
    let prefix_u = format!(".{name}.update-");
    let prefix_p = format!(".{name}.previous-");
    for entry in entries.flatten() {
        let n = entry.file_name();
        let Some(n) = n.to_str() else { continue };
        let Some(rest) = n.strip_prefix(&prefix_u).or_else(|| n.strip_prefix(&prefix_p)) else { continue };
        let dead = rest.split_once('-').and_then(|(pid, _)| pid.parse::<u32>().ok()).is_some_and(|pid| !pid_alive(pid));
        if dead && is_real_dir(&entry.path()) {
            std::fs::remove_dir_all(entry.path()).ok();
        }
    }
}