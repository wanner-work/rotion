//! Moving the app into the Applications folder (LetsMove's behaviour): started from anywhere
//! else (Downloads, a mounted disk image, an App Translocation mount), the app offers to move
//! itself. The copy lands in `/Applications` (an administrator password when this user can't
//! write there), replacing an older copy; the original is put in the Trash when it can be, a
//! disk image it ran from is ejected, and the moved copy starts once this process has exited.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::mac::Bundle;

/// The defaults key "Don't ask again" sets (`defaults write <id> MoveToApplicationsSuppressed`).
const SUPPRESS_KEY: &str = "MoveToApplicationsSuppressed";

/// Where the app is moved to.
pub fn destination(bundle: &Bundle) -> PathBuf {
    let name = bundle.path.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("Notion (Rune).app"));
    PathBuf::from("/Applications").join(name)
}

/// Whether a bundle at `path` is already where apps belong: `/Applications` (any depth) or
/// `~/Applications`.
pub fn in_applications(path: &Path, home: Option<&Path>) -> bool {
    path.starts_with("/Applications") || home.is_some_and(|h| path.starts_with(h.join("Applications")))
}

/// Whether to ask: a bundle outside the Applications folders whose user didn't say "Don't ask again".
pub fn should_offer(bundle: &Bundle) -> bool {
    let home = crate::env("HOME").map(PathBuf::from);
    if in_applications(&bundle.path, home.as_deref()) {
        return false;
    }
    let out = Command::new("/usr/bin/defaults").args(["read", &bundle.id, SUPPRESS_KEY]).output();
    !out.is_ok_and(|o| o.status.success() && matches!(String::from_utf8_lossy(&o.stdout).trim(), "1" | "true" | "YES"))
}

/// "Don't ask again".
pub fn suppress(bundle: &Bundle) {
    Command::new("/usr/bin/defaults").args(["write", &bundle.id, SUPPRESS_KEY, "-bool", "true"]).status().ok();
}

/// The mounted disk image a path lives on (`/Volumes/<name>`), if any.
fn volume_of(path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    parts.next()?; // "/"
    if parts.next()?.as_os_str() != "Volumes" {
        return None;
    }
    Some(PathBuf::from("/Volumes").join(parts.next()?.as_os_str()))
}

const COPY_SCRIPT: &str = r#"set -e
src="$1"; dest="$2"
tmp="$dest.moving-$$"
/bin/rm -rf "$tmp"
/usr/bin/ditto "$src" "$tmp"
if [ -e "$dest" ]; then
  old="$dest.old-$$"
  /bin/mv "$dest" "$old"
  if ! /bin/mv "$tmp" "$dest"; then /bin/mv "$old" "$dest"; exit 1; fi
  /bin/rm -rf "$old"
else
  /bin/mv "$tmp" "$dest"
fi
/usr/bin/xattr -dr com.apple.quarantine "$dest" 2>/dev/null || true
"#;

/// Copies the bundle to `/Applications` (asking for an administrator password when needed).
/// Returns the new bundle path. Blocking: run it off the UI thread.
pub fn copy_to_applications(bundle: &Bundle) -> Result<PathBuf, String> {
    let dest = destination(bundle);
    if dest == bundle.path {
        return Ok(dest);
    }
    let writable = Command::new("/bin/test").arg("-w").arg("/Applications").status().is_ok_and(|s| s.success())
        && (!dest.exists() || Command::new("/bin/test").arg("-w").arg(&dest).status().is_ok_and(|s| s.success()));
    let out = if writable {
        Command::new("/bin/sh").args(["-c", COPY_SCRIPT, "notion-rune-move"]).arg(&bundle.path).arg(&dest).output()
    } else {
        let apple_script = r#"on run argv
do shell script "/bin/sh -c " & quoted form of (item 1 of argv) & " notion-rune-move " & quoted form of (item 2 of argv) & " " & quoted form of (item 3 of argv) with administrator privileges
end run"#;
        Command::new("/usr/bin/osascript").args(["-e", apple_script, COPY_SCRIPT]).arg(&bundle.path).arg(&dest).output()
    }
    .map_err(|e| format!("could not start the copy: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if err.contains("-128") {
            return Err("cancelled".into());
        }
        return Err(format!("could not copy the app to Applications: {err}"));
    }
    Ok(dest)
}

/// After a successful copy: trash the original (not from a disk image or a translocation mount,
/// whose real location is unknown), then once this process exits, eject the disk image it came
/// from and open the moved copy.
pub fn finish_move(bundle: &Bundle, moved: &Path) -> Result<(), String> {
    let translocated = bundle.path.components().any(|c| c.as_os_str() == "AppTranslocation");
    let volume = volume_of(&bundle.path);
    if !translocated && volume.is_none() {
        trash(&bundle.path);
    }
    let script = r#"pid="$1"; app="$2"; volume="$3"
i=0
while /bin/kill -0 "$pid" 2>/dev/null; do
  i=$((i + 1)); [ "$i" -ge 600 ] && break
  /bin/sleep 0.05
done
/bin/sleep 0.2
[ -n "$volume" ] && /usr/bin/hdiutil detach "$volume" -quiet >/dev/null 2>&1
/usr/bin/open "$app"
"#;
    Command::new("/bin/sh")
        .args(["-c", script, "notion-rune-moved"])
        .arg(std::process::id().to_string())
        .arg(moved)
        .arg(volume.map(|v| v.into_os_string()).unwrap_or_default())
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| format!("could not start the moved app: {e}"))
}

/// Moves `path` to the user's Trash (Finder's "Put Back" won't know it; that's fine for a
/// download), or removes it when that fails.
fn trash(path: &Path) {
    let Some(home) = crate::env("HOME") else { return };
    let Some(name) = path.file_name() else { return };
    let trash = PathBuf::from(home).join(".Trash");
    let mut target = trash.join(name);
    let mut n = 1;
    while target.exists() {
        target = trash.join(format!("{} {n}.app", path.file_stem().unwrap_or_default().to_string_lossy()));
        n += 1;
    }
    if std::fs::rename(path, &target).is_err() {
        std::fs::remove_dir_all(path).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applications_folders() {
        let home = Path::new("/Users/me");
        assert!(in_applications(Path::new("/Applications/A.app"), Some(home)));
        assert!(in_applications(Path::new("/Applications/Tools/A.app"), Some(home)));
        assert!(in_applications(Path::new("/Users/me/Applications/A.app"), Some(home)));
        assert!(!in_applications(Path::new("/Users/me/Downloads/A.app"), Some(home)));
        assert!(!in_applications(Path::new("/Volumes/Notion/A.app"), Some(home)));
    }

    #[test]
    fn disk_image_volume() {
        assert_eq!(volume_of(Path::new("/Volumes/Notion (Rune)/Notion (Rune).app")), Some(PathBuf::from("/Volumes/Notion (Rune)")));
        assert_eq!(volume_of(Path::new("/Users/me/Downloads/A.app")), None);
    }
}