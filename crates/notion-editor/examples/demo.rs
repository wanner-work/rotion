//! Offline renderer demo. Run with `--snap image.png` for a headless screenshot.
use notion_editor::{Editor, EditorEffect, EditorEnv, EditorEnvOwned, EditorMut};
use notion_model::{ClientId, CrdtText, EditContext, Pointer, Record, RecordMap};
use notion_ui::Pal;
use rune::{AppSpec, Cx, El};
use rustc_hash::FxHashSet;
use serde_json::json;

struct State {
    editor: Editor,
    records: RecordMap,
    env: EditorEnvOwned,
}
fn editable(mut value: serde_json::Value) -> Record {
    let title = value["properties"]["title"][0][0]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let mut crdt = CrdtText::empty();
    if !title.is_empty() {
        crdt.insert_text(&ClientId::new(), 0, &title).unwrap();
    }
    value["crdt_data"] = crdt.to_data();
    value["crdt_format_version"] = json!(1);
    Record::new(value, None)
}
fn init() -> State {
    let mut records = RecordMap::new();
    let items = [
        ("h1", "header", "Welcome to Rotion"),
        (
            "p",
            "text",
            "A native, offline view of your Notion pages. Rich text, lists and nested blocks appear here.",
        ),
        ("h2", "sub_header", "Your workspace"),
        ("bullet", "bulleted_list", "A bulleted list item"),
        ("num", "numbered_list", "A numbered list item"),
        ("todo", "to_do", "A task to complete"),
        ("toggle", "toggle", "Click to expand"),
        ("quote", "quote", "Make something wonderful."),
        ("callout", "callout", "This is a callout block."),
        (
            "code",
            "code",
            "fn main() {\n    println!(\"Hello, Notion!\");\n}",
        ),
        ("div", "divider", ""),
        ("bookmark", "bookmark", "Notion"),
        ("project", "page", "Project Roadmap"),
    ];
    let ids: Vec<&str> = items.iter().map(|i| i.0).collect();
    let page = json!({"id":"page", "type":"page", "alive":true, "space_id":"space", "properties":{"title":[["Rotion Lab"]]}, "format":{"page_icon":"📝"}, "content":ids});
    records.insert(Pointer::block("page", "space"), editable(page));
    for (id, kind, title) in items {
        let value = json!({"id": id, "type": kind, "alive":true, "space_id":"space", "parent_id":"page", "parent_table":"block", "properties":{"title":[[title]], "source":[["https://www.notion.com"]]}, "content": if id == "toggle" { vec!["child"] } else { vec![] }});
        records.insert(Pointer::block(id, "space"), editable(value));
    }
    records.insert(Pointer::block("child", "space"), editable(json!({"id":"child","type":"text","space_id":"space","parent_id":"toggle","alive":true,"properties":{"title":[["A nested block"]]}})));
    State {
        editor: Editor::new("page"),
        records,
        env: EditorEnvOwned {
            ctx: EditContext::new("space", "user", ClientId::new(), 0),
            toggles_open: FxHashSet::default(),
            read_only: false,
        },
    }
}
fn lens(s: &mut State) -> EditorMut<'_> {
    EditorMut {
        editor: &mut s.editor,
        records: &mut s.records,
        env: s.env.clone(),
    }
}
fn large_scene(s: &mut State) {
    let ids: Vec<String> = (0..2000).map(|i| format!("large-{i}")).collect();
    let mut records = RecordMap::new();
    records.insert(Pointer::block("page", "space"), editable(json!({"id":"page","type":"page","space_id":"space","alive":true,"properties":{"title":[["Large page"]]},"content":ids})));
    for i in 0..2000 {
        let id = format!("large-{i}");
        records.insert(Pointer::block(&id, "space"), editable(json!({"id":id,"type":"text","space_id":"space","parent_id":"page","parent_table":"block","alive":true,"properties":{"title":[[format!("Block {i}: a short editable paragraph.")]]}})));
    }
    s.records = records;
    s.editor = Editor::new("page");
}
fn table_scene(s: &mut State) {
    let mut records = RecordMap::new();
    records.insert(Pointer::block("page", "space"), editable(json!({"id":"page","type":"page","space_id":"space","alive":true,"properties":{"title":[["Project planning"]]},"content":["intro","table"]})));
    records.insert(Pointer::block("intro", "space"), editable(json!({"id":"intro","type":"text","space_id":"space","parent_id":"page","alive":true,"properties":{"title":[["Simple table preview"]]}})));
    records.insert(Pointer::block("table", "space"), Record::new(json!({"id":"table","type":"table","space_id":"space","parent_id":"page","alive":true,"content":["row-1","row-2","row-3"],"format":{"table_block_column_order":["name","stat","ownr"],"table_block_column_format":{"name":{"width":230},"stat":{"width":200},"ownr":{"width":220}},"table_block_column_header":true}}), None));
    for (id, name, status, owner) in [
        ("row-1", "Project", "Status", "Owner"),
        ("row-2", "Website refresh", "In progress", "Alex"),
        ("row-3", "Launch plan", "Ready", "Sam"),
    ] {
        records.insert(Pointer::block(id, "space"), Record::new(json!({"id":id,"type":"table_row","space_id":"space","parent_id":"table","alive":true,"properties":{"name":[[name]],"stat":[[status]],"ownr":[[owner]]}}), None));
    }
    s.records = records;
    s.editor = Editor::new("page");
}
fn page_links_scene(s: &mut State) {
    let mut records = RecordMap::new();
    records.insert(Pointer::block("page", "space"), editable(json!({"id":"page","type":"page","space_id":"space","alive":true,"properties":{"title":[["Linked pages"]]},"content":["child-page","link-block"]})));
    records.insert(Pointer::block("child-page", "space"), editable(json!({"id":"child-page","type":"page","space_id":"space","parent_id":"page","parent_table":"block","alive":true,"properties":{"title":[["Project Roadmap"]]}})));
    records.insert(Pointer::block("link-block", "space"), editable(json!({"id":"link-block","type":"link_to_page","space_id":"space","parent_id":"page","parent_table":"block","alive":true,"link_to_page":{"page_id":"target-page"}})));
    records.insert(Pointer::block("target-page", "space"), editable(json!({"id":"target-page","type":"page","space_id":"space","alive":true,"properties":{"title":[["Team Handbook"]]}})));
    s.records = records; s.editor = Editor::new("page");
}
fn table_no_header_scene(s: &mut State) {
    table_scene(s);
    if let Some(mut record) = s.records.record(&Pointer::block("table", "space")).cloned() {
        record.value["format"]["table_block_column_header"] = json!(false);
        s.records.insert(Pointer::block("table", "space"), record);
    }
}
fn table_wide_scene(s: &mut State) {
    table_scene(s);
    if let Some(mut record) = s.records.record(&Pointer::block("table", "space")).cloned() {
        record.value["format"]["table_block_column_format"] = json!({"name":{"width":420},"stat":{"width":380},"ownr":{"width":360}});
        s.records.insert(Pointer::block("table", "space"), record);
    }
}
fn table_mixed_scene(s: &mut State) {
    let mut records = RecordMap::new();
    records.insert(Pointer::block("page", "space"), editable(json!({"id":"page","type":"page","space_id":"space","alive":true,"properties":{"title":[["Mixed table"]]},"content":["intro","table"]})));
    records.insert(Pointer::block("intro", "space"), editable(json!({"id":"intro","type":"text","space_id":"space","parent_id":"page","alive":true,"properties":{"title":[["Columns with uneven widths"]]}})));
    records.insert(Pointer::block("table", "space"), Record::new(json!({"id":"table","type":"table","space_id":"space","parent_id":"page","alive":true,"content":["m1","m2","m3","m4","m5"],"format":{"table_block_column_order":["a","b","c","d"],"table_block_column_format":{"a":{"width":240},"b":{"width":130},"c":{"width":100},"d":{"width":240}},"table_block_column_header":true}}), None));
    for (id, cells) in [("m1", ["Name", "Status", "", "Owner"]), ("m2", ["Alpha", "Open", "", "Alex"]), ("m3", ["Beta", "Done", "", "Sam"]), ("m4", ["", "d", "", ""]), ("m5", ["", "", "", ""])] {
        let props: serde_json::Map<String, serde_json::Value> = ["a", "b", "c", "d"].iter().zip(cells).filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), json!([[v]]))).collect();
        records.insert(Pointer::block(id, "space"), Record::new(json!({"id":id,"type":"table_row","space_id":"space","parent_id":"table","alive":true,"properties":props}), None));
    }
    s.records = records;
    s.editor = Editor::new("page");
}
fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = Pal::from_cx(cx);
    let env = EditorEnv {
        ctx: &s.env.ctx,
        toggles_open: &s.env.toggles_open,
        read_only: s.env.read_only,
    };
    rune::col()
        .w_full()
        .h_full()
        .fill(p.bg)
        .on_paste_content(|s: &mut State, content, tx| lens(s).on_paste(content, tx))
        .child(s.editor.view(&s.records, &env, p, cx, lens))
}
fn poll(s: &mut State, _: f64, tx: &mut rune::Tx) -> bool {
    s.editor.poll(tx, lens);
    let mut changed = false;
    for effect in s.editor.drain_effects() {
        match effect {
            EditorEffect::SetToggle { block_id, open } => {
                if open {
                    s.env.toggles_open.insert(block_id);
                } else {
                    s.env.toggles_open.remove(&block_id);
                }
                changed = true;
            }
            EditorEffect::Toast(message) => eprintln!("editor: {message}"),
            _ => {}
        }
    }
    changed
}
fn main() {
    let spec = AppSpec {
        poll: Some(poll),
        scenes: &[("large", large_scene), ("table", table_scene), ("table-no-header", table_no_header_scene), ("table-wide", table_wide_scene), ("table-mixed", table_mixed_scene), ("page-links", page_links_scene)],
        ..AppSpec::new("Rotion", (1000.0, 800.0), init, view)
    };
    rune::App::new(spec)
        .on_ime(|s, ev, tx| lens(s).on_ime(ev, tx))
        .run();
}
