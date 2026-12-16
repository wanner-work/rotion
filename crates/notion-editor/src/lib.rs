//! Per-page Notion editor.
use notion_model::{EditContext, RecordMap, Transaction};
use rustc_hash::FxHashSet;
use std::path::PathBuf;
mod gutter;
mod icon;
mod notion_icons;
mod input;
mod mention;
mod menus;
mod page_width;
mod render;
mod table;
pub use page_width::{page_content_width, page_is_full_width};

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
    /// A shorter-lived copy of this handle, for helpers that consume one.
    pub(crate) fn reborrow(&mut self) -> EditorMut<'_> {
        EditorMut { editor: self.editor, records: self.records, env: self.env.clone() }
    }
    /// Forward a root-level paste event to this editor, when the host receives one.
    pub fn on_paste(self, content: &rune::ClipboardContent, tx: &mut rune::Tx) {
        if self.env.read_only {
            return;
        }
        if self.editor.focused && !content.files().is_empty() {
            let anchor = self.editor.selection.as_ref().and_then(|s| match s { input::Selection::Text { block, .. } => Some(block.clone()), input::Selection::Cross { focus_block, .. } => Some(focus_block.clone()), input::Selection::Blocks(ids) => ids.last().cloned() });
            self.on_drop_files(content.files(), anchor.as_deref(), tx);
            return;
        }
        // A screenshot or an image copied from a browser or Preview is only pixels on the
        // clipboard, no file. Save it like Notion names it and upload it like a pasted file.
        // Text beside the image (a copied table cell, a document) wins, as in Notion.
        if self.editor.focused && self.editor.table_cell.is_none() && content.text().trim().is_empty()
            && let Some(image) = content.image()
        {
            match save_pasted_image(image.png()) {
                Ok(path) => {
                    let anchor = self.editor.selection.as_ref().and_then(|s| match s { input::Selection::Text { block, .. } => Some(block.clone()), input::Selection::Cross { focus_block, .. } => Some(focus_block.clone()), input::Selection::Blocks(ids) => ids.last().cloned() });
                    self.on_drop_files(&[path], anchor.as_deref(), tx);
                }
                Err(e) => {
                    self.editor.effects.push(EditorEffect::Toast(format!("The pasted image couldn't be saved: {e}")));
                    tx.instant();
                }
            }
            return;
        }
        if self.editor.table_cell.is_some() {
            let handled = table::paste(EditorMut {editor:self.editor, records:self.records, env:self.env.clone()}, content.text(), tx.clock());
            if !handled {
                if let Some(cell)=self.editor.table_cell.as_mut() {cell.edit.insert(content.text());}
                table::commit(EditorMut {editor:self.editor, records:self.records, env:self.env.clone()}, tx.clock());
            }
            if let Some(cell)=&self.editor.table_cell {tx.focus(format!("table-input-{}-{}",cell.row,cell.col),false);}
            tx.instant(); return;
        }
        if !self.editor.focused { return; }
        input::paste(self, content, tx.clock());
        tx.instant();
    }
    /// Insert local files after a block, or at the end of this page.
    pub fn on_drop_files(mut self, files: &[PathBuf], after: Option<&str>, tx: &mut rune::Tx) {
        if self.env.read_only { return; }
        let page = self.editor.page_id.clone();
        let mut anchor = after.map(str::to_owned).or_else(|| self.records.block(&page).and_then(|p| p.content_ids().last().map(str::to_owned)));
        for path in files {
            if !path.is_file() {
                self.editor.effects.push(EditorEffect::Toast("Only files can be uploaded, not folders".into()));
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match notion_model::actions::create_attachment(self.records, &self.env.ctx, &page, anchor.as_deref(), &name) {
                Ok((action, id)) => {
                    if input::apply(&mut self, action, true, tx.clock()) {
                        self.editor.effects.push(EditorEffect::UploadImage { block_id: id.clone(), path: path.clone() });
                        anchor = Some(id);
                    }
                }
                Err(e) => self.editor.effects.push(EditorEffect::Toast(e.to_string())),
            }
        }
        tx.instant();
    }
    /// Fill an empty media block; additional files become following blocks.
    pub fn attach_files(mut self, block: &str, files: &[PathBuf], tx: &mut rune::Tx) {
        if self.env.read_only {
            return;
        }
        let Some(path) = files.first() else {
            return;
        };
        if !path.is_file() {
            self.editor.effects.push(EditorEffect::Toast(
                "Choose a regular file, not a folder".into(),
            ));
            return;
        }
        let block_kind = self
            .records
            .block(block)
            .map(|b| b.block_type().to_owned());
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let allowed = match block_kind.as_deref() {
            Some("image") => Some((render::file_view::IMAGE_EXTENSIONS, "Choose an image for an image block")),
            Some("video") => Some((render::file_view::VIDEO_EXTENSIONS, "Choose a video for a video block")),
            Some("audio") => Some((render::file_view::AUDIO_EXTENSIONS, "Choose an audio file for an audio block")),
            _ => None,
        };
        if let Some((extensions, message)) = allowed
            && !extensions.contains(&extension.as_str())
        {
            self.editor.effects.push(EditorEffect::Toast(message.into()));
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let action =
            notion_model::actions::prepare_attachment(self.records, &self.env.ctx, block, &name);
        match action {
            Ok(action) => {
                if input::apply(&mut self, action, true, tx.clock()) {
                    self.editor.effects.push(EditorEffect::UploadImage {
                        block_id: block.to_owned(),
                        path: path.clone(),
                    });
                    if files.len() > 1 {
                        self.on_drop_files(&files[1..], Some(block), tx);
                    }
                }
            }
            Err(e) => self.editor.effects.push(EditorEffect::Toast(e.to_string())),
        }
        tx.instant();
    }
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
        /// A middle click: a new tab that is not selected (the current page stays).
        background: bool,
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
    /// A click on an image block: show it large.
    OpenImage {
        block_id: String,
    },
    /// A click on a PDF or file block: open its file (the host downloads it first).
    OpenFile {
        block_id: String,
    },
    /// A file chosen as the page's cover (the host uploads it and sets `page_cover`).
    UploadCover {
        page_id: String,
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
/// Draws an image icon: (state, icon, block id, size, dark) → element, `None` while loading.
pub type IconHook<S> = fn(&S, &str, &str, f32, bool) -> Option<rune::El>;

/// An image block's picture as the host has it.
#[derive(Clone, Debug)]
pub enum HostImage {
    Loading,
    Ready(rune::Image),
    Failed,
}
/// Loads an image block's picture: (state, block id, source, drawn width in points).
pub type ImageHook<S> = fn(&S, &str, &str, f32) -> HostImage;
/// Loads a page cover or gallery thumbnail: (state, owner, source, decode side in points).
/// `owner` is the page id for a page cover, or [`COVER_GALLERY_OWNER`] for gallery thumbnails.
pub type CoverHook<S> = fn(&S, &str, &str, f32) -> HostImage;
/// The `owner` passed to [`CoverHook`] for cover-picker gallery thumbnails.
pub const COVER_GALLERY_OWNER: &str = render::cover_view::GALLERY_OWNER;
/// The decode side in points the cover picker asks gallery thumbnails for.
pub const COVER_THUMB_SIDE: f32 = render::cover_view::THUMB_SIDE;
pub use render::cover_view::{GalleryItem, GALLERY as COVER_GALLERY, cover_height, cover_position};

/// A file's name from its source (`attachment:<id>:<name>` or a URL's last segment).
pub use render::file_view::name_of as file_name_of;

/// A PDF or file block's file as the host has it.
#[derive(Clone, Debug, PartialEq)]
pub enum HostFile {
    Idle,
    /// Being downloaded to open; the share done when the size is known.
    Opening(Option<f32>),
}
/// A PDF or file block's state: (state, block id).
pub type FileHook<S> = fn(&S, &str) -> HostFile;

/// Host renderers the editor calls while building rows (all optional).
pub struct EditorHooks<S> {
    /// Inline database blocks (`collection_view`): called with the app state and the block id.
    pub embed: Option<fn(&S, &str) -> Option<rune::El>>,
    /// Read-only page properties, mounted directly below the title (database entry pages).
    pub properties: Option<fn(&S, &str) -> Option<rune::El>>,
    /// An image page icon (a URL, Notion's `/icons/…` or an `attachment:`), called with the
    /// icon, the block it belongs to, the size in points and dark mode; `None` while it loads.
    pub icon: Option<IconHook<S>>,
    /// Image blocks (`image`): the picture for the block's source; without it they draw as
    /// a card with the file name.
    pub image: Option<ImageHook<S>>,
    /// PDF and file blocks (`pdf`, `file`): whether the host is opening the file; without it
    /// they draw as a card too.
    pub file: Option<FileHook<S>>,
    /// Page covers (`format.page_cover`) and the cover picker's gallery thumbnails.
    pub cover: Option<CoverHook<S>>,
    /// The host mounts the ⋮⋮ block menu at its root through
    /// [`Editor::block_menu_overlay`] (so a clipping page panel doesn't cut it); the editor
    /// then leaves it out of its own view.
    pub menus_at_root: bool,
}
impl<S> Default for EditorHooks<S> {
    fn default() -> Self {
        Self { embed: None, properties: None, icon: None, image: None, file: None, cover: None, menus_at_root: false }
    }
}
impl<S> Clone for EditorHooks<S> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<S> Copy for EditorHooks<S> {}

/// Find on page as the find bar shows it: the current match (0-based) and how many there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindStatus {
    pub current: Option<usize>,
    pub total: usize,
}

pub struct Editor {
    page_id: String,
    /// Find on page: the query, its matches and the current one (refreshed while rendering
    /// when the page changes).
    find: std::cell::RefCell<Option<render::find::Find>>,
    /// The current match is being scrolled to.
    find_reveal: Option<render::find::Reveal>,
    /// The last text press (block, time, window point, run length): counts double and
    /// triple clicks across re-renders (the selection toolbar wraps the text after a
    /// double click, which restarts the runtime's own click count).
    last_press: Option<(String, f64, [f32; 2], u32)>,
    effects: Vec<EditorEffect>,
    scroll_y: std::rc::Rc<std::cell::Cell<f32>>,
    pending_scroll: std::rc::Rc<std::cell::Cell<Option<f32>>>,
    /// A block to reveal after layout on the next poll (table of contents), with retries.
    pending_scroll_to: std::rc::Rc<std::cell::RefCell<Option<(String, u8)>>>,
    /// Floating table of contents hover state and cached heading positions.
    toc_float: std::cell::RefCell<render::toc_float::State>,
    viewport: [f32; 4],
    /// Effective text column width (page_content_width) of the last render.
    content_width: std::cell::Cell<f32>,
    drag_point: Option<[f32; 2]>,
    /// The selection rectangle dragged out beside the blocks, from its start to the pointer,
    /// in document coordinates (x from the editor's left, y from the top of the page).
    marquee: Option<([f32; 2], [f32; 2])>,
    selection: Option<input::Selection>,
    /// Fixed edge of a Shift range; block ids themselves stay in document order.
    block_anchor: Option<String>,
    undo: Vec<input::History>,
    redo: Vec<input::History>,
    goal_x: Option<f32>,
    preedit: String,
    preedit_cursor: usize,
    layouts: std::cell::RefCell<rustc_hash::FxHashMap<String, render::CachedLayout>>,
    drag_anchor: Option<input::TextDrag>,
    slash: Option<menus::Slash>,
    /// The code block whose language picker is open.
    code_menu: Option<String>,
    /// The open page icon picker.
    icon_picker: Option<icon::IconPicker>,
    /// The open page cover picker, the cover reposition mode and a scene-only hover hint.
    cover_picker: Option<render::cover_view::CoverPicker>,
    cover_reposition: Option<render::cover_view::CoverReposition>,
    cover_hint: bool,
    header_hint: bool,
    focused: bool,
    pending_focus: std::rc::Rc<std::cell::Cell<bool>>,
    select_all_armed: bool,
    typing_marks: Vec<notion_model::Mark>,
    block_menu: Option<gutter::BlockMenu>,
    block_drag: Option<gutter::BlockDrag>,
    link_prompt: Option<input::LinkPrompt>,
    toolbar_color: bool,
    mention: Option<mention::MentionMenu>,
    mention_seq: u64,
    mention_labels: rustc_hash::FxHashMap<String, String>,
    paste_plain: bool,
    table_cell: Option<table::Cell>,
    table_menu: Option<table::Menu>,
    table_range: Option<table::RangeSel>,
    table_resize: Option<table::Resize>,
    /// A gap between two columns being dragged: live widths, saved on release.
    column_resize: Option<render::columns_view::Resize>,
    /// An image block being resized by its handles: the block, its width when the drag
    /// began and its width now.
    image_resize: Option<(String, f32, f32)>,
    /// An image block's caption being edited: the block and the text field.
    image_caption: Option<(String, rune::TextEdit)>,
    table_move: Option<table::Moving>,
    document: std::cell::RefCell<Option<render::DocumentCache>>,
    dirty_rows: std::cell::RefCell<rustc_hash::FxHashSet<String>>,
    dirty_structure: std::cell::Cell<bool>,
    document_revision: std::cell::Cell<u64>,
    /// Recent input (key, modifiers, block kind, caret) for diagnostics when a command fails.
    input_log: std::collections::VecDeque<String>,
    /// Clicks and editing keys for the host's activity log (no typed characters or text), drained
    /// by [`Editor::drain_activity`].
    activity: Vec<String>,
}
impl Editor {
    /// The most recent editor inputs, oldest first (diagnostics).
    pub fn input_log(&self) -> Vec<String> {
        self.input_log.iter().cloned().collect()
    }
    /// What the user did in the page since the last call, oldest first: clicks into text and
    /// editing keys, with the block kind, the end of its id and the caret offset, never the text.
    pub fn drain_activity(&mut self) -> Vec<String> {
        std::mem::take(&mut self.activity)
    }
    pub(crate) fn note_activity(&mut self, what: String) {
        // The host drains every frame; a cap only guards a host that never does.
        if self.activity.len() < 64 {
            self.activity.push(what);
        }
    }
    /// Open or close a toggle (or toggle heading).
    pub(crate) fn set_toggle(&mut self, block_id: String, open: bool) {
        self.effects.push(EditorEffect::SetToggle { block_id, open });
    }

    pub fn new(page_id: impl Into<String>) -> Self {
        Self {
            page_id: page_id.into(),
            find: std::cell::RefCell::new(None),
            find_reveal: None,
            last_press: None,
            effects: Vec::new(),
            input_log: std::collections::VecDeque::new(),
            activity: Vec::new(),
            scroll_y: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            pending_scroll: std::rc::Rc::new(std::cell::Cell::new(None)),
            pending_scroll_to: std::rc::Rc::new(std::cell::RefCell::new(None)),
            toc_float: std::cell::RefCell::new(render::toc_float::State::default()),
            viewport: [0.0; 4],
            content_width: std::cell::Cell::new(notion_ui::EditorMetrics::CONTENT_MAX_WIDTH),
            drag_point: None,
            marquee: None,
            block_anchor: None,
            selection: None,
            undo: Vec::new(),
            redo: Vec::new(),
            goal_x: None,
            preedit: String::new(),
            preedit_cursor: 0,
            layouts: std::cell::RefCell::new(rustc_hash::FxHashMap::default()),
            drag_anchor: None,
            slash: None,
            code_menu: None,
            icon_picker: None,
            cover_picker: None,
            cover_reposition: None,
            cover_hint: false,
            header_hint: false,
            focused: false,
            pending_focus: std::rc::Rc::new(std::cell::Cell::new(false)),
            select_all_armed: false,
            typing_marks: Vec::new(),
            block_menu: None,
            block_drag: None,
            link_prompt: None,
            toolbar_color: false,
            mention: None,
            mention_seq: 0,
            mention_labels: rustc_hash::FxHashMap::default(),
            paste_plain: false,
            table_cell: None,
            table_menu: None,
            table_range: None,
            table_resize: None,
            column_resize: None,
            image_resize: None,
            image_caption: None,
            table_move: None,
            document: std::cell::RefCell::new(None),
            dirty_rows: std::cell::RefCell::new(rustc_hash::FxHashSet::default()),
            dirty_structure: std::cell::Cell::new(true),
            document_revision: std::cell::Cell::new(0),
        }
    }
    pub fn page_id(&self) -> &str {
        &self.page_id
    }
    /// The key of the page's focusable scroll view (focus it to give the editor the keyboard).
    pub fn focus_key(&self) -> String {
        format!("editor-scroll-{}", self.page_id)
    }
    /// The selected text when it lies within one block (a find query to start from).
    pub fn selected_text(&self, records: &RecordMap) -> Option<String> {
        let input::Selection::Text { block, anchor, focus } = self.selection.as_ref()? else { return None };
        let block_record = records.block(block)?;
        let text = block_record.crdt().map(|t| t.visible_text()).unwrap_or_else(|_| block_record.title());
        let start = input::boundary(&text, (*anchor).min(*focus));
        let end = input::boundary(&text, (*anchor).max(*focus));
        let out = text.get(start..end)?.to_owned();
        (!out.trim().is_empty() && !out.contains('\n')).then_some(out)
    }
    /// Find on page: searches for `query` (all toggles' text included) and makes the first
    /// match at or after the previous current match (else the caret) current.
    pub fn find(&mut self, records: &RecordMap, query: &str, case_sensitive: bool) -> FindStatus {
        let previous = self.find.borrow_mut().take();
        let found = render::find::set_query(self, records, previous.as_ref(), query, case_sensitive);
        *self.find.borrow_mut() = Some(found);
        self.find_status(records)
    }
    /// Moves to the next (or previous) match, wrapping around the page.
    pub fn find_step(&mut self, records: &RecordMap, forward: bool) -> FindStatus {
        if let Some(found) = self.find.get_mut().as_mut() {
            let total = found.matches.len();
            if total > 0 {
                found.current = Some(match found.current {
                    Some(i) if forward => (i + 1) % total,
                    Some(i) => (i + total - 1) % total,
                    None if forward => 0,
                    None => total - 1,
                });
            }
        }
        self.find_status(records)
    }
    /// The current match and the number of matches (found again if the page changed).
    pub fn find_status(&self, records: &RecordMap) -> FindStatus {
        let mut found = self.find.borrow_mut();
        let Some(found) = found.as_mut() else { return FindStatus::default() };
        found.refresh(self, records);
        FindStatus { current: found.current, total: found.matches.len() }
    }
    pub fn find_active(&self) -> bool {
        self.find.borrow().is_some()
    }
    /// Brings the current match into view: returns the closed toggles around it, which the
    /// host opens, and scrolls to it on the next polls ([`Editor::poll`]).
    pub fn find_reveal(&mut self, records: &RecordMap, toggles_open: &FxHashSet<String>, tx: &mut rune::Tx) -> Vec<String> {
        let target = {
            let found = self.find.borrow();
            found.as_ref().and_then(|found| render::find::reveal(self, records, found, toggles_open))
        };
        let Some((open, reveal)) = target else { return Vec::new() };
        if !open.is_empty() {
            self.invalidate_structure();
        }
        self.find_reveal = Some(reveal);
        tx.request_poll();
        open
    }
    /// Ends find on page. With `select`, the current match becomes the text selection (when
    /// it is in a block's text, not a table cell), as a browser leaves it after Escape.
    pub fn end_find(&mut self, records: &RecordMap, select: bool) {
        let found = self.find.get_mut().take();
        self.find_reveal = None;
        let Some(found) = found.filter(|_| select) else { return };
        let Some(m) = found.current.and_then(|i| found.matches.get(i)).filter(|m| m.cell.is_none()) else { return };
        let anchor = render::model_offset(self, records, &m.block, m.start);
        let focus = render::model_offset(self, records, &m.block, m.end);
        self.selection = Some(input::Selection::Text { block: m.block.clone(), anchor, focus });
        self.goal_x = None;
    }
    pub fn view<S: 'static>(
        &self,
        records: &RecordMap,
        env: &EditorEnv<'_>,
        pal: &notion_ui::Pal,
        cx: &mut rune::Cx<S>,
        lens: fn(&mut S) -> EditorMut<'_>,
    ) -> rune::El {
        render::view(self, records, env, pal, cx, lens, EditorHooks::default())
    }
    /// Like [`Editor::view`], but inline database blocks (`collection_view`) are rendered by the
    /// host through `embed` (called with the app state and the block id while the row is built).
    pub fn view_with_embed<S: 'static>(
        &self,
        records: &RecordMap,
        env: &EditorEnv<'_>,
        pal: &notion_ui::Pal,
        cx: &mut rune::Cx<S>,
        lens: fn(&mut S) -> EditorMut<'_>,
        embed: fn(&S, &str) -> Option<rune::El>,
    ) -> rune::El {
        render::view(self, records, env, pal, cx, lens, EditorHooks { embed: Some(embed), ..EditorHooks::default() })
    }
    /// Host-supplied read-only page properties, mounted directly below the title.
    /// Used by database entry pages opened in normal page tabs.
    pub fn view_with_page_properties<S: 'static>(
        &self,
        records: &RecordMap,
        env: &EditorEnv<'_>,
        pal: &notion_ui::Pal,
        cx: &mut rune::Cx<S>,
        lens: fn(&mut S) -> EditorMut<'_>,
        embed: fn(&S, &str) -> Option<rune::El>,
        properties: fn(&S, &str) -> Option<rune::El>,
    ) -> rune::El {
        render::view(self, records, env, pal, cx, lens, EditorHooks { embed: Some(embed), properties: Some(properties), ..EditorHooks::default() })
    }
    /// The effective text column width of the open page in this editor's current viewport
    /// (see [`page_content_width`]): 708 pt on a normal page, the whole viewport minus
    /// 96 pt padding on each side for a full-width page.
    pub fn content_max_width(&self, records: &RecordMap) -> f32 {
        page_content_width(records, &self.page_id, self.viewport[2])
    }
    /// The editor's laid-out width in points (its viewport), for clamping media widths.
    pub fn viewport_width(&self) -> f32 {
        self.viewport[2]
    }
    /// Headless scenes: seed the editor's viewport before the first layout pass, so
    /// viewport-relative sizes (covers, wide and full-width images) are right on frame 0.
    pub fn set_viewport_for_scene(&mut self, viewport: [f32; 4]) {
        self.viewport = viewport;
    }
    /// The effective content width used by the last render (cached for drag probing).
    pub fn content_width(&self) -> f32 {
        self.content_width.get()
    }
    /// The page view with every host renderer in [`EditorHooks`].
    pub fn view_with_hooks<S: 'static>(
        &self,
        records: &RecordMap,
        env: &EditorEnv<'_>,
        pal: &notion_ui::Pal,
        cx: &mut rune::Cx<S>,
        lens: fn(&mut S) -> EditorMut<'_>,
        hooks: EditorHooks<S>,
    ) -> rune::El {
        render::view(self, records, env, pal, cx, lens, hooks)
    }
    /// The open ⋮⋮ block menu, for a host that mounts it at its root (see
    /// [`EditorHooks::menus_at_root`]).
    pub fn block_menu_overlay<S: 'static>(
        &self,
        records: &RecordMap,
        pal: &notion_ui::Pal,
        lens: fn(&mut S) -> EditorMut<'_>,
    ) -> Option<rune::El> {
        render::block_menu_overlay(self, records, pal, lens)
    }
    pub fn drain_effects(&mut self) -> Vec<EditorEffect> {
        std::mem::take(&mut self.effects)
    }
    pub fn set_mention_results(&mut self, req: u64, results: Vec<MentionResult>) {
        if let Some(menu) = self.mention.as_mut().filter(|m| m.req == req) {
            for item in results {
                if (!menu.pages_only || item.kind == MentionKind::Page)
                    && !menu
                        .results
                        .iter()
                        .any(|old| old.kind == item.kind && old.id == item.id)
                {
                    menu.results.push(item);
                }
            }
        }
    }
    /// Headless scenes: the page cover's hover controls visible ("Change cover" | "Reposition").
    pub fn cover_controls_for_scene(&mut self) {
        self.cover_hint = true;
    }
    /// Headless scenes: the cover picker open on its Gallery tab.
    pub fn cover_picker_for_scene(&mut self) {
        self.cover_hint = true;
        self.cover_picker = Some(render::cover_view::CoverPicker::new());
        self.cover_reposition = None;
    }
    /// Headless scenes: the reposition mode active ("Save position" | "Cancel", hint pill).
    pub fn cover_reposition_for_scene(&mut self) {
        self.cover_hint = true;
        self.cover_picker = None;
        self.cover_reposition = Some(render::cover_view::CoverReposition::new());
    }
    /// Headless scenes: the title header's hover controls ("Add icon", "Add cover") visible.
    pub fn header_controls_for_scene(&mut self) {
        self.header_hint = true;
    }
    /// Headless scenes: show the slash menu on `block` with nothing typed yet.
    pub fn open_slash_for_scene(&mut self, block: &str) {
        self.slash = Some(menus::Slash { block: block.into(), start: 0, end: 0, query: String::new(), selected: 0 });
    }
    /// Headless scenes: the ⋮⋮ menu of `block`, the block selected, with `submenu` ("turn"
    /// or "color") open beside it.
    pub fn open_block_menu_for_scene(&mut self, block: &str, submenu: Option<&str>) {
        self.selection = Some(input::Selection::Blocks(vec![block.into()]));
        let section = match submenu {
            Some("turn") => gutter::MenuSection::TurnInto,
            Some("color") => gutter::MenuSection::Color,
            _ => gutter::MenuSection::Main,
        };
        let mut menu = gutter::BlockMenu::new(block, section, false);
        menu.set_highlight(usize::from(section == gutter::MenuSection::Color));
        self.block_menu = Some(menu);
    }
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
    /// Scroll the page so block `id`'s text sits near the top (about 80 pt below the
    /// viewport edge), applied once layout has the row (the host poll drives it).
    pub fn scroll_to_block(&mut self, id: &str) {
        *self.pending_scroll_to.borrow_mut() = Some((id.to_owned(), 0));
    }
    /// Re-apply the remembered scroll offset when the page view mounts again (e.g. its
    /// tab becomes active), instead of the fresh scroller's top.
    pub fn restore_scroll(&self) {
        self.pending_scroll.set(Some(self.scroll_y.get()));
    }
    /// Like [`Editor::restore_scroll`], but already in the transaction that shows the page
    /// (tab switch, back/forward), so its first frame is drawn at the remembered height
    /// instead of at the top and then jumping.
    pub fn restore_scroll_now(&self, tx: &mut rune::Tx) {
        let y = self.pending_scroll.get().unwrap_or(self.scroll_y.get());
        tx.scroll_to_y(format!("editor-scroll-{}", self.page_id), y);
    }
    /// Drive edge scrolling while a text or block drag is active. Call from the host poll hook.
    pub fn poll<S: 'static>(
        &mut self,
        tx: &mut rune::Tx,
        lens: fn(&mut S) -> EditorMut<'_>,
    ) -> bool {
        render::find::poll_reveal(self, tx, lens);
        render::toc_view::poll_scroll(self, tx, lens);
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
        let point = [
            x.clamp(left + 1.0, left + width - 1.0),
            y.clamp(top + 1.0, top + height - 1.0),
        ];
        if let Some((start, _)) = self.marquee {
            // The page scrolled under the pointer: the rectangle follows to the new content.
            let end = [x - left, y - top + (self.scroll_y.get() + speed).max(0.0)];
            self.marquee = Some((start, end));
            render::select_marquee(tx, key, lens);
        } else if let Some(drag) = &self.block_drag {
            render::pick_block(tx, key, point, drag.source.clone(), lens, self.viewport, self.content_width.get());
        } else {
            render::pick_drag(tx, key, point, lens);
        }
        tx.wake_after(std::time::Duration::from_millis(16));
        false
    }
    pub fn records_changed(&mut self, changed_block_ids: &[String]) {
        let layouts = self.layouts.get_mut();
        for id in changed_block_ids {
            layouts.remove(id);
        }
        self.invalidate_structure();
    }
    pub(crate) fn invalidate_structure(&self) {
        self.dirty_structure.set(true);
        self.document_revision
            .set(self.document_revision.get().wrapping_add(1));
    }
    pub(crate) fn invalidate_transactions(&self, transactions: &[Transaction]) {
        let mut rows = self.dirty_rows.borrow_mut();
        for op in transactions.iter().flat_map(|t| &t.operations) {
            if op.pointer.table != "block" {
                continue;
            }
            rows.insert(op.pointer.id.clone());
            if matches!(
                op.command.as_str(),
                "set"
                    | "listAfter"
                    | "listBefore"
                    | "listRemove"
                    | "insertChildrenAfter"
                    | "moveTextSlice"
                    | "moveTextSliceIntoBlock"
            ) || (op.command == "update"
                && (op.args.get("type").is_some()
                    || op.args.get("parent_id").is_some()
                    || op.args.get("alive").is_some()
                    || op.args.get("list_format").is_some()
                    || op.args.get("column_ratio").is_some()))
            {
                self.dirty_structure.set(true);
            }
        }
        self.document_revision
            .set(self.document_revision.get().wrapping_add(1));
    }
}

#[cfg(test)]
mod tests;

/// Writes a pasted image to its own temporary folder as `image.png`, the name Notion gives
/// pasted images, and returns its path for the upload.
fn save_pasted_image(png: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("rotion-pasted").join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("image.png");
    std::fs::write(&path, png)?;
    Ok(path)
}
