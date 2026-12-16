//! Columns fixture: a heading, a two-column layout (paragraph, list, to-do,
//! long wrapping paragraph, callout), a three-column layout with 0.5/0.25/0.25
//! ratios and a paragraph after. Run with --scene columns.
use crate::{state::AppState, tabs::Location};
use serde_json::{Value, json};

pub fn install(s: &mut AppState) {
    crate::scene::install_world(s);
    s.merge_records(&fixture());
    crate::flows::set_tab_location(s, Location::Page("columns-page".into()));
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn block(id: &str, kind: &str, parent: &str, title: &str, content: &[&str], format: Value) -> (String, Value) {
    let mut crdt = notion_model::CrdtText::empty();
    if !title.is_empty() {
        let _ = crdt.insert_text(&notion_model::ClientId::new(), 0, title);
    }
    (id.to_owned(), json!({"value": {
        "id": id, "type": kind, "version": 1, "alive": true, "space_id": "space-1",
        "parent_id": parent, "parent_table": "block",
        "properties": {"title": [[title]]}, "content": content, "format": format,
        "crdt_data": crdt.to_data(), "crdt_format_version": 1,
    }}))
}

pub fn fixture() -> Value {
    let blocks = [
        block("columns-page", "page", "space-1", "Columns", &[
            "col-h1", "col-list2", "col-list3", "col-after",
        ], json!({})),
        block("col-h1", "header", "columns-page", "Column layouts", &[], json!({})),
        block("col-list2", "column_list", "columns-page", "", &["col-c1", "col-c2"], json!({})),
        block("col-c1", "column", "col-list2", "", &["col-t1", "col-b1", "col-b2", "col-todo"], json!({"column_ratio": 0.5})),
        block("col-t1", "text", "col-c1", "Left column: a paragraph, a bulleted list and a to-do.", &[], json!({})),
        block("col-b1", "bulleted_list", "col-c1", "Bulleted item in the left column", &[], json!({})),
        block("col-b2", "bulleted_list", "col-c1", "A second bulleted item", &[], json!({})),
        block("col-todo", "to_do", "col-c1", "Review the column metrics", &[], json!({})),
        block("col-c2", "column", "col-list2", "", &["col-t2", "col-callout"], json!({"column_ratio": 0.5})),
        block("col-t2", "text", "col-c2", "Right column: a longer paragraph that wraps across several lines to show the column width, the top alignment and the 46 pt gap between the two columns, as in Notion.", &[], json!({})),
        block("col-callout", "callout", "col-c2", "", &["col-callout-a"], json!({"callout_version": 2, "block_color": "gray_background"})),
        block("col-callout-a", "text", "col-callout", "A callout inside the right column.", &[], json!({})),
        block("col-list3", "column_list", "columns-page", "", &["col-c3a", "col-c3b", "col-c3c"], json!({})),
        block("col-c3a", "column", "col-list3", "", &["col-t3a"], json!({"column_ratio": 0.5})),
        block("col-t3a", "text", "col-c3a", "Wide column (50%)", &[], json!({})),
        block("col-c3b", "column", "col-list3", "", &["col-t3b"], json!({"column_ratio": 0.25})),
        block("col-t3b", "text", "col-c3b", "Quarter column (25%)", &[], json!({})),
        block("col-c3c", "column", "col-list3", "", &["col-t3c"], json!({"column_ratio": 0.25})),
        block("col-t3c", "text", "col-c3c", "Quarter column (25%)", &[], json!({})),
        block("col-after", "text", "columns-page", "A paragraph after the columns.", &[], json!({})),
    ];
    let map: serde_json::Map<String, Value> = blocks.into_iter().collect();
    json!({"recordMap": {"block": map}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_layouts_stay_inside_the_text_column_and_respect_ratios() {
        let mut s = AppState::default();
        install(&mut s);
        let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1280.0, 1200.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        // Two equal columns inside Notion's 708 pt text column with a 46 pt gutter.
        let c1 = rect("column-col-c1");
        let c2 = rect("column-col-c2");
        assert!((c1[2] - 331.0).abs() < 1.0, "left column width {}", c1[2]);
        assert!((c2[2] - 331.0).abs() < 1.0, "right column width {}", c2[2]);
        assert!((c2[0] - (c1[0] + c1[2] + 46.0)).abs() < 1.0, "46 pt gutter between columns");
        assert!((c1[2] + 46.0 + c2[2] - 708.0).abs() < 1.0, "columns fill the text column, not more");
        // 0.5 / 0.25 / 0.25 shares of a three-column layout.
        let (a, b, c) = (rect("column-col-c3a"), rect("column-col-c3b"), rect("column-col-c3c"));
        assert!((a[2] - 308.0).abs() < 1.0, "half column {}", a[2]);
        assert!((b[2] - 154.0).abs() < 1.0, "quarter column {}", b[2]);
        assert!((c[2] - 154.0).abs() < 1.0, "quarter column {}", c[2]);
        assert!((a[2] + b[2] + c[2] + 92.0 - 708.0).abs() < 1.0, "three columns fill the text column");
    }
}
