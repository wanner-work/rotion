//! Error reports: an error toast carries a [`Report`] (what failed plus the steps before it
//! from [`crate::activity`]); its "Report" button opens a new GitHub issue with a clean title
//! and that protocol filled in. Nothing is sent by Rotion itself: the issue form opens in the
//! browser and the user reads it before submitting. A crash (panic) is kept on disk the same
//! way and offered as a report on the next launch.

use serde::{Deserialize, Serialize};

const ISSUES: &str = "https://github.com/wanner-work/rotion/issues/new";
/// GitHub refuses very long issue URLs; the body stays well below.
const MAX_BODY: usize = 6000;
const CRASH_FILE: &str = "last-crash.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    /// Where it failed ("Sync", "Editor", "Database", …), the start of the title.
    pub area: String,
    /// The error as shown to the user.
    pub message: String,
    /// The activity log when it happened, oldest first.
    pub steps: Vec<String>,
    pub version: String,
}

impl Report {
    /// Snapshots the activity log for an error that just happened.
    pub fn capture(area: &str, message: &str) -> Self {
        Self {
            area: area.to_owned(),
            message: message.trim().to_owned(),
            steps: crate::activity::snapshot(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    /// "Sync: Could not create page: …", one line, at most ~90 characters.
    pub fn title(&self) -> String {
        let first = self.message.lines().next().unwrap_or("").trim();
        let mut title = format!("{}: {first}", self.area);
        if title.chars().count() > 90 {
            title = title.chars().take(89).collect::<String>().trim_end().to_owned() + "…";
        }
        title
    }

    /// The issue text (Markdown).
    pub fn body(&self) -> String {
        let mut steps: Vec<String> = self.steps.iter().map(|step| clip(step, 160)).collect();
        steps.push(format!(" 0:00  ✕ {}", clip(&self.message, 200)));
        let message = clip(&self.message, 1500);
        let mut body = format!(
            "### What happened\n\n{message}\n\n\
             ### Steps before the error\n\nThe last {} actions in Rotion, oldest first (minutes:seconds before the error).\n\n```\n{}\n```\n\n\
             ### Environment\n\n- Rotion {}\n- macOS {}\n- {}\n\n\
             ### What were you doing?\n\n<!-- Anything that helps to reproduce it. -->\n",
            self.steps.len(),
            steps.join("\n"),
            self.version,
            macos_version(),
            std::env::consts::ARCH,
        );
        if body.len() > MAX_BODY {
            body = clip(&body, MAX_BODY);
        }
        body
    }

    /// The prefilled "new issue" page.
    pub fn url(&self) -> String {
        format!("{ISSUES}?labels=bug&title={}&body={}", encode(&self.title()), encode(&self.body()))
    }
}

/// Installs a panic hook that keeps the crash (message, place, activity log) on disk, so the
/// next launch can offer to report it. The default hook still runs after it.
pub fn install_crash_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_owned());
        let place = info.location().map(|l| format!(" (at {}:{})", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
        let report = Report::capture("Crash", &format!("Rotion crashed: {payload}{place}, thread {thread}"));
        if let (Some(dir), Ok(json)) = (notion_store::data_dir(), serde_json::to_string(&report)) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(CRASH_FILE), json);
        }
        default(info);
    }));
}

/// The crash kept by the last run, if any (removed from disk: it is offered once).
pub fn take_last_crash() -> Option<Report> {
    let path = notion_store::data_dir()?.join(CRASH_FILE);
    let json = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    serde_json::from_str(&json).ok()
}

fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

fn macos_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Percent-encodes a query value (RFC 3986 unreserved characters stay).
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 3);
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            area: "Sync".into(),
            message: "Notion rejected the change: Invalid input".into(),
            steps: vec!["-0:12  Opened page …abcd1234".into(), "-0:02  Edit Text.handleMutation ×4".into()],
            version: "0.10.0".into(),
        }
    }

    #[test]
    fn title_is_one_short_line() {
        assert_eq!(report().title(), "Sync: Notion rejected the change: Invalid input");
        let long = Report { message: "x".repeat(300) + "\nsecond line", ..report() };
        let title = long.title();
        assert!(title.chars().count() <= 90 && title.ends_with('…') && !title.contains('\n'));
    }

    #[test]
    fn body_lists_the_steps_and_ends_with_the_error() {
        let body = report().body();
        assert!(body.contains("-0:12  Opened page …abcd1234\n-0:02  Edit Text.handleMutation ×4\n 0:00  ✕ Notion rejected"));
        assert!(body.contains("- Rotion 0.10.0"));
    }

    #[test]
    fn url_is_encoded_and_bounded() {
        let url = report().url();
        assert!(url.starts_with("https://github.com/wanner-work/rotion/issues/new?labels=bug&title=Sync%3A%20Notion"));
        assert!(!url.contains(' ') && !url.contains('\n'));
        let huge = Report { message: "é".repeat(10_000), ..report() };
        assert!(huge.body().len() <= MAX_BODY + 4);
    }
}