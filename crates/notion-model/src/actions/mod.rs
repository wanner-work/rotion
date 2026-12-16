//! Transaction builders. The input RecordMap is never modified.

mod attachment;
pub use attachment::{create_attachment, create_media_block, fail_attachment, finish_attachment, prepare_attachment};
mod columns;
pub use columns::{create_columns, resize_columns};
mod cover;
pub use cover::{set_page_cover, set_page_cover_position, set_uploaded_cover};

mod database;
pub use database::{create_database_page, edit_database_property, resize_database_column};
mod page;
pub use page::{TOGGLE_ACTION as PAGE_TOGGLE_ACTION, page_floating_toc, page_is_full_width, set_page_floating_toc, set_page_full_width};
mod favorites;
mod sidebar;
pub use sidebar::{SIDEBAR_DROP_ACTION, SidebarParent, SidebarPosition, move_sidebar_page, reorder_favorite, sidebar_parent};
pub use favorites::{BOOKMARK_ACTION, UNBOOKMARK_ACTION, is_favorite, set_favorite};
mod structure;
mod table;
mod text;
mod transform;

use serde_json::{Value, json};

use crate::{
    Block, ClientId, CrdtText, ModelError, Operation, Pointer, RecordMap, Result, Transaction,
};

pub use structure::{
    Direction, DropSide, drop_blocks, PageDestination, backspace_at_start, create_page, delete_blocks, delete_forward,
    duplicate, enter, fill_block, indent, insert_blocks, move_blocks, outdent, pasteable_kind,
    replace_rich_text, unwrap_container, PasteBlock, PastePosition,
};
pub use table::{
    table_add_column, table_add_row, table_create, table_delete_column, table_delete_row,
    table_duplicate_row, table_header, table_move_column, table_move_row, table_reorder_rows,
    table_resize_column, table_set_cell, table_set_widths,
};
pub use text::{
    annotate_selection, delete_range, insert_mention, remove_annotation, replace_text,
    toggle_annotation, type_text,
};
pub use transform::{markdown_prefix_shortcut, markdown_shortcut, set_code_language, set_image_caption, set_image_full_width, set_image_width, set_page_icon, slash_replace, toggle_todo, turn_into};

/// Reconstructed ancestor rule (J1-J5): a parent page's `last_edited_time` is
/// refreshed by an edit only when it is more than this far behind. Observed
/// touches were 41-153s stale, non-touches 0-13.5s.
pub(crate) const PARENT_TOUCH_INTERVAL_MS: u64 = 30_000;

#[derive(Clone, Debug)]
pub struct EditContext {
    pub space_id: String,
    pub user_id: String,
    pub client_id: ClientId,
    pub time_ms: u64,
}

impl EditContext {
    pub fn new(
        space_id: impl Into<String>,
        user_id: impl Into<String>,
        client_id: ClientId,
        time_ms: u64,
    ) -> Self {
        Self {
            space_id: space_id.into(),
            user_id: user_id.into(),
            client_id,
            time_ms,
        }
    }

    pub fn new_block_id(&self) -> Result<String> {
        Ok(uuid::Uuid::new_v4().to_string())
    }

