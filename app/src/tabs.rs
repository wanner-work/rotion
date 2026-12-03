//! Tabs and their per-tab history (spec 5.2).
//!
//! Each tab owns a back/forward history of locations; the current entry has
//! an `Editor` bound to it. Tabs, history and scroll positions are
//! serialized into the store's kv table so a relaunch restores them.

use notion_editor::Editor;
use serde::{Deserialize, Serialize};

/// Where a tab is looking. A page, or a database view (inline
/// collection_view block or collection_view_page block) rendered by db/.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    Page(String),
    Db(String),
}

impl Location {
    pub fn page_id(&self) -> &str {
        match self {
            Location::Page(id) | Location::Db(id) => id,
        }
    }
    pub fn is_db(&self) -> bool {
        matches!(self, Location::Db(_))
    }
}

/// One history entry: where the tab was, and how far it was scrolled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub location: Location,
    #[serde(default)]
    pub scroll_y: f32,
}

/// A tab: its own history plus the editor instance for the current entry.
pub struct Tab {
    pub id: u64,
    pub entries: Vec<Entry>,
    pub cursor: usize,
    pub editor: Editor,
    /// Pinned tabs sit before all others and show only their icon.
    pub pinned: bool,
}

impl Tab {
    /// A new tab showing `location` (or an empty tab with no entries).
    pub fn new(id: u64, location: Option<Location>) -> Tab {
        let (entries, editor) = match &location {
            Some(Location::Page(page_id)) => {
                (vec![Entry { location: location.clone().unwrap(), scroll_y: 0.0 }],
                    Editor::new(page_id.as_str()))
            }
            Some(Location::Db(block_id)) => {
                (vec![Entry { location: location.clone().unwrap(), scroll_y: 0.0 }],
                    Editor::new(block_id.as_str()))
            }
            None => (Vec::new(), Editor::new("")),
        };
        Tab { id, entries, cursor: 0, editor, pinned: false }
    }

    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.cursor)
    }

    /// Navigate to a new location, truncating the forward history.
    pub fn navigate(&mut self, location: Location) {
        // Same page again: no history churn.
        if let Some(entry) = self.current()
            && entry.location == location
        {
            return;
        }
        self.save_scroll();
        self.entries.truncate(self.cursor + 1);
        self.entries.push(Entry { location, scroll_y: 0.0 });
        self.cursor = self.entries.len() - 1;
        self.rebind_editor();
    }

    /// ⌘[ / ⌘]: move in history, rebinding the editor. Returns the new entry
    /// when the move happened.
    pub fn go(&mut self, forward: bool) -> Option<&Entry> {
        if self.entries.is_empty() {
            return None;
        }
        let target = if forward {
            (self.cursor + 1).min(self.entries.len() - 1)
        } else {
            self.cursor.saturating_sub(1)
        };
        if target == self.cursor {
            return None;
        }
        self.save_scroll();
        self.cursor = target;
        self.rebind_editor();
        self.current()
    }

    /// Stash the editor's scroll into the current entry.
    pub fn save_scroll(&mut self) {
        if let Some(entry) = self.entries.get_mut(self.cursor) {
            entry.scroll_y = self.editor.scroll_y();
        }
    }

    fn rebind_editor(&mut self) {
        let Some(entry) = self.entries.get(self.cursor) else { return };
        let page_id = entry.location.page_id().to_owned();
        self.editor = Editor::new(page_id);
        self.editor.set_scroll_y(entry.scroll_y);
    }
}

/// The tab strip's model.
pub struct Tabs {
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
}

impl Default for Tabs {
    fn default() -> Self {
        Tabs { tabs: Vec::new(), active: 0, next_id: 1 }
    }
}

impl Tabs {
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// Opens `location` in the active tab (or a first tab when there is none).
    pub fn open(&mut self, location: Location) {
        match self.active_tab_mut() {
            Some(tab) => tab.navigate(location),
            None => {
                self.tabs.push(Tab::new(self.next_id, Some(location)));
                self.active = 0;
                self.next_id += 1;
            }
        }
    }

    /// Opens `location` in a new tab and selects it.
    pub fn open_new(&mut self, location: Location) {
        self.save_active_scroll();
        self.tabs.push(Tab::new(self.next_id, Some(location)));
        self.active = self.tabs.len() - 1;
        self.next_id += 1;
    }

    /// ⌘T: a fresh empty tab (the app follows up by opening quick find).
    pub fn new_tab(&mut self) {
        self.save_active_scroll();
        self.tabs.push(Tab::new(self.next_id, None));
        self.active = self.tabs.len() - 1;
        self.next_id += 1;
    }

