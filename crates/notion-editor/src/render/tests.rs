use super::*;
use notion_model::{Pointer, Record};
use serde_json::json;
fn map() -> RecordMap {
    let mut map = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["one","two","toggle","last"]}),
        json!({"id":"one","type":"numbered_list","properties":{"title":[["First"]]}}),
        json!({"id":"two","type":"numbered_list","properties":{"title":[["Second"]]}}),
        json!({"id":"toggle","type":"toggle","content":["nested"]}),
        json!({"id":"nested","type":"numbered_list","content":["page"]}),
        json!({"id":"last","type":"numbered_list"}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        map.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    map
}
#[test]
fn flatten_respects_toggle_and_cycles_and_numbering() {
    let records = map();
    let closed = flatten(&records, "page", &FxHashSet::default());
    assert_eq!(
        closed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["page", "one", "two", "toggle", "last"]
    );
    assert_eq!(
        closed.iter().map(|r| r.number).collect::<Vec<_>>(),
        [0, 1, 2, 0, 1]
    );
    let open = flatten(
        &records,
        "page",
        &FxHashSet::from_iter(["toggle".to_owned()]),
    );
    assert_eq!(
        open.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["page", "one", "two", "toggle", "nested", "last"]
    );
    assert_eq!(open[4].depth, 1);
}
#[test]
fn number_style_follows_numbered_nesting_and_list_format() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["toggle","outer","abc"]}),
        json!({"id":"toggle","type":"toggle","content":["in_toggle"]}),
        json!({"id":"in_toggle","type":"numbered_list"}),
        json!({"id":"outer","type":"numbered_list","content":["inner"]}),
        json!({"id":"inner","type":"numbered_list","content":["innermost"]}),
        json!({"id":"innermost","type":"numbered_list"}),
        json!({"id":"abc","type":"text","content":["letters","letters2"]}),
        json!({"id":"letters","type":"numbered_list","format":{"list_format":"letters"}}),
        json!({"id":"letters2","type":"numbered_list"}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    let rows = flatten(&records, "page", &FxHashSet::from_iter(["toggle".to_owned()]));
    let style = |id: &str| rows.iter().find(|r| r.id == id).unwrap().number_style;
    // Inside a toggle (or under a paragraph) a numbered list still starts with numbers.
    assert_eq!(style("in_toggle"), 0);
    assert_eq!((style("outer"), style("inner"), style("innermost")), (0, 1, 2));
    // Bullets: a list inside a toggle is top level; only nested bullets change.
    let mut bullets = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["toggle"]}),
        json!({"id":"toggle","type":"toggle","content":["b1"]}),
        json!({"id":"b1","type":"bulleted_list","content":["b2"]}),
        json!({"id":"b2","type":"bulleted_list","content":["b3"]}),
        json!({"id":"b3","type":"bulleted_list"}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        bullets.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    let open = FxHashSet::from_iter(["toggle".to_owned()]);
    let bullet_rows = flatten(&bullets, "page", &open);
    assert_eq!(bullet_rows.iter().skip(2).map(|r| r.bullet_style).collect::<Vec<_>>(), [0, 1, 2]);
    // An explicit list format on the first item applies to the whole list.
    assert_eq!((style("letters"), style("letters2")), (1, 1));
}
#[test]
fn labels_follow_notion_depth() {
    assert_eq!(number_label(1, 0), "1.");
    assert_eq!(number_label(27, 1), "aa.");
    assert_eq!(number_label(14, 2), "xiv.");
}
