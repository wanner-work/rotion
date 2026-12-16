//! Page layout settings: full width and the floating table of contents
//! (`format.page_full_width`, `format.page_floating_table_of_contents`). The page
//! menu's switches write them as Notion web does: one update of the page's `format`,
//! userAction `actionRegistry.createToggleAction`.

use super::*;

/// The userAction Notion sends for the page menu's layout toggles.
pub const TOGGLE_ACTION: &str = "actionRegistry.createToggleAction";

/// Whether the page is laid out full width (`format.page_full_width == true`).
pub fn page_is_full_width(map: &RecordMap, page_id: &str) -> bool {
    map.block(page_id)
        .is_some_and(|page| page.format()["page_full_width"].as_bool() == Some(true))
}

/// Whether the floating table of contents is shown on the page. A page without
/// `format.page_floating_table_of_contents` shows it (Notion's default `minimal`).
pub fn page_floating_toc(map: &RecordMap, page_id: &str) -> bool {
    map.block(page_id)
        .and_then(|page| page.format()["page_floating_table_of_contents"]["state"].as_str())
        .is_none_or(|state| state != "off")
}

/// Sets `format.page_full_width`. Undoable (the inverse restores the old value).
pub fn set_page_full_width(
    map: &RecordMap,
    context: &EditContext,
    page_id: &str,
    full_width: bool,
) -> Result<Action> {
    let page = block(map, context, page_id)?;
    if !page.alive() {
        return Err(ModelError::Unavailable("page is deleted"));
    }
    if page_is_full_width(map, page_id) == full_width {
        return Err(ModelError::Unavailable(if full_width {
            "page is already full width"
        } else {
            "page is not full width"
        }));
    }
    let update = Operation::new(
        context.block(page_id),
        &["format"],
        "update",
        json!({ "page_full_width": full_width }),
    );
    build(map, context, TOGGLE_ACTION, vec![update], &[page_id], CaretHint::Keep)
}

/// Shows (`state: "minimal"`) or hides (`state: "off"`) the floating table of
/// contents. A missing key counts as shown. Undoable.
pub fn set_page_floating_toc(
    map: &RecordMap,
    context: &EditContext,
    page_id: &str,
    shown: bool,
) -> Result<Action> {
    let page = block(map, context, page_id)?;
    if !page.alive() {
        return Err(ModelError::Unavailable("page is deleted"));
    }
    if page_floating_toc(map, page_id) == shown {
        return Err(ModelError::Unavailable(if shown {
            "table of contents is already shown"
        } else {
            "table of contents is already hidden"
        }));
    }
    let state = if shown { "minimal" } else { "off" };
    let update = Operation::new(
        context.block(page_id),
        &["format"],
        "update",
        json!({ "page_floating_table_of_contents": { "state": state } }),
    );
    build(map, context, TOGGLE_ACTION, vec![update], &[page_id], CaretHint::Keep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CrdtText, Record};

    fn context() -> EditContext {
        EditContext::new("space", "user", ClientId::new(), 42)
    }

    fn page_map() -> RecordMap {
        let mut map = RecordMap::new();
        map.insert(
            Pointer::block("page", "space"),
            Record::new(json!({
                "id": "page", "type": "page", "space_id": "space", "alive": true,
                "format": {}, "crdt_data": CrdtText::empty().to_data(),
            }), None),
        );
        map
    }

    #[test]
    fn full_width_toggle_is_one_format_update_and_undoable() {
        let mut map = page_map();
        assert!(!page_is_full_width(&map, "page"), "missing key is normal width");
        let on = set_page_full_width(&map, &context(), "page", true).unwrap();
        assert_eq!(on.transaction.debug.user_action, TOGGLE_ACTION);
        assert_eq!(on.transaction.operations.len(), 2, "format update + last-edited touch");
        let update = &on.transaction.operations[0];
        assert_eq!((update.command.as_str(), update.path.as_slice()), ("update", &["format".to_owned()][..]));
        assert_eq!(update.args, json!({ "page_full_width": true }));
        on.apply(&mut map).unwrap();
        assert!(page_is_full_width(&map, "page"));
        assert!(set_page_full_width(&map, &context(), "page", true).is_err(), "unchanged width is a no-op");

        let off = set_page_full_width(&map, &context(), "page", false).unwrap();
        assert_eq!(off.transaction.operations[0].args, json!({ "page_full_width": false }));
        off.apply(&mut map).unwrap();
        assert!(!page_is_full_width(&map, "page"));

        map.apply_with_inverse(&off.inverse, &ClientId::new()).unwrap();
        assert!(page_is_full_width(&map, "page"), "undo restores full width");
    }

    #[test]
    fn floating_toc_toggle_writes_minimal_and_off() {
        let mut map = page_map();
        assert!(page_floating_toc(&map, "page"), "missing key counts as shown");
        assert!(set_page_floating_toc(&map, &context(), "page", true).is_err(), "already shown");

        let off = set_page_floating_toc(&map, &context(), "page", false).unwrap();
        assert_eq!(off.transaction.debug.user_action, TOGGLE_ACTION);
        let update = &off.transaction.operations[0];
        assert_eq!((update.command.as_str(), update.path.as_slice()), ("update", &["format".to_owned()][..]));
        assert_eq!(update.args, json!({ "page_floating_table_of_contents": { "state": "off" } }));
        off.apply(&mut map).unwrap();
        assert!(!page_floating_toc(&map, "page"));
        assert!(set_page_floating_toc(&map, &context(), "page", false).is_err(), "already hidden");

        let on = set_page_floating_toc(&map, &context(), "page", true).unwrap();
        assert_eq!(on.transaction.operations[0].args, json!({ "page_floating_table_of_contents": { "state": "minimal" } }));
        on.apply(&mut map).unwrap();
        assert!(page_floating_toc(&map, "page"));

        map.apply_with_inverse(&on.inverse, &ClientId::new()).unwrap();
        assert!(!page_floating_toc(&map, "page"), "undo restores off");
    }

    #[test]
    fn missing_or_deleted_pages_are_rejected() {
        let map = page_map();
        assert!(set_page_full_width(&map, &context(), "missing", true).is_err());
        assert!(set_page_floating_toc(&map, &context(), "missing", false).is_err());
        let mut map = page_map();
        map.apply_operations(&[Operation::update(Pointer::block("page", "space"), json!({ "alive": false }))]).unwrap();
        assert!(set_page_full_width(&map, &context(), "page", true).is_err());
        assert!(set_page_floating_toc(&map, &context(), "page", false).is_err());
    }
}
