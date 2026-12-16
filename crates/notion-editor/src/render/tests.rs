use super::*;
use notion_model::{Pointer, Record};
use serde_json::json;
fn record(value: serde_json::Value) -> Record {
    Record::new(value, None)
}
fn flat_text(segments: &[Segment]) -> String {
    segments.iter().map(|part| part.text.replace('\u{00a0}', " ")).collect()
}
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
fn inline_equations_render_readable_text_but_keep_model_offsets() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["eq"]}),
        json!({"id":"eq","type":"text","properties":{"title":[["⁍",[["e","E = mc^2"]]]]}}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    let rows = flatten(&records, "page", &FxHashSet::default());
    let row = rows.iter().find(|r| r.id == "eq").unwrap();
    assert_eq!(row.segments[0].text, "E = mc²");
    assert_eq!(row.source_lengths[0], "⁍".len());
    assert_eq!(model_to_display(row, 0), 0);
    assert_eq!(model_to_display(row, "⁍".len()), "E = mc²".len());
    assert_eq!(display_to_model(row, "E = mc²".len()), "⁍".len());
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
fn numbered_list_format_change_keeps_counting_and_switches_style() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["a","b","c","d","e","f"]}),
        json!({"id":"a","type":"numbered_list","format":{"list_format":"letters"}}),
        json!({"id":"b","type":"numbered_list"}),
        json!({"id":"c","type":"numbered_list"}),
        json!({"id":"d","type":"numbered_list","format":{"list_format":"roman"}}),
        json!({"id":"e","type":"numbered_list"}),
        json!({"id":"f","type":"numbered_list"}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    let rows = flatten(&records, "page", &FxHashSet::default());
    let items: Vec<_> = rows.iter().skip(1).collect();
    assert_eq!(items.iter().map(|r| r.number).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(items.iter().map(|r| r.number_style).collect::<Vec<_>>(), [1, 1, 1, 2, 2, 2]);
    assert_eq!(
        items.iter().map(|r| number_label(r.number, r.number_style)).collect::<Vec<_>>(),
        ["a.", "b.", "c.", "iv.", "v.", "vi."]
    );
}
#[test]
fn page_typography_reads_font_and_small_text() {
    let dflt = PageTypography::from_format(&json!({}));
    assert_eq!(dflt, PageTypography { font: PageFont::Sans, small: false });
    assert_eq!(dflt.style("text").size, 16.0);
    assert_eq!(dflt.style("page_title").size, 40.0);

    let serif = PageTypography::from_format(&json!({"page_font": "serif"}));
    assert_eq!(serif.font, PageFont::Serif);
    assert_eq!(serif.style("text").family, rune::Family::Named("Georgia".into()));
    assert_eq!(serif.style("page_title").family, rune::Family::Named("Georgia".into()));
    assert_eq!(serif.style("code").family, T::CODE.family, "code keeps its monospace face");

    let mono = PageTypography::from_format(&json!({"page_font": "mono"}));
    assert_eq!(mono.style("text").family, rune::Family::SystemMono);
    assert_eq!(mono.style("sub_header").family, rune::Family::SystemMono);

    let small = PageTypography::from_format(&json!({"page_small_text": true, "page_font": "serif"}));
    assert!(small.small);
    assert_eq!(small.style("text").size, 14.0);
    assert_eq!(small.style("text").line_height, 21.0);
    assert_eq!(small.style("page_title").size, 30.0);
    assert_eq!(small.style("header").size, 26.25);
    assert_eq!(small.style("text").family, rune::Family::Named("Georgia".into()));
}
#[test]
fn placeholders_are_only_for_editable_blocks() {
    assert_eq!(placeholder_for("page_title", false, true), "Untitled");
    assert_eq!(placeholder_for("callout", false, true), "Type something…");
    assert_eq!(placeholder_for("text", false, true), " ");
    assert_eq!(placeholder_for("text", true, true), "Press / to insert blocks");
    assert_eq!(placeholder_for("callout", true, false), " ");
    assert_eq!(placeholder_for("page_title", true, false), " ");
}
#[test]
fn labels_follow_notion_depth() {
    assert_eq!(number_label(1, 0), "1.");
    assert_eq!(number_label(27, 1), "aa.");
    assert_eq!(number_label(14, 2), "xiv.");
}

#[test]
fn flatten_columns_in_document_order_with_ratios() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["list","after"]}),
        json!({"id":"list","type":"column_list","content":["c1","c2"]}),
        json!({"id":"c1","type":"column","content":["a","b"],"format":{"column_ratio":0.5}}),
        json!({"id":"c2","type":"column","content":["c"],"format":{}}),
        json!({"id":"a","type":"text","properties":{"title":[["Left"]]}}),
        json!({"id":"b","type":"bulleted_list","properties":{"title":[["Bullet"]]}}),
        json!({"id":"c","type":"text","properties":{"title":[["Right"]]}}),
        json!({"id":"after","type":"text","properties":{"title":[["After"]]}}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    let rows = flatten(&records, "page", &FxHashSet::default());
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["page", "list", "c1", "a", "b", "c2", "c", "after"]
    );
    let row = |id: &str| rows.iter().find(|r| r.id == id).unwrap();
    assert!(row("list").container_end.is_some());
    assert!(!row("c1").in_column());
    assert!(row("a").in_column());
    assert!(row("c").in_column());
    assert!(!row("after").in_column());
    assert_eq!(row("c1").column_ratio, 0.5);
    assert_eq!(row("c2").column_ratio, 0.5, "missing ratio is an equal share");
    let expected = (708.0 - 46.0) * 0.5;
    assert!((row("a").available_width(708.0) - expected).abs() < 0.01);
    assert!((row("c").available_width(708.0) - expected).abs() < 0.01);
    assert_eq!(row("a").available_width(100.0), (100.0 - 46.0) * 0.5);
}

