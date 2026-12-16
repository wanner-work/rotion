//! Local structural action builders for gutter affordances.
//! The model has no insert-after-empty or arbitrary drop-placement builder.
use crate::{EditorEffect, EditorMut};
use notion_model::{
    Action, CaretHint, ClientId, Operation, Pointer, RecordMap, Transaction, actions,
};
use serde_json::json;

#[derive(Clone, Debug)]
pub(crate) struct BlockMenu {
    pub id: String,
    /// The handle the menu opens beside (a callout's first line carries the callout's).
    pub anchor: String,
    /// The submenu open beside the main list (`Main`: none). From the toolbar, the
    /// menu is only the `TurnInto` list.
    pub section: MenuSection,
    /// Opened from the selection toolbar's block type button: the menu drops down from
    /// the toolbar (or opens above it when there's no room below), and the text selection
    /// and toolbar stay visible while it's open.
    pub from_toolbar: bool,
    /// "Search actions…": filters the actions, block types and colours.
    pub search: rune_edit::TextEdit,
    /// The highlighted row of the main list (keyboard and pointer share it, like Notion),
    /// for the search `highlight_query`: a new search starts at its first row.
    pub highlighted: usize,
    pub highlight_query: String,
    /// The highlighted row of the open submenu, once the keyboard went into it.
    pub sub_highlighted: Option<usize>,
}
impl BlockMenu {
    pub fn new(id: impl Into<String>, section: MenuSection, from_toolbar: bool) -> Self {
        let id = id.into();
        Self {
            anchor: format!("gutter-handle-{id}"),
            id,
            section,
            from_toolbar,
            search: rune_edit::TextEdit::new(""),
            highlighted: 0,
            highlight_query: String::new(),
            sub_highlighted: None,
        }
    }
    /// The highlighted main row for the current search.
    pub fn highlight(&self) -> usize {
        if self.highlight_query == self.query() { self.highlighted } else { 0 }
    }
    pub fn set_highlight(&mut self, index: usize) {
        self.highlighted = index;
        self.highlight_query = self.query().to_owned();
    }
    pub fn query(&self) -> &str {
        self.search.text.trim()
    }
}

