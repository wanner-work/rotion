//! The effective text column width of a page: Notion's 708 pt text column, or
//! for a full-width page (`format.page_full_width == true`) the whole editor
//! viewport minus 96 pt padding on each side, with no maximum.

use notion_model::RecordMap;
use notion_ui::EditorMetrics as M;

/// Whether the page is laid out full width (`format.page_full_width == true`).
pub use notion_model::actions::page_is_full_width;

/// The text column width in points for a page laid out in an editor viewport
/// `viewport_width` points wide (the editor's own width, e.g. `Editor::viewport_width`).
///
/// Normal pages cap at `EditorMetrics::CONTENT_MAX_WIDTH` (708 pt). Full-width pages
/// use `viewport_width - 2 * EditorMetrics::SIDE_PADDING`, with no maximum. An unknown
/// viewport (`<= 0`, before the first layout pass) falls back to 708 pt.
pub fn page_content_width(records: &RecordMap, page_id: &str, viewport_width: f32) -> f32 {
    if viewport_width <= 0.0 || !viewport_width.is_finite() {
        return M::CONTENT_MAX_WIDTH;
    }
    let available = (viewport_width - M::SIDE_PADDING * 2.0).max(0.0);
    if page_is_full_width(records, page_id) {
        available
    } else {
        available.min(M::CONTENT_MAX_WIDTH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notion_model::{CrdtText, Pointer, Record};
    use serde_json::json;

    fn map(format: serde_json::Value) -> RecordMap {
        let mut map = RecordMap::new();
        map.insert(
            Pointer::block("page", "space"),
            Record::new(json!({
                "id": "page", "type": "page", "space_id": "space", "alive": true,
                "format": format, "crdt_data": CrdtText::empty().to_data(),
            }), None),
        );
        map
    }

    #[test]
    fn normal_pages_keep_the_708_pt_text_column() {
        let records = map(json!({}));
        assert_eq!(page_content_width(&records, "page", 1440.0), 708.0);
        assert_eq!(page_content_width(&records, "page", 1280.0), 708.0);
        assert_eq!(page_content_width(&records, "page", 900.0), 708.0);
        // Narrower than the column plus padding: the column shrinks to fit.
        assert_eq!(page_content_width(&records, "page", 700.0), 508.0);
        assert_eq!(page_content_width(&records, "page", 100.0), 0.0);
        // Explicit false and non-boolean values are normal width.
        assert_eq!(page_content_width(&map(json!({"page_full_width": false})), "page", 1440.0), 708.0);
        assert_eq!(page_content_width(&map(json!({"page_full_width": "yes"})), "page", 1440.0), 708.0);
        // Missing page falls back to normal width.
        assert_eq!(page_content_width(&records, "missing", 1440.0), 708.0);
    }

    #[test]
    fn full_width_pages_use_the_whole_viewport_minus_padding() {
        let records = map(json!({"page_full_width": true}));
        assert_eq!(page_content_width(&records, "page", 1440.0), 1248.0);
        assert_eq!(page_content_width(&records, "page", 1280.0), 1088.0);
        assert_eq!(page_content_width(&records, "page", 1000.0), 808.0);
        assert_eq!(page_content_width(&records, "page", 150.0), 0.0);
    }

    #[test]
    fn unknown_viewport_falls_back_to_normal_width() {
        for format in [json!({}), json!({"page_full_width": true})] {
            let records = map(format);
            assert_eq!(page_content_width(&records, "page", 0.0), 708.0);
            assert_eq!(page_content_width(&records, "page", f32::NAN), 708.0);
        }
    }
}