    /// ⌘W. Returns the closed tab's id. The last tab closes to a fresh empty
    /// one, like a browser's new-tab page.
    pub fn close(&mut self, index: usize) -> Option<u64> {
        if index >= self.tabs.len() {
            return None;
        }
        let closed = self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(self.next_id, None));
            self.next_id += 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        if let Some(tab) = self.active_tab() {
            tab.editor.restore_scroll();
        }
        Some(closed.id)
    }

    /// Switch to tab `index`, keeping the old tab's scroll and restoring the new one's.
    pub fn activate(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.active {
            return;
        }
        self.save_active_scroll();
        self.active = index;
        if let Some(tab) = self.active_tab() {
            tab.editor.restore_scroll();
        }
    }

    /// How many tabs are pinned; they always occupy the first slots.
    pub fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|tab| tab.pinned).count()
    }

    /// The slots tab `index` may move within: pinned tabs stay among the pinned ones,
    /// the others after them.
    pub fn group_range(&self, index: usize) -> std::ops::Range<usize> {
        let pinned = self.pinned_count();
        if self.tabs.get(index).is_some_and(|tab| tab.pinned) {
            0..pinned
        } else {
            pinned..self.tabs.len()
        }
    }

    /// Moves tab `from` so it lands before the tab currently at `to` (`to == len`: the end),
    /// clamped to its group. The active tab stays active. Returns whether anything moved.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() {
            return false;
        }
        let group = self.group_range(from);
        let to = to.clamp(group.start, group.end);
        // Removing `from` first shifts every later slot one to the left.
        let dest = if to > from { to - 1 } else { to };
        if dest == from {
            return false;
        }
        let active_id = self.active_tab().map(|tab| tab.id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(dest, tab);
        self.reselect(active_id);
        true
    }

    /// Pins or unpins tab `index`: pinning appends it to the pinned group, unpinning puts it
    /// first among the unpinned tabs. Returns the tab's new index.
    pub fn set_pinned(&mut self, index: usize, pinned: bool) -> Option<usize> {
        let tab = self.tabs.get(index)?;
        if tab.pinned == pinned {
            return Some(index);
        }
        let active_id = self.active_tab().map(|tab| tab.id);
        let mut tab = self.tabs.remove(index);
        tab.pinned = pinned;
        let dest = self.pinned_count();
        self.tabs.insert(dest, tab);
        self.reselect(active_id);
        Some(dest)
    }

    fn reselect(&mut self, active_id: Option<u64>) {
        if let Some(index) = active_id.and_then(|id| self.tabs.iter().position(|tab| tab.id == id)) {
            self.active = index;
        }
    }

    pub fn save_active_scroll(&mut self) {
        if let Some(tab) = self.active_tab_mut() {
            tab.save_scroll();
        }
    }

    /// All distinct locations in history order, most recent first.
    pub fn recent_locations(&self, limit: usize) -> Vec<Location> {
        let mut seen = Vec::new();
        for tab in self.tabs.iter().rev() {
            if tab.entries.is_empty() {
                continue;
            }
            for entry in tab.entries[..=tab.cursor].iter().rev() {
                if !seen.contains(&entry.location) {
                    seen.push(entry.location.clone());
                    if seen.len() >= limit {
                        return seen;
                    }
                }
            }
        }
        seen
    }
}

/// The persisted shape: enough to rebuild tabs on launch.
#[derive(Serialize, Deserialize)]
pub struct TabsSnapshot {
    pub entries: Vec<(Vec<Entry>, usize)>,
    pub active: usize,
    /// Per tab, parallel to `entries` (missing in snapshots from older versions).
    #[serde(default)]
    pub pinned: Vec<bool>,
}

impl Tabs {
    pub fn snapshot(&self) -> TabsSnapshot {
        TabsSnapshot {
            entries: self.tabs.iter().map(|tab| (tab.entries.clone(), tab.cursor)).collect(),
            active: self.active,
            pinned: self.tabs.iter().map(|tab| tab.pinned).collect(),
        }
    }

    pub fn restore(snapshot: TabsSnapshot) -> Tabs {
        let mut tabs = Tabs::default();
        for (index, (entries, cursor)) in snapshot.entries.into_iter().enumerate() {
            let pinned = snapshot.pinned.get(index).copied().unwrap_or(false);
            if entries.is_empty() {
                tabs.next_id += 1;
                tabs.tabs.push(Tab::new(tabs.next_id - 1, None));
                continue;
            }
            let cursor = cursor.min(entries.len() - 1);
            let mut tab = Tab::new(tabs.next_id, None);
            tab.entries = entries;
            tab.cursor = cursor;
            tab.pinned = pinned;
            tab.rebind_editor();
            tabs.next_id += 1;
            tabs.tabs.push(tab);
        }
        if tabs.tabs.is_empty() {
            tabs.new_tab();
        }
        tabs.active = snapshot.active.min(tabs.tabs.len() - 1);
        // Pinned tabs always come first (a stable sort keeps each group's order).
        let active_id = tabs.active_tab().map(|tab| tab.id);
        tabs.tabs.sort_by_key(|tab| !tab.pinned);
        tabs.reselect(active_id);
        tabs
    }
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;