/// What a row of the block menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuAct {
    Open(MenuSection),
    Turn(&'static str),
    Color(String),
    CopyLink,
    Duplicate,
    Delete,
}
/// One row of the block menu or a submenu. Rows of another `group` start after a divider,
/// or under their `header` when they have one.
#[derive(Clone, Debug)]
pub(crate) struct MenuEntry {
    pub key: String,
    pub label: String,
    pub hint: Option<&'static str>,
    pub act: MenuAct,
    pub group: u8,
    pub header: Option<&'static str>,
}
fn entry(key: impl Into<String>, label: impl Into<String>, hint: Option<&'static str>, act: MenuAct, group: u8, header: Option<&'static str>) -> MenuEntry {
    MenuEntry { key: key.into(), label: label.into(), hint, act, group, header }
}
/// The block types a block turns into (the slash menu's, without the inserted-only ones).
pub(crate) fn turn_entries() -> Vec<MenuEntry> {
    crate::menus::COMMANDS
        .iter()
        .filter(|c| !matches!(c.kind, "table" | "image" | "file") && !c.kind.starts_with("columns_"))
        .map(|c| entry(format!("block-turn-{}", c.kind), c.title, None, MenuAct::Turn(c.kind), 0, None))
        .collect()
}
/// Notion's colour submenu: text colours, then background colours.
pub(crate) fn color_entries() -> Vec<MenuEntry> {
    let mut out = Vec::new();
    for color in notion_ui::NOTION_COLORS {
        out.push(entry(format!("block-color-{color}"), format!("{} text", capitalized(color)), None, MenuAct::Color(color.to_owned()), 0, Some("Text color")));
    }
    // One `block_color` holds both: the default background resets it like the default text.
    out.push(entry("block-color-default-background", "Default background", None, MenuAct::Color("default".into()), 1, Some("Background color")));
    for color in notion_ui::NOTION_COLORS.into_iter().filter(|c| *c != "default") {
        let value = format!("{color}_background");
        out.push(entry(format!("block-color-{value}"), format!("{} background", capitalized(color)), None, MenuAct::Color(value), 1, Some("Background color")));
    }
    out
}
fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
/// The main list: Turn into, Color, then the block actions. A search lists the actions,
/// block types and colours whose name matches, under their own headers, like Notion.
pub(crate) fn main_entries(query: &str) -> Vec<MenuEntry> {
    let base = [
        entry("block-menu-turn", "Turn into", None, MenuAct::Open(MenuSection::TurnInto), 0, None),
        entry("block-menu-color", "Color", None, MenuAct::Open(MenuSection::Color), 0, None),
        entry("block-menu-copy-link", "Copy link to block", Some("⌘⌃L"), MenuAct::CopyLink, 1, None),
        entry("block-menu-duplicate", "Duplicate", Some("⌘D"), MenuAct::Duplicate, 1, None),
        entry("block-menu-delete", "Delete", Some("Del"), MenuAct::Delete, 1, None),
    ];
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return base.into();
    }
    let hit = |label: &str| label.to_lowercase().contains(&query);
    let mut out: Vec<MenuEntry> = base
        .into_iter()
        .filter(|e| !matches!(e.act, MenuAct::Open(_)) && hit(&e.label))
        .map(|e| MenuEntry { group: 0, header: Some("Actions"), ..e })
        .collect();
    out.extend(turn_entries().into_iter().filter(|e| hit(&e.label)).map(|e| MenuEntry { group: 1, header: Some("Turn into"), ..e }));
    out.extend(color_entries().into_iter().filter(|e| hit(&e.label)).map(|e| MenuEntry { group: 2, header: Some("Color"), ..e }));
    out
}
/// The rows of the open submenu.
pub(crate) fn sub_entries(section: MenuSection) -> Vec<MenuEntry> {
    match section {
        MenuSection::Main => Vec::new(),
        MenuSection::TurnInto => turn_entries(),
        MenuSection::Color => color_entries(),
    }
}
/// The blocks a menu acts on: the selected blocks when the menu's block is one of them
/// (Notion's menu acts on the whole selection), otherwise the block alone.
pub(crate) fn targets(state: &EditorMut<'_>, id: &str) -> Vec<String> {
    match &state.editor.selection {
        Some(crate::input::Selection::Blocks(ids)) if ids.iter().any(|x| x == id) => ids.clone(),
        _ => vec![id.to_owned()],
    }
}
/// Notion's block link: the page, then the block as the fragment.
pub(crate) fn block_link(state: &EditorMut<'_>, id: &str) -> String {
    let compact = |id: &str| id.replace('-', "");
    format!("https://www.notion.so/{}#{}", compact(state.editor.page_id()), compact(id))
}
/// Run a menu row. Returns the text to copy to the clipboard, if any; the menu closes
/// unless the row opens a submenu.
pub(crate) fn perform(mut state: EditorMut<'_>, id: &str, act: &MenuAct, now: f64) -> Option<String> {
    let ids = targets(&state, id);
    match act {
        MenuAct::Open(section) => {
            if let Some(menu) = state.editor.block_menu.as_mut() {
                menu.section = *section;
            }
            return None;
        }
        MenuAct::CopyLink => {
            let link = block_link(&state, id);
            state.editor.block_menu = None;
            state.editor.effects.push(EditorEffect::Toast("Copied link to clipboard".into()));
            return Some(link);
        }
        MenuAct::Turn(kind) => {
            for id in &ids {
                turn(state.reborrow(), id, kind, now);
            }
        }
        MenuAct::Color(value) => {
            for id in &ids {
                color(state.reborrow(), id, value, now);
            }
        }
        MenuAct::Duplicate | MenuAct::Delete if !state.env.read_only => {
            let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
            let action = if *act == MenuAct::Duplicate {
                actions::duplicate(state.records, &state.env.ctx, &refs)
            } else {
                actions::delete_blocks(state.records, &state.env.ctx, &refs)
            };
            crate::input::run_action(&mut state, action, now);
        }
        _ => {}
    }
    state.editor.block_menu = None;
    None
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuSection {
    Main,
    TurnInto,
    Color,
}
pub(crate) use actions::DropSide;
#[derive(Clone, Debug)]
pub(crate) struct BlockDrag {
    pub source: String,
    pub target: String,
    pub side: DropSide,
}

fn action(
    map: &RecordMap,
    ctx: &notion_model::EditContext,
    name: &str,
    ops: Vec<Operation>,
    caret: CaretHint,
) -> notion_model::Result<Action> {
    if ops
        .iter()
        .filter_map(|op| map.record(&op.pointer))
        .any(|record| record.space_id().is_some_and(|space| space != ctx.space_id))
    {
        return Err(notion_model::ModelError::Unavailable(
            "cross-workspace edit",
        ));
    }
    let transaction = Transaction::new(&ctx.space_id, name, ctx.time_ms, ops);
    let inverse = map.inverse_transactions(std::iter::once(&transaction), &ClientId::new())?;
    Ok(Action {
        transaction,
        follow_up: Vec::new(),
        inverse,
        caret,
    })
}

pub(crate) fn insert_below(mut state: EditorMut<'_>, id: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    let result = insert_after_action(state.records, &state.env.ctx, id);
    match result {
        Ok((action, new_id)) => {
            if crate::input::apply(&mut state, action, true, now) {
                crate::input::open_slash(&mut state, &new_id, now);
            }
        }
        Err(error) => state
            .editor
            .effects
            .push(EditorEffect::Toast(error.to_string())),
    }
}
pub(crate) fn insert_after_action(
    map: &RecordMap,
    ctx: &notion_model::EditContext,
    id: &str,
) -> notion_model::Result<(Action, String)> {
    let block = map
        .block(id)
        .ok_or(notion_model::ModelError::Unavailable("missing block"))?;
    let parent = block
        .parent_id()
        .filter(|_| block.parent_table() == Some("block"))
        .ok_or(notion_model::ModelError::Unavailable("block has no parent"))?;
    let new_id = ctx.new_block_id()?;
    let pointer = Pointer::block(&new_id, &ctx.space_id);
    let value = json!({"id":new_id,"type":"text","space_id":ctx.space_id,
        "created_time":ctx.time_ms,"created_by_table":"notion_user","created_by_id":ctx.user_id,
        "last_edited_time":ctx.time_ms});
    let operations = vec![
        Operation::new(pointer.clone(), &[], "set", value),
        Operation::update(
            pointer.clone(),
            json!({"parent_id":parent,"parent_table":"block","alive":true}),
        ),
        Operation::new(
            Pointer::block(parent, &ctx.space_id),
            &["content"],
            "listAfter",
            json!({"after":id,"id":new_id}),
        ),
        Operation::touch(pointer, &ctx.user_id, ctx.time_ms),
    ];
    let action = action(
        map,
        ctx,
        "Text.handleEnter",
        operations,
        CaretHint::text(&new_id, 0),
    )?;
    Ok((action, new_id))
}

pub(crate) fn delete(mut state: EditorMut<'_>, id: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    match actions::delete_blocks(state.records, &state.env.ctx, &[id]) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}
pub(crate) fn turn(mut state: EditorMut<'_>, id: &str, kind: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    match actions::turn_into(state.records, &state.env.ctx, id, kind) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}
pub(crate) fn color(mut state: EditorMut<'_>, id: &str, color: &str, now: f64) {
    if state.env.read_only {
        return;
    }
    let ctx = &state.env.ctx;
    let pointer = Pointer::block(id, &ctx.space_id);
    let operations = vec![
        Operation::new(
            pointer.clone(),
            &["format"],
            "update",
            json!({"block_color":color}),
        ),
        Operation::touch(pointer, &ctx.user_id, ctx.time_ms),
    ];
    match action(
        state.records,
        &state.env.ctx,
        "blockActions.setColor",
        operations,
        CaretHint::Keep,
    ) {
        Ok(action) => {
            crate::input::apply(&mut state, action, true, now);
        }
        Err(e) => state
            .editor
            .effects
            .push(EditorEffect::Toast(e.to_string())),
    }
    state.editor.block_menu = None;
}

pub(crate) fn relocate(mut state: EditorMut<'_>, drag: &BlockDrag, now: f64) {
    if state.env.read_only || drag.source == drag.target {
        return;
    }
    let ids = targets(&state, &drag.source);
    let refs: Vec<_> = ids.iter().map(String::as_str).collect();
    let action = actions::drop_blocks(state.records, &state.env.ctx, &refs, &drag.target, drag.side);
    crate::input::run_action(&mut state, action, now);
}
