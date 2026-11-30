//! Per-page Notion editor.
use notion_model::{EditContext, RecordMap, Transaction};
use rustc_hash::FxHashSet;
use std::path::PathBuf;
mod input;
mod menus;
mod render;

pub struct EditorEnv<'a> {
    pub ctx: &'a EditContext,
    pub toggles_open: &'a FxHashSet<String>,
    pub read_only: bool,
}
#[derive(Clone)]
pub struct EditorEnvOwned {
    pub ctx: EditContext,
    pub toggles_open: FxHashSet<String>,
    pub read_only: bool,
}
pub struct EditorMut<'a> {
    pub editor: &'a mut Editor,
    pub records: &'a mut RecordMap,
    pub env: EditorEnvOwned,
}
impl EditorMut<'_> {
    /// Forward Rune's application-level IME events for the active page.
    pub fn on_ime(self, event: &rune::Ime, tx: &mut rune::Tx) -> bool {
        if self.editor.selection.is_none() || !self.editor.focused || self.env.read_only {
            return false;
        }
        match event {
            rune::Ime::Preedit(value, cursor, _) => {
                self.editor.preedit = value.clone();
                self.editor.preedit_cursor =
                    cursor.map_or(value.len(), |(_, end)| end.min(value.len()));
            }
            rune::Ime::Commit(value) => {
                self.editor.preedit.clear();
                input::commit_ime(self, value, tx.clock());
            }
            rune::Ime::Disabled => self.editor.preedit.clear(),
            _ => {}
        }
        tx.instant();
        true
    }
}
pub enum EditorEffect {
    Commit {
        transactions: Vec<Transaction>,
        flush_now: bool,
    },
    OpenPage {
        page_id: String,
        new_tab: bool,
    },
    OpenUrl(String),
    SetToggle {
        block_id: String,
        open: bool,
    },
    SearchMentions {
        req: u64,
        query: String,
    },
    UploadImage {
        block_id: String,
        path: PathBuf,
    },
    Toast(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MentionKind {
    Page,
    User,
    Date,
}
#[derive(Clone, Debug)]
pub struct MentionResult {
    pub kind: MentionKind,
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
}
pub struct Editor {
    page_id: String,
    effects: Vec<EditorEffect>,
    scroll_y: std::rc::Rc<std::cell::Cell<f32>>,
    pending_scroll: std::rc::Rc<std::cell::Cell<Option<f32>>>,
    viewport: [f32; 4],
    drag_point: Option<[f32; 2]>,
    selection: Option<input::Selection>,
    undo: Vec<input::History>,
    redo: Vec<input::History>,
    goal_x: Option<f32>,
    preedit: String,
    preedit_cursor: usize,
    layouts: std::cell::RefCell<rustc_hash::FxHashMap<String, render::CachedLayout>>,
    drag_anchor: Option<(String, usize)>,
    slash: Option<menus::Slash>,
    focused: bool,
    pending_focus: std::rc::Rc<std::cell::Cell<bool>>,
    select_all_armed: bool,
    typing_marks: Vec<notion_model::Mark>,
}
impl Editor {
    pub fn new(page_id: impl Into<String>) -> Self {
        Self {
            page_id: page_id.into(),
            effects: Vec::new(),
            scroll_y: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            pending_scroll: std::rc::Rc::new(std::cell::Cell::new(None)),
            viewport: [0.0; 4],
            drag_point: None,
            selection: None,
            undo: Vec::new(),
            redo: Vec::new(),
            goal_x: None,
            preedit: String::new(),
            preedit_cursor: 0,
            layouts: std::cell::RefCell::new(rustc_hash::FxHashMap::default()),
            drag_anchor: None,
            slash: None,
            focused: false,
            pending_focus: std::rc::Rc::new(std::cell::Cell::new(false)),
            select_all_armed: false,
            typing_marks: Vec::new(),
        }
    }
    pub fn page_id(&self) -> &str {
        &self.page_id
    }
    pub fn view<S: 'static>(
        &self,
        records: &RecordMap,
        env: &EditorEnv<'_>,
        pal: &notion_ui::Pal,
        cx: &mut rune::Cx<S>,
        lens: fn(&mut S) -> EditorMut<'_>,
    ) -> rune::El {
        render::view(self, records, env, pal, cx, lens)
    }
    pub fn drain_effects(&mut self) -> Vec<EditorEffect> {
        std::mem::take(&mut self.effects)
    }
    pub fn set_mention_results(&mut self, _req: u64, _results: Vec<MentionResult>) {}
    pub fn focus_title(&mut self) {
        self.selection = Some(input::Selection::caret(self.page_id.clone(), 0));
        self.pending_focus.set(true);
    }
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y.get()
    }
    pub fn set_scroll_y(&mut self, y: f32) {
        let y = y.max(0.0);
        self.scroll_y.set(y);
        self.pending_scroll.set(Some(y));
    }
    /// Drive edge scrolling while a text-selection drag is active. Call from the host poll hook.
    pub fn poll<S: 'static>(
        &mut self,
        tx: &mut rune::Tx,
        lens: fn(&mut S) -> EditorMut<'_>,
    ) -> bool {
        let Some([x, y]) = self.drag_point else {
            return false;
        };
        let [left, top, width, height] = self.viewport;
        if height <= 2.0 || width <= 2.0 {
            return false;
        }
        let speed = if y < top + 32.0 {
            -((top + 32.0 - y) / 3.0).clamp(2.0, 24.0)
        } else if y > top + height - 32.0 {
            ((y - (top + height - 32.0)) / 3.0).clamp(2.0, 24.0)
        } else {
            0.0
        };
        if speed == 0.0 {
            return false;
        }
        let key = format!("editor-scroll-{}", self.page_id);
        tx.scroll_to_y(key.clone(), (self.scroll_y.get() + speed).max(0.0));
        render::pick_drag(
            tx,
            key,
            [
                x.clamp(left + 1.0, left + width - 1.0),
                y.clamp(top + 1.0, top + height - 1.0),
            ],
            lens,
        );
        tx.wake_after(std::time::Duration::from_millis(16));
        false
    }
    pub fn records_changed(&mut self, changed_block_ids: &[String]) {
        let layouts = self.layouts.get_mut();
        for id in changed_block_ids {
            layouts.remove(id);
        }
    }
}

#[cfg(test)]
mod tests;
