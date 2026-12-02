# Contract between `app` and `notion-editor`

Two agents build these in parallel. Both MUST follow this interface. If one side needs a change, keep it
backward compatible and document it here.

## Ownership

- `app` owns: the `RecordMap` (one per signed-in user, all workspaces), networking (notion-api worker,
  write batching), persistence (notion-store), tabs, sidebar, search, login, toasts, DB views.
- `notion-editor` owns: everything inside the page content area of ONE open page: title, blocks, caret,
  selection, layout cache, input/IME, slash/mention/emoji popups, inline toolbar, block menu, drag handle,
  undo/redo stack (per page editor instance; spec 7.12), placeholders, virtualised rendering.

## API (crate notion-editor)

```rust
pub struct Editor { /* private */ }               // one per tab showing a page

pub struct EditorEnv<'a> {                         // read-only inputs for a frame
    pub ctx: &'a notion_model::EditContext,        // space_id, user_id, client_id (session), time
    pub toggles_open: &'a rustc_hash::FxHashSet<String>,   // locally stored open toggles
    pub read_only: bool,                           // kill switch / locked
}

pub enum EditorEffect {
    /// Ops already applied locally to the RecordMap by the editor. App must enqueue + send them.
    /// `flush_now`: structural action → send immediately; typing → ~750 ms batch.
    Commit { transactions: Vec<notion_model::Transaction>, flush_now: bool },
    OpenPage { page_id: String, new_tab: bool },
    OpenUrl(String),
    SetToggle { block_id: String, open: bool },     // app persists via store.toggle_set
    /// Editor needs search results (for @ / [[ mention menu). App runs notion-api search
    /// (source "mention_menu") and calls Editor::set_mention_results(req, results).
    SearchMentions { req: u64, query: String },
    UploadImage { block_id: String, path: std::path::PathBuf },   // P3
    Toast(String),
}

impl Editor {
    pub fn new(page_id: impl Into<String>) -> Self;
    pub fn page_id(&self) -> &str;
    /// Build the page content element (scrollable, virtualised). `lens` gives handlers mutable access.
    pub fn view<S: 'static>(&self, records: &notion_model::RecordMap, env: &EditorEnv, pal: &notion_ui::Pal,
                            cx: &mut rune::Cx<S>, lens: fn(&mut S) -> EditorMut<'_>) -> rune::El;
    /// Effects produced by input since the last call. App drains these after every handler / in poll.
    pub fn drain_effects(&mut self) -> Vec<EditorEffect>;
    pub fn set_mention_results(&mut self, req: u64, results: Vec<MentionResult>);
    pub fn focus_title(&mut self);                 // e.g. after creating a page
    pub fn scroll_y(&self) -> f32; pub fn set_scroll_y(&mut self, y: f32);   // persisted per tab
    /// Remote changes merged into the RecordMap: editor must re-validate caret/selection and layout cache.
    pub fn records_changed(&mut self, changed_block_ids: &[String]);
}

pub struct EditorMut<'a> {
    pub editor: &'a mut Editor,
    pub records: &'a mut notion_model::RecordMap,
    pub env: EditorEnvOwned,          // owned copy of EditContext etc. for building actions in handlers
}

pub struct MentionResult { pub kind: MentionKind /* Page|User|Date */, pub id: String, pub title: String, pub icon: Option<String> }
```

The app wires: `fn lens(s: &mut AppState) -> EditorMut<'_>` returning the active tab's editor plus the
shared RecordMap. After every frame/handler the app calls `drain_effects` (e.g. in `AppSpec::poll`).

The editor builds ALL edits via `notion_model::actions::*` builders, applies them with `Action::apply` to the
RecordMap, pushes inverse ops onto its undo stack and emits `EditorEffect::Commit`.

Until the real editor exists, the app may render a placeholder; the app must compile against this API, so the
editor agent creates the stub signatures FIRST (within its first steps) so the app agent can integrate.

## Host hooks (added in wave 2, wired in app/src/main.rs)

- `App::on_ime(|s, ev, tx| AppState::editor_lens(s).on_ime(ev, tx))` — IME goes to the active editor.
- In `AppSpec::poll`: `tab.editor.poll(tx, AppState::editor_lens)` — drives drag-selection autoscroll.

## Database page property hook

`Editor::view_with_page_properties` keeps `view` and `view_with_embed` compatible,
adding a host callback `fn(&S, page_id: &str) -> Option<El>`. Its element is mounted
immediately after the title, within the editor scroll/content column. The callback
is outside the title's memo so local visibility expansion and collection/user
record updates render without changing the editable title. The app uses
`db::properties::page_properties` (read-only, all schema fields except title) via
`page_host::entry_properties`; `None` leaves ordinary pages unchanged.