#[test]
fn link_and_alias_blocks_resolve_their_target_page_title_and_icon() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["link","alias"]}),
        json!({"id":"db","type":"collection_view_page","format":{"page_icon":"📋","collection_pointer":{"id":"coll"}}}),
        json!({"id":"coll","type":"collection","name":[["Aufgaben"]],"parent_id":"db"}),
        json!({"id":"link","type":"link_to_page","link_to_page":{"page_id":"db"}}),
        json!({"id":"alias","type":"alias","format":{"alias_pointer":{"table":"block","id":"db"}}}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        let pointer = if value["type"] == "collection" {
            Pointer::new("collection", id, None)
        } else {
            Pointer::block(id, "space")
        };
        records.insert(pointer, record(value));
    }
    let rows = flatten(&records, "page", &FxHashSet::default());
    let link = rows.iter().find(|row| row.id == "link").unwrap();
    let alias = rows.iter().find(|row| row.id == "alias").unwrap();
    for row in [link, alias] {
        assert_eq!(row.page_target.as_deref(), Some("db"));
        assert_eq!(row.icon.as_deref(), Some("📋"));
        assert_eq!(flat_text(&row.segments), "Aufgaben");
    }
}

#[test]
fn breadcrumb_block_renders_ancestor_chain_with_icons() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"root","type":"page","parent_table":"team","parent_id":"team","properties":{"title":[["Willkommen"]]}}),
        json!({"id":"lab","type":"page","parent_table":"block","parent_id":"root","format":{"page_icon":"🧪"},"properties":{"title":[["Feature-Labor"]]},"content":["row"]}),
        json!({"id":"text","type":"page","parent_table":"block","parent_id":"lab","properties":{"title":[["Aa Text & Formatierung"]]},"content":["crumb"]}),
        json!({"id":"crumb","type":"breadcrumb","parent_table":"block","parent_id":"text"}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(id, "space"), record(value));
    }
    let rows = flatten(&records, "text", &FxHashSet::default());
    let crumb = rows.iter().find(|row| row.id == "crumb").unwrap();
    assert_eq!(
        crumb.crumbs.iter().map(|crumb| crumb.title.as_str()).collect::<Vec<_>>(),
        ["Willkommen", "Feature-Labor", "Aa Text & Formatierung"]
    );
    assert_eq!(crumb.crumbs[1].icon.as_deref(), Some("🧪"));
}

#[test]
fn mentions_render_icons_underlines_dates_people_and_spacing() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"page","type":"page","content":["m","mentions"]}),
        json!({"id":"willkommen","type":"page","format":{"page_icon":"🏔️"},"properties":{"title":[["Willkommen bei Alpenglow"]]}}),
        json!({"id":"aufgaben","type":"collection_view_page","format":{"page_icon":"📋","collection_pointer":{"id":"coll"}}}),
        json!({"id":"coll","type":"collection","name":[["Aufgaben"]],"parent_id":"aufgaben"}),
        json!({"id":"alex","type":"notion_user","name":"Jonas Wanner"}),
        json!({"id":"m","type":"text","properties":{"title":[
            ["‣", [["p","willkommen"]]],
            [","],
            ["‣", [["p","aufgaben"]]],
            [" – "],
            ["‣", [["u","alex"]]],
            [" "],
            ["‣", [["d",{"start_date":"2027-01-07","start_time":"09:30"}]]]
        ]}}),
        json!({"id":"mentions","type":"text","properties":{"title":[
            ["‣", [["p","willkommen"]]],
            [","],
            ["‣", [["p","willkommen"]]]
        ]}}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        if value["type"] == "notion_user" {
            records.insert(Pointer::new("notion_user", id, None), record(value));
        } else if value["type"] == "collection" {
            records.insert(Pointer::new("collection", id, None), record(value));
        } else {
            records.insert(Pointer::block(id, "space"), record(value));
        }
    }
    let rows = flatten(&records, "page", &FxHashSet::default());
    let row = rows.iter().find(|row| row.id == "m").unwrap();
    assert_eq!(
        flat_text(&row.segments),
        "🏔️ Willkommen bei Alpenglow, 📋 Aufgaben – @Jonas Wanner @January 7, 2027 9:30 AM"
    );
    let mentions = rows.iter().find(|row| row.id == "mentions").unwrap();
    assert_eq!(
        flat_text(&mentions.segments),
        "🏔️ Willkommen bei Alpenglow, 🏔️ Willkommen bei Alpenglow"
    );
    // Page mentions are underlined; people and dates are dimmed without a chip background.
    let (_, spans, _) = text_data(&row.segments, " ", Pal::new(true));
    let page_span = spans.iter().find(|span| {
        String::from_utf8_lossy(&content_bytes(&row.segments)).get(span.start as usize..span.end as usize).is_some_and(|s| s.starts_with("🏔️"))
    }).unwrap();
    assert!(page_span.underline.is_some());
    assert!(page_span.bg.is_none());
    let user_span = spans.iter().find(|span| {
        span.underline.is_none() && span.color.is_some()
    }).unwrap();
    assert!(user_span.bg.is_none());
}

