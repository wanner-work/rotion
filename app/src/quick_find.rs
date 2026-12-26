//! Quick find (Cmd-P): instant local fuzzy matches over cached titles,
//! debounced remote search via rune Latest, keyboard-driven.

use crate::fuzzy;
use crate::state::AppState;
use crate::tabs::Location;
use rune::{Latest, TextEdit};
use serde_json::Value;
use std::time::Duration;

/// One palette hit.
#[derive(Clone, Debug)]
pub struct FindHit {
    pub page_id: String,
    pub title: String,
    pub icon: Option<String>,
    /// Parent titles, closest first ("Projects / Roadmap").
    pub breadcrumb: Option<String>,
    /// Matched byte ranges for highlighting.
    pub ranges: Vec<(usize, usize)>,
}

/// Debounce for the remote search.
const REMOTE_DEBOUNCE: Duration = Duration::from_millis(250);
/// How many hits the palette shows.
const MAX_HITS: usize = 9;

pub struct QuickFind {
    pub open: bool,
    /// Opened via Cmd-T: Enter opens the hit in a new tab.
    pub new_tab: bool,
    pub query: TextEdit,
    pub hits: Vec<FindHit>,
    pub selected: usize,
    /// (query, raw response) from the remote search, debounced.
    pub remote: Latest<(String, Value)>,
}

impl Default for QuickFind {
    fn default() -> Self {
        QuickFind {
            open: false,
            new_tab: false,
            query: TextEdit::default(),
            hits: Vec::new(),
            selected: 0,
            remote: Latest::default().debounce(REMOTE_DEBOUNCE),
        }
    }
}

impl QuickFind {
    pub fn open(&mut self, new_tab: bool) {
        self.open = true;
        self.new_tab = new_tab;
        self.query.replace_text("");
        self.hits = Vec::new();
        self.selected = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.remote.cancel();
    }

    /// Moves the selection; true when it changed.
    pub fn move_selection(&mut self, delta: i32) -> bool {
        if self.hits.is_empty() {
            return false;
        }
        let len = self.hits.len() as i32;
        let next = (self.selected as i32 + delta).rem_euclid(len) as usize;
        if next == self.selected {
            return false;
        }
        self.selected = next;
        true
    }

    pub fn selected_hit(&self) -> Option<&FindHit> {
        self.hits.get(self.selected)
    }

    /// Merges local and remote hits into the palette (local first,
    /// deduplicated, capped).
    pub fn mix_hits(&mut self, local: Vec<FindHit>, remote: Vec<FindHit>) {
        let mut hits: Vec<FindHit> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for hit in local.into_iter().chain(remote) {
            if seen.contains(&hit.page_id) {
                continue;
            }
            seen.push(hit.page_id.clone());
            hits.push(hit);
            if hits.len() >= MAX_HITS {
                break;
            }
        }
        self.hits = hits;
        self.selected = self.selected.min(self.hits.len().saturating_sub(1));
    }

    /// The location a hit opens.
    pub fn open_location(hit: &FindHit) -> Location {
        Location::Page(hit.page_id.clone())
    }
}

/// Local fuzzy matches over every cached page title. An empty query shows
/// the recently opened pages.
pub fn local_hits(s: &AppState, query: &str) -> Vec<FindHit> {
    if query.is_empty() {
        return recent_hits(s);
    }
    let mut candidates: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
    for (id, record) in s.records.table("block") {
        let value = &record.value;
        if !value["alive"].as_bool().unwrap_or(true) {
            continue;
        }
        let kind = value["type"].as_str().unwrap_or_default();
        if !matches!(kind, "page" | "collection_view_page") {
            continue;
        }
        let title = title_of(value);
        if title.is_empty() {
            continue;
        }
        candidates.push((id.to_owned(), title, icon_of(value), breadcrumb_of(s, id)));
    }
    let refs: Vec<(usize, &str)> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| (index, candidate.1.as_str()))
        .collect();
    fuzzy::ranked(query, refs.into_iter(), MAX_HITS)
        .into_iter()
        .map(|(index, m)| {
            let (page_id, title, icon, breadcrumb) = &candidates[index];
            FindHit {
                page_id: page_id.clone(),
                title: title.clone(),
                icon: icon.clone(),
                breadcrumb: breadcrumb.clone(),
                ranges: char_ranges_to_bytes(title, &m.ranges),
            }
        })
        .collect()
}

