//! Editor block fixture: toggle headings H1–H4, callouts (default, tinted,
//! text-coloured, legacy), a synced original and a reference to another page's
//! original, and typed arrows. Run with --scene blocks.
use crate::{state::AppState, tabs::Location};
use serde_json::{Value, json};

pub fn install(s: &mut AppState) {
    crate::scene::install_world(s);
    s.merge_records(&fixture());
    crate::flows::set_tab_location(s, Location::Page("blocks-page".into()));
    s.set_toggle("bl-th1", true);
    s.flattened = crate::page_host::flattened_blocks(s);
}

fn block(id: &str, kind: &str, parent: &str, title: &str, content: &[&str], format: Value) -> (String, Value) {
    // Real CRDT text so the scene is editable (clicks place a caret, typing works).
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
        block("blocks-page", "page", "space-1", "Editor blocks", &[
            "bl-th1", "bl-th2", "bl-th3", "bl-th4",
            "bl-c1", "bl-c2", "bl-c3", "bl-c4",
            "bl-sync", "bl-ref", "bl-arrows",
        ], json!({"page_icon": "🧱"})),
        block("bl-th1", "header", "blocks-page", "Toggle heading 1", &["bl-th1-a"], json!({"toggleable": true})),
        block("bl-th1-a", "text", "bl-th1", "Content inside an open toggle heading.", &[], json!({})),
        block("bl-th2", "sub_header", "blocks-page", "Toggle heading 2", &["bl-hidden"], json!({"toggleable": true})),
        block("bl-hidden", "text", "bl-th2", "Hidden", &[], json!({})),
        block("bl-th3", "sub_sub_header", "blocks-page", "Toggle heading 3", &[], json!({"toggleable": true})),
        block("bl-th4", "header_4", "blocks-page", "Toggle heading 4", &[], json!({"toggleable": true})),
        block("bl-c1", "callout", "blocks-page", "", &["bl-c1-a"], json!({"callout_version": 2, "page_icon": "💡", "block_color": "gray_background"})),
        block("bl-c1-a", "text", "bl-c1", "Default callout: Notion's light gray, 10 px radius.", &[], json!({})),
        block("bl-c2", "callout", "blocks-page", "", &["bl-c2-a", "bl-c2-b"], json!({"callout_version": 2, "page_icon": "📌", "block_color": "blue_background"})),
        block("bl-c2-a", "text", "bl-c2", "Blue background callout with two blocks.", &[], json!({})),
        block("bl-c2-b", "bulleted_list", "bl-c2", "Children keep their own layout", &[], json!({})),
        block("bl-c3", "callout", "blocks-page", "", &["bl-c3-a"], json!({"callout_version": 2, "page_icon": "⚠️", "block_color": "red"})),
        block("bl-c3-a", "text", "bl-c3", "Text-coloured callout: transparent with a border.", &[], json!({})),
        block("bl-c4", "callout", "blocks-page", "Legacy callout with its text on the block itself.", &[], json!({"page_icon": "🗒️", "block_color": "yellow_background"})),
        block("bl-sync", "transclusion_container", "blocks-page", "", &["bl-sync-a", "bl-sync-b", "bl-sync-t"], json!({})),
        block("bl-sync-t", "sub_header", "bl-sync", "Toggle heading inside a synced block", &["bl-sync-t-a"], json!({"toggleable": true})),
        block("bl-sync-t-a", "text", "bl-sync-t", "Hidden content of the synced toggle.", &[], json!({})),
        block("bl-sync-a", "text", "bl-sync", "Synced original: edits show up on every page.", &[], json!({})),
        block("bl-sync-b", "to_do", "bl-sync", "Second synced block", &[], json!({})),
        block("bl-ref", "transclusion_reference", "blocks-page", "", &[], json!({"transclusion_reference_pointer": {"table": "block", "id": "other-sync", "spaceId": "space-1"}})),
        block("other-page", "page", "space-1", "Other page", &["other-sync"], json!({})),
        block("other-sync", "transclusion_container", "other-page", "", &["other-sync-a", "other-sync-t"], json!({})),
        block("other-sync-t", "toggle", "other-sync", "Toggle in the referenced original", &["other-sync-t-a"], json!({})),
        block("other-sync-t-a", "text", "other-sync-t", "Child of the referenced toggle.", &[], json!({})),
        block("other-sync-a", "text", "other-sync", "Content synced from Other page.", &[], json!({})),
        block("bl-arrows", "text", "blocks-page", "Arrows: a ← b → c ⇒ d ↔ e — f…", &[], json!({})),
    ];
    let map: serde_json::Map<String, Value> = blocks.into_iter().collect();
    json!({"recordMap": {"block": map}})
}
