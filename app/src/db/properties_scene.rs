//! Property Lab fixture: same eleven non-title types as capture L6.
use crate::{state::AppState, tabs::Location};
use serde_json::{Value, json};

pub fn install(s: &mut AppState) {
    crate::scene::install_world(s);
    let _ = super::properties::TIMEZONE.set(chrono_tz::Europe::Zurich);
    s.merge_records(&fixture());
    crate::flows::set_tab_location(s, Location::Page("property-page".into()));
    s.flattened = crate::page_host::flattened_blocks(s);
}

pub fn expanded(s: &mut AppState) {
    install(s);
    s.expanded_page_properties.insert("property-page".into());
}

pub fn fixture() -> Value {
    json!({"recordMap": {
        "collection": {"property-lab": {"value": {
            "id":"property-lab", "space_id":"space-1", "version":1,
            "schema": {
                "title":{"name":"Name","type":"title"},
                "notes":{"name":"Notes","type":"text"},
                "amount":{"name":"Amount","type":"number"},
                "choice":{"name":"Choice","type":"select", "options":[{"id":"blue", "value":"Blue option", "color":"brown"}]},
                "tags":{"name":"Tags","type":"multi_select", "options":[{"id":"work", "value":"Work", "color":"blue"},{"id":"home", "value":"Home", "color":"purple"}]},
                "progress":{"name":"Progress","type":"status", "defaultOption":"Not started", "options":[{"id":"todo", "value":"Not started", "color":"default"}]},
                "when":{"name":"When","type":"date"},
                "assignee":{"name":"Assignee","type":"person"},
                "done":{"name":"Done","type":"checkbox"},
                "website":{"name":"Website","type":"url"},
                "created":{"name":"Created","type":"created_time"},
                "computed":{"name":"Computed","type":"formula"}
            },
            "format":{"property_visibility":[
                {"property":"amount","visibility":"hide_if_empty"},
                {"property":"assignee","visibility":"show"},
                {"property":"choice","visibility":"show"},
                {"property":"computed","visibility":"show"},
                {"property":"created","visibility":"show"},
                {"property":"done","visibility":"show"},
                {"property":"notes","visibility":"hide_if_empty"},
                {"property":"progress","visibility":"show"},
                {"property":"tags","visibility":"show"},
                {"property":"website","visibility":"hide"},
                {"property":"when","visibility":"show"}
            ]}
        }}},
        "block": {
            "property-page":{"value":{
                "id":"property-page","type":"page","version":1,"alive":true,
                "space_id":"space-1","parent_id":"property-lab","parent_table":"collection",
                "created_time":1796194620000i64,"last_edited_time":1796194620000i64,
                "created_by_id":"property-user","last_edited_by_id":"property-user",
                "properties":{"title":[["L6 All Properties"]],"notes":[["A sample text"]],"choice":[["Blue option"]],
                    "when":[["‣",[["d",{"type":"date","start_date":"2026-11-26"}]]]]},
                "content":["property-body"]
            }},
            "property-body":{"value":{
                "id":"property-body","type":"text","version":1,"alive":true,"space_id":"space-1",
                "parent_id":"property-page","parent_table":"block",
                "properties":{"title":[["Read-only database properties appear above the page content."]]}
            }}
        },
        "notion_user":{"property-user":{"value":{"id":"property-user","version":1,"name":"Alex Example"}}}
    }})
}