fn content_bytes(segments: &[Segment]) -> Vec<u8> {
    segments.iter().flat_map(|part| part.text.bytes()).collect()
}

#[test]
fn inline_code_and_highlight_marks_combine_regardless_of_order() {
    let p = Pal::new(true);
    let marks = vec![
        Mark::Color("red_background".into()),
        Mark::Strikethrough,
        Mark::Code,
        Mark::Bold,
        Mark::Italic,
    ];
    let parts = vec![Segment { text: "alles".into(), marks }];
    let (_, spans, _) = text_data(&parts, "", p);
    assert_eq!(spans.len(), 1);
    assert!(spans[0].mono);
    assert_eq!(spans[0].weight, Some(600.0));
    assert!(spans[0].italic);
    assert_eq!(spans[0].bg, Some(p.notion_color("red_background")));
    assert_eq!(spans[0].color, Some(p.inline_code_text));

    let plain_code = vec![Segment { text: "x".into(), marks: vec![Mark::Code] }];
    let (_, spans, _) = text_data(&plain_code, "", p);
    assert!(spans[0].mono);
    assert_eq!(spans[0].color, Some(p.inline_code_text));
    assert_eq!(spans[0].bg, Some(p.inline_code_bg));

    let teal = vec![Segment { text: "y".into(), marks: vec![Mark::Color("teal_background".into())] }];
    let (_, spans, _) = text_data(&teal, "", p);
    assert_eq!(spans[0].bg, Some(p.notion_color("teal_background")));

    let explicit = vec![Segment {
        text: "z".into(),
        marks: vec![Mark::Code, Mark::Color("blue".into())],
    }];
    let (_, spans, _) = text_data(&explicit, "", p);
    assert_eq!(spans[0].color, Some(p.notion_color("blue")));
    assert_eq!(spans[0].bg, Some(p.inline_code_bg));
}

#[test]
fn code_rows_read_caption_and_code_wrap_format() {
    let mut records = RecordMap::new();
    let value = json!({
        "id": "code",
        "type": "code",
        "properties": {
            "title": [["let x = 1;"]],
            "language": [["Rust"]],
            "caption": [["Mit ", ["b"]], ["Beschriftung"]]
        },
        "format": { "code_wrap": true }
    });
    records.insert(Pointer::block("code", "space"), Record::new(value, None));
    let row = row_data(records.block("code").unwrap(), &records, 0, 0, true);
    assert_eq!(row.language, "Rust");
    assert!(row.code_wrap);
    assert_eq!(row.caption, "Mit Beschriftung");

    let mut records = RecordMap::new();
    let value = json!({
        "id": "code",
        "type": "code",
        "properties": { "title": [["x"]], "language": [["SQL"]] },
        "format": {}
    });
    records.insert(Pointer::block("code", "space"), Record::new(value, None));
    let row = row_data(records.block("code").unwrap(), &records, 0, 0, true);
    assert!(!row.code_wrap);
    assert!(row.caption.is_empty());
}

#[test]
fn code_rows_keep_preview_format_and_caption() {
    let mut records = RecordMap::new();
    for value in [
        json!({"id":"diagram","type":"code","properties":{"title":[["graph TD\nA --> B"]],"language":[["Mermaid"]],"caption":[["Systemübersicht"]]},"format":{"code_preview_format":"split"}}),
        json!({"id":"plain","type":"code","properties":{"title":[["fn main() {}"]],"language":[["Rust"]]}}),
    ] {
        let id = value["id"].as_str().unwrap().to_owned();
        records.insert(Pointer::block(id, "space"), Record::new(value, None));
    }
    let diagram = row_data(records.block("diagram").unwrap(), &records, 0, 0, true);
    assert_eq!(diagram.language, "Mermaid");
    assert_eq!(diagram.code_preview_format, "split");
    assert_eq!(diagram.caption, "Systemübersicht");
    let plain = row_data(records.block("plain").unwrap(), &records, 0, 0, true);
    assert_eq!(plain.code_preview_format, "preview");
    assert!(plain.caption.is_empty());
}
