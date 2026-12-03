//! Favorites: `space_view.bookmarked_pages`, as Notion web writes them
//! (captured 2026-12: `TopbarFavoriteButton.handleBookmarkClick` /
//! `handleUnbookmarkClick`, saveTransactionsFanout, one list op, no touch).
//! Adding prepends (`listBefore` without an anchor), removing is `listRemove`.

use super::*;

/// The userAction Notion sends for a favorite toggle.
pub const BOOKMARK_ACTION: &str = "TopbarFavoriteButton.handleBookmarkClick";
pub const UNBOOKMARK_ACTION: &str = "TopbarFavoriteButton.handleUnbookmarkClick";

/// Whether `page_id` is in the space view's favorites.
pub fn is_favorite(map: &RecordMap, space_view_id: &str, page_id: &str) -> bool {
    map.space_view(space_view_id).is_some_and(|view| view.bookmarked_pages().any(|id| id == page_id))
}

/// Adds `page_id` to (or removes it from) the favorites of `space_view_id`.
/// The action's inverse restores the previous list position.
pub fn set_favorite(
    map: &RecordMap,
    context: &EditContext,
    space_view_id: &str,
    page_id: &str,
    favorite: bool,
) -> Result<Action> {
    let view = Pointer::new("space_view", space_view_id, Some(context.space_id.clone()));
    if map.space_view(space_view_id).is_none() {
        return Err(ModelError::MissingRecord(view));
    }
    if is_favorite(map, space_view_id, page_id) == favorite {
        return Err(ModelError::Unavailable(if favorite { "already a favorite" } else { "not a favorite" }));
    }
    let (command, action) = if favorite { ("listBefore", BOOKMARK_ACTION) } else { ("listRemove", UNBOOKMARK_ACTION) };
    let op = Operation::new(view, &["bookmarked_pages"], command, json!({ "id": page_id }));
    build(map, context, action, vec![op], &[], CaretHint::Keep)
}