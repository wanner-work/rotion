//! Sidebar tree model (spec 5.1): the real Notion structure.
//!
//! Sections follow `getSidebarSections`'s order: Favorites from
//! `space_view.bookmarked_pages`, Teamspaces from `joined_teams` →
//! `team.team_pages`, Private from `private_pages`. No Shared section.
//! Children load lazily from `block.content` when a row is expanded.

use notion_model::{RecordMap, SpaceView};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;

/// Which sidebar section a run of rows belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Favorites,
    Teamspaces,
    Private,
}

impl SectionKind {
    pub fn label(self) -> &'static str {
        match self {
            SectionKind::Favorites => "Favorites",
            SectionKind::Teamspaces => "Teamspaces",
            SectionKind::Private => "Private",
        }
    }
}

/// A flattened, displayable sidebar row.
#[derive(Clone, Debug, PartialEq)]
pub struct SidebarRow {
    /// Stable element key; unique within the sidebar.
    pub key: String,
    pub page_id: String,
    pub title: String,
    pub icon: Option<String>,
    pub depth: usize,
    /// A team header row (expandable without being a page).
    pub is_team: bool,
    /// The block record is loaded and its `content` list is known.
    pub children_known: bool,
    pub has_children: bool,
}

/// Expanded ids (pages and team headers) for one workspace.
#[derive(Clone, Debug, Default)]
pub struct Sidebar {
    pub expanded: FxHashSet<String>,
    /// getTeamsV2 membership for workspaces whose space_view omits joined_teams.
    pub discovered_teams: FxHashMap<String, Vec<String>>,
    pub dnd: crate::sidebar_dnd::State,
}

impl Sidebar {
    pub fn teams<'a>(&'a self, view: SpaceView<'a>) -> impl Iterator<Item = &'a str> {
        let fallback = view.space_id()
            .filter(|_| view.joined_teams().next().is_none())
            .and_then(|space| self.discovered_teams.get(space));
        view.joined_teams().chain(fallback.into_iter().flatten().map(String::as_str))
    }

    pub fn toggle(&mut self, id: &str) -> bool {
        if self.expanded.contains(id) {
            self.expanded.remove(id);
            false
        } else {
            self.expanded.insert(id.to_owned());
            true
        }
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }
}

/// One section's flattened rows.
pub fn section_rows(map: &RecordMap, kind: SectionKind, view: Option<&SpaceView<'_>>, sidebar: &Sidebar) -> Vec<SidebarRow> {
    let Some(view) = view else { return Vec::new() };
    let top: Vec<&str> = match kind {
        SectionKind::Favorites => view.bookmarked_pages().collect(),
        SectionKind::Private => view.private_pages().collect(),
        SectionKind::Teamspaces => return team_rows(map, view, sidebar),
    };
    top.into_iter()
        .filter(|id| shown_at_top(map, kind, id))
        .filter_map(|id| {
            subtree(map, id, 0, "", sidebar)
                .or_else(|| placeholder(map, id, 0, "").map(|row| vec![row]))
        })
        .flatten()
        .collect()
}

/// Notion hides top-level entries whose page no longer exists or is inaccessible (the
/// server answers with an empty record), archived pages, and — under Private — pages
/// that moved elsewhere (e.g. into a teamspace). Unloaded ids stay (placeholder + fetch).
pub(crate) fn shown_at_top(map: &RecordMap, kind: SectionKind, id: &str) -> bool {
    let Some(record) = map.get("block", id) else { return true };
    let value = &record.value;
    if value.get("type").is_none() {
        return false;
    }
    if value["alive"].as_bool() == Some(false) {
        return false;
    }
    !(matches!(kind, SectionKind::Private) && value["parent_table"].as_str().is_some_and(|t| t != "space"))
}

