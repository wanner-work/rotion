//! Release notes for the "What's new" dialog: the GitHub releases between the version that ran
//! last and this one, read from the public releases API and boiled down to their bullet points.

use std::cmp::Ordering;
use std::time::Duration;

use crate::{REPO, compare_versions};

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// At most this many releases are shown, newest first.
pub const MAX_RELEASES: usize = 6;

/// One release's changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: String,
    pub items: Vec<NoteItem>,
}

/// A bullet of the release notes: `Title: detail` split at the first colon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteItem {
    pub title: String,
    pub detail: Option<String>,
}

#[derive(serde::Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The notes of every published release newer than `since` (all of them when `None`) and not
/// newer than `upto`, newest first, at most [`MAX_RELEASES`].
pub fn fetch(since: Option<&str>, upto: &str) -> Result<Vec<ReleaseNotes>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).http_status_as_error(false).https_only(true).build().into();
    let mut resp = agent
        .get(&url)
        .header("User-Agent", &format!("rotion/{upto}"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("could not reach GitHub: {e}"))?;
    let code = resp.status().as_u16();
    if !(200..300).contains(&code) {
        return Err(format!("GitHub answered HTTP {code}"));
    }
    let text = resp.body_mut().with_config().limit(MAX_BYTES).read_to_string().map_err(|e| format!("could not read the releases: {e}"))?;
    parse_releases(&text, since, upto)
}

/// [`fetch`]'s filtering and parsing, on the API's JSON.
pub fn parse_releases(json: &str, since: Option<&str>, upto: &str) -> Result<Vec<ReleaseNotes>, String> {
    let releases: Vec<ApiRelease> = serde_json::from_str(json).map_err(|e| format!("unexpected releases JSON: {e}"))?;
    let mut out: Vec<ReleaseNotes> = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = r.tag_name.trim_start_matches('v').to_owned();
            let newer = since.is_none_or(|since| compare_versions(&version, since) == Some(Ordering::Greater));
            let in_range = matches!(compare_versions(&version, upto), Some(Ordering::Less | Ordering::Equal));
            (newer && in_range).then(|| ReleaseNotes { items: parse_items(r.body.as_deref().unwrap_or("")), version })
        })
        .filter(|r| !r.items.is_empty())
        .collect();
    out.sort_by(|a, b| compare_versions(&b.version, &a.version).unwrap_or(Ordering::Equal));
    out.truncate(MAX_RELEASES);
    Ok(out)
}

/// The bullets of a release body, without release commits and without changes that are not in
/// the app (the website, its social image).
pub fn parse_items(body: &str) -> Vec<NoteItem> {
    body.lines()
        .filter_map(|line| line.trim().strip_prefix("- ").or_else(|| line.trim().strip_prefix("* ")))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| {
            let lower = line.to_lowercase();
            !(lower.starts_with("release v") || lower.starts_with("website") || lower.starts_with("social image"))
        })
        .map(|line| match line.split_once(": ") {
            Some((title, detail)) if !title.is_empty() && title.len() <= 80 => {
                NoteItem { title: title.trim().to_owned(), detail: Some(capitalize(detail.trim())) }
            }
            _ => NoteItem { title: line.to_owned(), detail: None },
        })
        .collect()
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r###"[
        {"tag_name":"v0.7.0-beta.1","body":"- Beta thing","prerelease":true},
        {"tag_name":"v0.6.2","body":"## Rotion 0.6.2\n\n- Tabs per workspace: switching restores each workspace's own tabs\n\n**Install:** download it."},
        {"tag_name":"v0.6.1","body":"- Databases load more rows like Notion: Load more re-sends the query"},
        {"tag_name":"v0.6.0","body":"- Page icons like Notion: header icon\n- Website: swap hero views\n- Social image: three-line title\n- Release v0.6.0"},
        {"tag_name":"v0.5.0","body":"- Synced block toolbar and copy"}
    ]"###;

    #[test]
    fn releases_between_the_last_run_and_this_one() {
        let notes = parse_releases(JSON, Some("0.5.0"), "0.6.2").unwrap();
        let versions: Vec<_> = notes.iter().map(|n| n.version.as_str()).collect();
        assert_eq!(versions, ["0.6.2", "0.6.1", "0.6.0"]);
        assert_eq!(notes[0].items, [NoteItem { title: "Tabs per workspace".into(), detail: Some("Switching restores each workspace's own tabs".into()) }]);
        // Website and release commits are dropped.
        assert_eq!(notes[2].items.len(), 1);
    }

    #[test]
    fn unknown_last_version_takes_everything_up_to_this_one() {
        let notes = parse_releases(JSON, None, "0.6.1").unwrap();
        let versions: Vec<_> = notes.iter().map(|n| n.version.as_str()).collect();
        assert_eq!(versions, ["0.6.1", "0.6.0", "0.5.0"]);
    }

    #[test]
    fn a_bullet_without_colon_is_a_title() {
        assert_eq!(parse_items("- Synced block toolbar and copy"), [NoteItem { title: "Synced block toolbar and copy".into(), detail: None }]);
    }
}