    fn block(&self, id: &str) -> Pointer {
        Pointer::block(id, &self.space_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaretHint {
    Keep,
    Text { block_id: String, offset: usize },
    Blocks(Vec<String>),
    Clear,
    Page(String),
}

impl CaretHint {
    pub fn text(block_id: impl Into<String>, offset: usize) -> Self {
        Self::Text {
            block_id: block_id.into(),
            offset,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Action {
    pub transaction: Transaction,
    /// Slash acceptance emits the filter deletion and the block replacement separately.
    pub follow_up: Vec<Transaction>,
    /// Apply in the given order, using Transaction::undo to produce the wire envelope.
    pub inverse: Vec<Operation>,
    pub caret: CaretHint,
}

impl Action {
    pub fn transactions(&self) -> impl Iterator<Item = &Transaction> {
        std::iter::once(&self.transaction)
            .chain(&self.follow_up)
            .filter(|transaction| !transaction.operations.is_empty())
    }

    pub fn into_transactions(self) -> impl Iterator<Item = Transaction> {
        std::iter::once(self.transaction)
            .chain(self.follow_up)
            .filter(|transaction| !transaction.operations.is_empty())
    }

    pub fn apply(&self, records: &mut RecordMap) -> Result<()> {
        records.apply_transactions(self.transactions())
    }

    fn finish(
        map: &RecordMap,
        transaction: Transaction,
        follow_up: Vec<Transaction>,
        caret: CaretHint,
    ) -> Result<Self> {
        // Reserve a separate undo identity so delayed undo cannot reuse IDs
        // spent by normal typing after the forward edit.
        let inverse = map.inverse_transactions(
            std::iter::once(&transaction).chain(&follow_up),
            &ClientId::new(),
        )?;
        Ok(Self {
            transaction,
            follow_up,
            inverse,
            caret,
        })
    }
}

fn build(
    map: &RecordMap,
    context: &EditContext,
    action: &str,
    ops: Vec<Operation>,
    edited: &[&str],
    caret: CaretHint,
) -> Result<Action> {
    Action::finish(
        map,
        transaction(context, action, ops, edited),
        Vec::new(),
        caret,
    )
}

fn transaction(
    context: &EditContext,
    action: &str,
    mut ops: Vec<Operation>,
    edited: &[&str],
) -> Transaction {
    let mut seen = rustc_hash::FxHashSet::default();
    ops.extend(
        edited
            .iter()
            .filter(|id| seen.insert(**id))
            .map(|id| Operation::touch(context.block(id), &context.user_id, context.time_ms)),
    );
    Transaction::new(&context.space_id, action, context.time_ms, ops)
}

fn block<'a>(map: &'a RecordMap, context: &EditContext, id: &'a str) -> Result<Block<'a>> {
    let block = map
        .block(id)
        .ok_or_else(|| ModelError::MissingRecord(context.block(id)))?;
    if block
        .space_id()
        .is_some_and(|space| space != context.space_id)
    {
        return Err(ModelError::Unavailable("cross-workspace edit"));
    }
    Ok(block)
}

fn editable_text(map: &RecordMap, block: Block<'_>) -> Result<CrdtText> {
    let mut text = block.crdt()?;
    if text.is_nested() {
        for (table, _, record) in map.iter() {
            if table == "block" {
                text.observe_property(&record.value["crdt_data"]["title"]);
            }
        }
    }
    text.require_editable()?;
    if text.has_unsupported_marks() {
        return Err(ModelError::Unavailable("unsupported text annotation"));
    }
    Ok(text)
}

fn parent<'a>(map: &'a RecordMap, context: &EditContext, child: Block<'a>) -> Result<Block<'a>> {
    if child.parent_table().is_some_and(|table| table != "block") {
        return Err(ModelError::Unavailable("block has no block parent"));
    }
    block(
        map,
        context,
        child
            .parent_id()
            .ok_or(ModelError::Unavailable("no parent"))?,
    )
}

fn create_block(
    context: &EditContext,
    id: &str,
    kind: &str,
    _text: &CrdtText,
    format: Option<Value>,
    _full_metadata: bool,
) -> Operation {
    let mut args = json!({
        "id": id, "type": kind, "space_id": context.space_id, "created_time": context.time_ms,
        "created_by_table": "notion_user", "created_by_id": context.user_id,
        "last_edited_time": context.time_ms,
    });
    if let Some(format) = format {
        args["format"] = format;
    }
    Operation::new(context.block(id), &[], "set", args)
}

fn set_parent(context: &EditContext, id: &str, parent_id: &str) -> Operation {
    Operation::update(
        context.block(id),
        json!({
            "parent_id": parent_id, "parent_table": "block", "alive": true,
        }),
    )
}

fn list(
    context: &EditContext,
    parent_id: &str,
    command: &str,
    id: &str,
    anchor: Option<&str>,
) -> Operation {
    let mut args = json!({ "id": id });
    if let Some(anchor) = anchor {
        args[if command == "listBefore" {
            "before"
        } else {
            "after"
        }] = json!(anchor);
    }
    Operation::new(context.block(parent_id), &["content"], command, args)
}

fn remove(context: &EditContext, id: &str, parent: &str) -> [Operation; 2] {
    [
        Operation::update(context.block(id), json!({ "alive": false })),
        list(context, parent, "listRemove", id, None),
    ]
}

fn is_list(kind: &str) -> bool {
    matches!(kind, "bulleted_list" | "numbered_list" | "to_do")
}
fn is_heading(kind: &str) -> bool {
    matches!(kind, "header" | "sub_header" | "sub_sub_header" | "header_4")
}
fn is_text(kind: &str) -> bool {
    is_list(kind)
        || is_heading(kind)
        || matches!(
            kind,
            "text" | "toggle" | "quote" | "callout" | "code" | "equation" | "page"
        )
}
