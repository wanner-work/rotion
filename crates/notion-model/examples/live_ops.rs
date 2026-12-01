//! Dev tool: builds real transactions for the live test page and prints one envelope per action.
//! Usage: cargo run -p notion-model --example live_ops -- <records.json> <space> <user> <page> <space_view>
use notion_model::actions::{self, Action, EditContext, PageDestination};
use notion_model::{ClientId, Mark, RecordMap, TransactionEnvelope};

fn apply(label: &str, map: &mut RecordMap, out: &mut Vec<serde_json::Value>, action: notion_model::Result<Action>) -> Option<String> {
    match action {
        Ok(action) => {
            action.apply(map).expect("apply");
            let txs: Vec<_> = action.transactions().cloned().collect();
            let first = txs.first().map(|t| t.operations[0].pointer.id.clone());
            out.push(serde_json::json!({"label": label, "envelope": TransactionEnvelope::new(txs)}));
            first
        }
        Err(e) => {
            eprintln!("{label}: {e}");
            None
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).expect("u1")).expect("u2");
    let (space, user, page, view) = (&a[2], &a[3], &a[4], &a[5]);
    let mut map = RecordMap::from_response(&json);
    let short = map.get("space", space).and_then(|r| {
        r.value["short_id"].as_u64().or_else(|| r.value["short_id_str"].as_str().and_then(|s| s.parse().ok()))
    });
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("u3").as_millis() as u64;
    let ctx = EditContext::new(space.clone(), user.clone(), ClientId::new(), now);
    let mut out = Vec::new();
    eprintln!("short={:?} get={} block={}", short, map.get("block", page).is_some(), map.block(page).is_some());

    let act = actions::create_page(&map, &ctx, PageDestination::Child { parent_id: page }, "");
    let child = apply("create child page", &mut map, &mut out, act).expect("u4");
    let act = actions::type_text(&map, &ctx, &child, 0, "Rune live child");
    apply("type child title", &mut map, &mut out, act);

    eprintln!("after: get={:?}", map.get("block", page).map(|r| r.value.to_string().chars().take(300).collect::<String>()));
    let first = map.block(page).expect("u5").content().first().map(|s| s.to_string().trim_matches('"').to_string()).expect("u6");
    let len = map.block(&first).expect("u7").crdt().expect("u8").visible_text().len();
    let act = actions::type_text(&map, &ctx, &first, len, " ok");
    apply("type in existing block", &mut map, &mut out, act);

    let len = map.block(&first).expect("u9").crdt().expect("u10").visible_text().len();
    let act = actions::enter(&map, &ctx, &first, len, false);
    let new_id = apply("enter", &mut map, &mut out, act).expect("u11");
    let act = actions::type_text(&map, &ctx, &new_id, 0, "Second line");
    apply("type in new block", &mut map, &mut out, act);
    let act = actions::toggle_annotation(&map, &ctx, &new_id, 0..6, &Mark::Bold);
    apply("bold on", &mut map, &mut out, act);
    let act = actions::toggle_annotation(&map, &ctx, &new_id, 0..6, &Mark::Bold);
    apply("bold off", &mut map, &mut out, act);

    let act = actions::create_page(&map, &ctx, PageDestination::Private { space_view_id: view }, "");
    let private = apply("create private page", &mut map, &mut out, act).expect("u12");
    let act = actions::type_text(&map, &ctx, &private, 0, "Rune live private");
    apply("type private title", &mut map, &mut out, act);
    // 6. Enter in the middle of an existing block, then type immediately in the new block
    let target = map.block(page).expect("p").content().iter().map(|s| s.to_string().trim_matches('"').to_string())
        .find(|id| map.block(id).and_then(|b| b.crdt().ok()).map(|t| t.visible_text().starts_with("Typed")).unwrap_or(false));
    if let Some(target) = target {
        let act = actions::enter(&map, &ctx, &target, 5, false);
        if let Some(nid) = apply("enter mid-block", &mut map, &mut out, act) {
            let act = actions::type_text(&map, &ctx, &nid, 0, "→");
            apply("type right after split", &mut map, &mut out, act);
        }
    }
    // 7. Type at the end of a block whose text lives in a moved slice
    let sliced = map.block(page).expect("p").content().iter().map(|s| s.to_string().trim_matches('"').to_string())
        .find(|id| map.block(id).and_then(|b| b.crdt().ok()).map(|t| t.visible_text().contains("v4")).unwrap_or(false));
    if let Some(sliced) = sliced {
        let len = map.block(&sliced).expect("s").crdt().expect("c").visible_text().len();
        let act = actions::type_text(&map, &ctx, &sliced, len, "!");
        apply("type in moved slice", &mut map, &mut out, act);
    }
    println!("{}", serde_json::to_string(&out).expect("u13"));
}