fn team_rows(map: &RecordMap, view: &SpaceView<'_>, sidebar: &Sidebar) -> Vec<SidebarRow> {
    let mut rows = Vec::new();
    for team_id in sidebar.teams(*view) {
        let team = map.team(team_id);
        let pages: Vec<&str> = team.map(|t| t.pages().collect()).unwrap_or_default();
        rows.push(SidebarRow {
            key: format!("team-{team_id}"),
            page_id: team_id.to_owned(),
            title: team.map(|t| t.name()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Team".into()),
            icon: team.and_then(|t| t.icon()).map(str::to_owned),
            depth: 0,
            is_team: true,
            children_known: true,
            has_children: !pages.is_empty(),
        });
        if sidebar.is_expanded(team_id) {
            rows.extend(
                pages
                    .into_iter()
                    .filter_map(|id| {
                        subtree(map, id, 1, &format!("team-{team_id}-"), sidebar)
                            .or_else(|| placeholder(map, id, 1, "").map(|row| vec![row]))
                    })
                    .flatten(),
            );
        }
    }
    rows
}

/// Rows for `id` and its expanded descendants, or `None` when the record is
/// not loaded yet (the caller shows a placeholder and fetches the page).
fn subtree(map: &RecordMap, id: &str, depth: usize, key_prefix: &str, sidebar: &Sidebar) -> Option<Vec<SidebarRow>> {
    let block = map.block(id)?;
    let content = block.value().get("content");
    let mut rows = vec![row_of(map, id, depth, key_prefix, false)];
    if sidebar.is_expanded(id) && let Some(content) = content {
        let _ = content;
        let page_children = sidebar_children(map, id);
        let children: Vec<SidebarRow> = page_children
            .iter()
            .map(String::as_str)
            .filter_map(|child| {
                subtree(map, child, depth + 1, &format!("{key_prefix}page-{id}-"), sidebar)
                    .or_else(|| placeholder(map, child, depth + 1, key_prefix).map(|row| vec![row]))
            })
            .flatten()
            .collect();
        rows.extend(children);
    }
    Some(rows)
}

/// The pages and databases shown under `id` in the sidebar: like Notion, every page-like
/// block anywhere in its content tree (inside toggles, columns, callouts …), in document
/// order, without descending into those pages. Unloaded children are kept (placeholders).
pub fn sidebar_children(map: &RecordMap, id: &str) -> Vec<String> {
    fn walk(map: &RecordMap, id: &str, out: &mut Vec<String>, budget: &mut usize) {
        let Some(block) = map.block(id) else { return };
        for child in block.content_ids() {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            match map.block(child) {
                None => out.push(child.to_owned()),
                Some(b) if !b.alive() => {}
                Some(b) if is_sidebar_page(b.block_type()) => out.push(child.to_owned()),
                Some(_) => walk(map, child, out, budget),
            }
        }
    }
    let mut out = Vec::new();
    let mut budget = 5000;
    walk(map, id, &mut out, &mut budget);
    out
}

/// Like Notion, the sidebar lists only pages and databases, never headings or other blocks.
pub fn is_sidebar_page(kind: &str) -> bool {
    matches!(kind, "page" | "collection_view_page" | "collection_view")
}

/// A row for a page whose record is in the map.
fn row_of(map: &RecordMap, id: &str, depth: usize, key_prefix: &str, _team: bool) -> SidebarRow {
    let block = map.block(id);
    let title = map.display_title(id);
    let content = block.and_then(|b| b.value().get("content"));
    SidebarRow {
        key: format!("{key_prefix}page-{id}"),
        page_id: id.to_owned(),
        title: if title.is_empty() { "New page".to_owned() } else { title },
        icon: block.and_then(|b| b.icon()).map(str::to_owned),
        depth,
        is_team: false,
        children_known: content.is_some(),
        has_children: has_content(content) && !sidebar_children(map, id).is_empty(),
    }
}

/// A row for a page whose record has not been loaded: expandable, children
/// unknown, fetching on expand.
fn placeholder(map: &RecordMap, id: &str, depth: usize, key_prefix: &str) -> Option<SidebarRow> {
    // Already loaded? Then the normal row applies.
    if map.block(id).is_some() {
        return None;
    }
    Some(SidebarRow {
        key: format!("{key_prefix}page-{id}"),
        page_id: id.to_owned(),
        title: "…".to_owned(),
        icon: None,
        depth,
        is_team: false,
        children_known: false,
        has_children: true,
    })
}

fn has_content(content: Option<&Value>) -> bool {
    content.is_some_and(|c| c.as_array().is_none_or(|a| !a.is_empty()))
}

/// Whether expanding `id` needs a network fetch (its record or content is
/// unknown).
pub fn needs_fetch(map: &RecordMap, id: &str) -> bool {
    map.block(id).is_none_or(|b| b.value().get("content").is_none())
}

/// Subpages (pages and full-page databases) directly in the page's content tree
/// (not inside those subpages). Bounded walk.
pub fn subpages(map: &RecordMap, page_id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = vec![page_id.to_owned()];
    let mut seen = 0usize;
    while let Some(id) = stack.pop() {
        seen += 1;
        if seen > 5000 {
            break;
        }
        let Some(record) = map.get("block", &id) else { continue };
        let value = &record.value;
        if value["alive"].as_bool() == Some(false) {
            continue;
        }
        let kind = value["type"].as_str().unwrap_or_default();
        if id != page_id && matches!(kind, "page" | "collection_view_page") {
            out.push(id.clone());
            continue;
        }
        if let Some(children) = value["content"].as_array() {
            stack.extend(children.iter().rev().filter_map(|c| c.as_str().map(str::to_owned)));
        }
    }
    out
}

/// Inline databases (`collection_view` blocks) in the page's content tree.
pub fn inline_dbs(map: &RecordMap, page_id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = vec![page_id.to_owned()];
    let mut seen = 0usize;
    while let Some(id) = stack.pop() {
        seen += 1;
        if seen > 5000 {
            break;
        }
        let Some(record) = map.get("block", &id) else { continue };
        let value = &record.value;
        let kind = value["type"].as_str().unwrap_or_default();
        if id != page_id {
            if kind == "collection_view" {
                out.push(id.clone());
                continue;
            }
            if matches!(kind, "page" | "collection_view_page") {
                continue;
            }
        }
        if let Some(children) = value["content"].as_array() {
            stack.extend(children.iter().filter_map(|c| c.as_str().map(str::to_owned)));
        }
    }
    out
}

/// True when any block the page renders (its content tree, not nested child
/// pages) is missing from the record map, e.g. table rows that a cached page
/// chunk never contained. Bounded walk.
pub fn page_tree_incomplete(map: &RecordMap, page_id: &str) -> bool {
    let mut stack: Vec<String> = vec![page_id.to_owned()];
    let mut seen = 0usize;
    while let Some(id) = stack.pop() {
        seen += 1;
        if seen > 5000 {
            return false;
        }
        let Some(record) = map.get("block", &id) else {
            return true;
        };
        let value = &record.value;
        let kind = value["type"].as_str().unwrap_or_default();
        if id != page_id && matches!(kind, "page" | "collection_view_page" | "collection_view") {
            continue;
        }
        if let Some(children) = value["content"].as_array() {
            stack.extend(children.iter().filter_map(|c| c.as_str().map(str::to_owned)));
        }
    }
    false
}

/// Blocks of a page's content tree that the record map lacks and a page chunk
/// does not deliver: Notion leaves out the children of collapsed toggles (also
/// toggle headings) inside synced blocks, and a reference's original lives on
/// another page. Synced content (originals and what references point at) is
/// always included; other missing blocks only with `include_plain` (i.e. once the
/// page load is done). Returns (block id, space id). Bounded walk.
pub fn missing_tree_records(map: &RecordMap, page_id: &str, include_plain: bool) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    let mut visited: rustc_hash::FxHashSet<String> = rustc_hash::FxHashSet::default();
    // (block id, space id hint, inside synced content)
    let mut stack: Vec<(String, Option<String>, bool)> = vec![(page_id.to_owned(), None, false)];
    // Ancestor pages shown by breadcrumb blocks should resolve their title and icon too.
    let mut ancestor = map.get("block", page_id).and_then(|record| {
        record.value["parent_id"].as_str().map(|parent| {
            let table = record.value["parent_table"].as_str().unwrap_or_default();
            if table == "collection" {
                map.get("collection", parent)
                    .and_then(|collection| collection.value["parent_id"].as_str())
                    .map(str::to_owned)
            } else if table == "block" {
                Some(parent.to_owned())
            } else {
                None
            }
        })
    }).flatten();
    for _ in 0..64 {
        let Some(id) = ancestor.take() else { break };
        if let Some(record) = map.get("block", &id) {
            let table = record.value["parent_table"].as_str().unwrap_or_default();
            ancestor = match (table, record.value["parent_id"].as_str()) {
                ("block", Some(parent)) => Some(parent.to_owned()),
                ("collection", Some(collection)) => map
                    .get("collection", collection)
                    .and_then(|record| record.value["parent_id"].as_str())
                    .map(str::to_owned),
                _ => None,
            };
        } else {
            stack.push((id, None, true));
            break;
        }
    }
    while let Some((id, space, synced)) = stack.pop() {
        if visited.len() > 5000 || !visited.insert(id.clone()) {
            continue;
        }
        let Some(record) = map.get("block", &id) else {
            if (synced || include_plain) && !out.iter().any(|(missing, _)| missing == &id) {
                out.push((id, space));
            }
            continue;
        };
        let value = &record.value;
        let kind = value["type"].as_str().unwrap_or_default();
        if id != page_id && matches!(kind, "page" | "collection_view_page" | "collection_view") {
            continue;
        }
        let space = record.space_id().map(str::to_owned).or(space);
        if kind == "transclusion_reference" {
            let pointer = &value["format"]["transclusion_reference_pointer"];
            if let Some(source) = pointer["id"].as_str() {
                let source_space = pointer["spaceId"].as_str().map(str::to_owned).or_else(|| space.clone());
                stack.push((source.to_owned(), source_space, true));
            }
            continue;
        }
        let block = notion_model::Block { id: &id, record };
        if let Some(target) = block.linked_page_id() {
            let target_space = value["format"]["alias_pointer"]["spaceId"].as_str()
                .or_else(|| value["link_to_page"]["spaceId"].as_str())
                .map(str::to_owned)
                .or_else(|| space.clone());
            stack.push((target.to_owned(), target_space, true));
        }
        for target in block.mentioned_page_ids() {
            stack.push((target, space.clone(), true));
        }
        let synced = synced || kind == "transclusion_container";
        if let Some(children) = value["content"].as_array() {
            stack.extend(
                children
                    .iter()
                    .filter_map(|c| c.as_str())
                    .map(|c| (c.to_owned(), space.clone(), synced)),
            );
        }
    }
    out
}

#[cfg(test)]
#[path = "sidebar_tree_tests.rs"]
mod tests;
