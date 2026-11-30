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
fn labels_follow_notion_depth() {
    assert_eq!(number_label(1, 0), "1.");
    assert_eq!(number_label(27, 1), "aa.");
    assert_eq!(number_label(14, 2), "xiv.");
}