/// The recently opened pages (across tabs, newest first).
fn recent_hits(s: &AppState) -> Vec<FindHit> {
    s.tabs
        .recent_locations(MAX_HITS)
        .into_iter()
        .filter_map(|location| {
            let id = location.page_id().to_owned();
            let record = s.records.get("block", &id)?;
            let title = s.records.display_title(&id);
            Some(FindHit {
                icon: icon_of(&record.value),
                breadcrumb: breadcrumb_of(s, &id),
                page_id: id,
                title: if title.is_empty() { "New page".to_owned() } else { title },
                ranges: Vec::new(),
            })
        })
        .collect()
}

/// Parses the quick-find search response. Titles come from the response's
/// own recordMap, so pages that are not cached yet still show. The path
/// comes from the cached ancestors (the response's records are merged
/// first), falling back to Notion's own `pathText`.
pub fn parse_remote(s: &AppState, response: &Value) -> Vec<FindHit> {
    response["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|result| {
            let page_id = result["id"].as_str()?.to_owned();
            let record = &response["recordMap"]["block"][&page_id]["value"]["value"];
            let title = title_of(record);
            let breadcrumb = breadcrumb_of(s, &page_id).or_else(|| {
                result["highlight"]["pathText"]
                    .as_str()
                    .map(str::trim)
                    .filter(|path| !path.is_empty())
                    .map(str::to_owned)
            });
            Some(FindHit {
                page_id,
                title: if title.is_empty() { "New page".to_owned() } else { title },
                icon: icon_of(record),
                breadcrumb,
                ranges: Vec::new(),
            })
        })
        .take(MAX_HITS)
        .collect()
}

/// Converts fuzzy char ranges into UTF-8 byte ranges for rune spans.
fn char_ranges_to_bytes(text: &str, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let offsets: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
    ranges
        .iter()
        .filter_map(|&(start, end)| {
            let start = *offsets.get(start)?;
            let end = *offsets.get(end).unwrap_or(&text.len());
            (start < end).then_some((start, end))
        })
        .collect()
}

fn title_of(value: &Value) -> String {
    value["properties"]["title"]
        .as_array()
        .map(|segments| {
            segments
                .iter()
                .filter_map(|segment| segment[0].as_str())
                .collect::<String>()
        })
        .unwrap_or_default()
}

fn icon_of(value: &Value) -> Option<String> {
    value["format"]["page_icon"].as_str().map(str::to_owned)
}

/// Parent page and database titles, closest first, joined with " / ".
/// Layout blocks (columns, callouts, toggles, …) are skipped, and database
/// rows continue through their collection to the database block.
fn breadcrumb_of(s: &AppState, id: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut current = parent_block(s, &s.records.get("block", id)?.value);
    let mut guard = 0;
    while let Some(parent_id) = current
        && guard < 32
    {
        guard += 1;
        let Some(parent) = s.records.get("block", &parent_id) else { break };
        let value = &parent.value;
        if matches!(value["type"].as_str(), Some("page" | "collection_view" | "collection_view_page")) {
            let title = crate::db::collection_id(&s.records, &parent_id)
                .and_then(|collection| s.records.get("collection", &collection))
                .map(|collection| notion_model::Collection(collection).name())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| title_of(value));
            if !title.is_empty() {
                parts.push(title);
            }
        }
        current = parent_block(s, value);
    }
    if parts.is_empty() { None } else { Some(parts.join(" / ")) }
}

/// The parent block of a block record, resolving a collection parent to its
/// database block.
fn parent_block(s: &AppState, value: &Value) -> Option<String> {
    let parent = value["parent_id"].as_str()?;
    match value["parent_table"].as_str() {
        Some("collection") => s.records.get("collection", parent)?.value["parent_id"].as_str().map(str::to_owned),
        None | Some("block") => Some(parent.to_owned()),
        _ => None,
    }
}
