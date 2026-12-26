//! Confluence-style table editing: rails, insertion dots, selections, keyboard.
use super::*;

fn grid_state(rows: &[(&str, &[&str])], cols: &[&str], header: bool) -> State {
    let mut s = state();
    s.records.insert(Pointer::block("page", "space"), editable("page", "page", "Title", &["table"]));
    let ids: Vec<&str> = rows.iter().map(|r| r.0).collect();
    s.records.insert(Pointer::block("table", "space"), notion_model::Record::new(json!({"id":"table","type":"table","space_id":"space","parent_id":"page","alive":true,"content":ids,"format":{"table_block_column_order":cols,"table_block_column_header":header}}), None));
    for (id, values) in rows {
        let props: serde_json::Map<String, serde_json::Value> = cols.iter().zip(values.iter()).map(|(c, v)| (c.to_string(), json!([[v]]))).collect();
        s.records.insert(Pointer::block(*id, "space"), notion_model::Record::new(json!({"id":id,"type":"table_row","space_id":"space","parent_id":"table","alive":true,"properties":props}), None));
    }
    s
}
fn abc() -> Runtime<State> {
    let s = grid_state(&[("r1", &["A1", "B1"]), ("r2", &["A2", "B2"]), ("r3", &["A3", "B3"])], &["ca", "cb"], false);
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt
}
fn press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
    rt.pointer_move(x, y); rt.frame(0.02);
    rt.pointer_down(x, y); rt.pointer_up(x, y); rt.frame(0.05);
}
fn rows(rt: &Runtime<State>) -> Vec<String> {
    rt.state.records.block("table").unwrap().content_ids().filter(|id| rt.state.records.block(id).is_some_and(|b| b.alive())).map(str::to_owned).collect()
}
fn cols(rt: &Runtime<State>) -> Vec<String> {
    rt.state.records.block("table").unwrap().format()["table_block_column_order"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect()
}
fn cell(rt: &Runtime<State>, row: &str, col: &str) -> serde_json::Value {
    rt.state.records.block(row).unwrap().properties()[col].clone()
}
fn cmd() -> Mods { Mods { cmd: true, ..Mods::default() } }
fn shift() -> Mods { Mods { shift: true, ..Mods::default() } }
fn cmd_alt() -> Mods { Mods { cmd: true, alt: true, ..Mods::default() } }
fn cmd_shift() -> Mods { Mods { cmd: true, shift: true, ..Mods::default() } }

#[test]
fn outline_tracks_the_range_and_block_halo_stays_inside_the_grid() {
    let mut rt = abc();
    let rect = |rt: &mut Runtime<State>, key: &str| {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect
    };
    press(&mut rt, "table-cell-r2-cb");
    assert_eq!(rect(&mut rt, "table-cell-outline-r2"), rect(&mut rt, "table-cell-r2-cb"));
    assert!(rt.find("table-block-halo-table").is_none());
    send(&mut rt, Key::Up, shift());
    send(&mut rt, Key::Left, shift());
    let [x, y, _, _] = rect(&mut rt, "table-cell-r1-ca");
    let [x2, _, w, _] = rect(&mut rt, "table-cell-r2-cb");
    let first = rect(&mut rt, "table-cell-outline-r1");
    let second = rect(&mut rt, "table-cell-outline-r2");
    assert_eq!(first, [x, y, x2 + w - x, second[1] - y]);
    assert_eq!((second[0], second[2]), (x, first[2]));
    assert!(rt.find("table-cell-outline-r3").is_none());
    send(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("table-cell-outline-r1").is_none());
    assert!(rt.find("table-cell-outline-r2").is_some());
    send(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("table-cell-outline-r2").is_none());
    let [_, y3, _, h] = rect(&mut rt, "table-cell-r3-cb");
    assert_eq!(rect(&mut rt, "table-block-halo-table"), [x + 2.0, y + 2.0, x2 + w - x - 4.0, y3 + h - y - 4.0]);
}

#[test]
fn editing_and_navigating_cells_does_not_select_the_block() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r1-ca");
    assert!(rt.state.editor.selection.is_none());
    send(&mut rt, Key::Text("x".into()), Mods::default());
    assert_eq!(cell(&rt, "r1", "ca"), json!([["A1x"]]));
    assert!(rt.state.editor.selection.is_none());
    send(&mut rt, Key::Tab, Mods::default());
    send(&mut rt, Key::Text("y".into()), Mods::default());
    assert_eq!(cell(&rt, "r1", "cb"), json!([["B1y"]]));
    assert!(rt.state.editor.selection.is_none());
    assert!(rt.state.editor.table_range.is_none());
}

#[test]
fn returning_to_anchor_clears_the_range_and_restores_text_selection() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r1-ca");
    send(&mut rt, Key::Down, shift());
    assert!(rt.state.editor.table_range.is_some());
    assert!(rt.state.editor.selection.is_none());
    send(&mut rt, Key::Up, shift());
    assert!(rt.state.editor.table_range.is_none());
    send(&mut rt, Key::Left, shift());
    send(&mut rt, Key::Text("x".into()), Mods::default());
    assert_eq!(cell(&rt, "r1", "ca"), json!([["Ax"]]));
}

#[test]
fn clicking_the_anchor_exits_range_selection() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r1-ca");
    send(&mut rt, Key::Down, shift());
    press(&mut rt, "table-input-r1-ca");
    assert!(rt.state.editor.table_range.is_none());
    send(&mut rt, Key::Backspace, Mods::default());
    assert_eq!(cell(&rt, "r1", "ca"), json!([["A"]]));
    assert_eq!(cell(&rt, "r2", "ca"), json!([["A2"]]));
}

#[test]
fn insertion_dot_adds_row_between_and_focuses_it() {
    let mut rt = abc();
    press(&mut rt, "table-insert-row-1");
    let ids = rows(&rt);
    assert_eq!(ids.len(), 4);
    assert_eq!(ids[0], "r1"); assert_eq!(ids[2], "r2");
    assert_eq!(rt.state.editor.table_cell.as_ref().unwrap().row, ids[1]);
    send(&mut rt, Key::Text("x".into()), Mods::default());
    assert_eq!(cell(&rt, &ids[1], "ca"), json!([["x"]]));
}
#[test]
fn insertion_dot_adds_column_between() {
    let mut rt = abc();
    press(&mut rt, "table-insert-col-1");
    let c = cols(&rt);
    assert_eq!(c.len(), 3); assert_eq!(c[0], "ca"); assert_eq!(c[2], "cb");
    assert_eq!(rt.state.editor.table_cell.as_ref().unwrap().col, c[1]);
    send(&mut rt, Key::Command('z'), cmd());
    assert_eq!(cols(&rt), ["ca", "cb"]);
    assert!(rt.state.editor.table_cell.is_none());
    send(&mut rt, Key::Command('z'), cmd_shift());
    assert_eq!(cols(&rt), c);
}
#[test]
fn column_rail_selects_column_and_offers_sort() {
    let s = grid_state(&[("h", &["Name", "Qty"]), ("r1", &["b", "10"]), ("r2", &["a", "9"]), ("r3", &["c", "100"])], &["ca", "cb"], true);
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0)); rt.frame(0.0);
    press(&mut rt, "table-column-menu-cb");
    let range = rt.state.editor.table_range.clone().expect("column selected");
    assert_eq!((range.from_row.as_str(), range.to_row.as_str(), range.from_col.as_str(), range.to_col.as_str()), ("h", "r3", "cb", "cb"));
    assert!(matches!(rt.state.editor.table_menu.as_ref().unwrap().kind, crate::table::MenuKind::Col(ref c) if c == "cb"));
    press(&mut rt, "table-action-sort-asc");
    // Numbers sort by value; the header row stays on top.
    assert_eq!(rows(&rt), ["h", "r2", "r1", "r3"]);
    send(&mut rt, Key::Command('z'), cmd());
    assert_eq!(rows(&rt), ["h", "r1", "r2", "r3"]);
}
#[test]
fn row_rail_delete_removes_every_selected_row_in_one_undo() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r1-ca");
    // Shift+Down twice selects rows 1-3 in column A; select whole rows via the rail instead.
    press(&mut rt, "table-row-menu-r1");
    send(&mut rt, Key::Escape, Mods::default());
    send(&mut rt, Key::Down, shift());
    let range = rt.state.editor.table_range.clone().unwrap();
    assert_eq!((range.to_row.as_str(), range.to_col.as_str()), ("r2", "cb"));
    rt.update(|s, _| { s.editor.table_menu = Some(crate::table::Menu { table: "table".into(), kind: crate::table::MenuKind::Row("r1".into()), danger: None }); });
    rt.frame(0.05);
    press(&mut rt, "table-action-delete-row");
    assert_eq!(rows(&rt), ["r3"]);
    send(&mut rt, Key::Command('z'), cmd());
    assert_eq!(rows(&rt), ["r1", "r2", "r3"]);
}
#[test]
fn backspace_clears_a_cell_range() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r1-ca");
    send(&mut rt, Key::Down, shift());
    send(&mut rt, Key::Right, shift());
    let range = rt.state.editor.table_range.clone().unwrap();
    assert_eq!((range.to_row.as_str(), range.to_col.as_str()), ("r2", "cb"));
    send(&mut rt, Key::Backspace, Mods::default());
    for (r, c) in [("r1", "ca"), ("r1", "cb"), ("r2", "ca"), ("r2", "cb")] { assert_eq!(cell(&rt, r, c), json!([]), "{r}/{c}"); }
    assert_eq!(cell(&rt, "r3", "ca"), json!([["A3"]]));
    send(&mut rt, Key::Command('z'), cmd());
    assert_eq!(cell(&rt, "r2", "cb"), json!([["B2"]]));
}
#[test]
fn cmd_a_twice_selects_the_whole_table() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r2-cb");
    send(&mut rt, Key::Command('a'), cmd());
    assert!(rt.state.editor.table_range.is_none());
    send(&mut rt, Key::Command('a'), cmd());
    let range = rt.state.editor.table_range.clone().expect("table selected");
    assert_eq!((range.from_row.as_str(), range.from_col.as_str(), range.to_row.as_str(), range.to_col.as_str()), ("r1", "ca", "r3", "cb"));
}
#[test]
fn keyboard_inserts_and_moves_rows_and_columns() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r2-cb");
    send(&mut rt, Key::Down, cmd_alt());
    let ids = rows(&rt);
    assert_eq!(ids.len(), 4); assert_eq!(ids[1], "r2");
    let cur = rt.state.editor.table_cell.clone().unwrap();
    assert_eq!((cur.row.as_str(), cur.col.as_str()), (ids[2].as_str(), "cb"));
    send(&mut rt, Key::Left, cmd_alt());
    let c = cols(&rt); assert_eq!(c.len(), 3); assert_eq!(c[2], "cb");
    // Move row r3 (the caret's) up past the new row and r2.
    press(&mut rt, "table-cell-r3-ca");
    send(&mut rt, Key::Up, cmd_shift());
    send(&mut rt, Key::Up, cmd_shift());
    assert_eq!(rows(&rt)[1], "r3");
    assert_eq!(rt.state.editor.table_cell.as_ref().unwrap().row, "r3");
    send(&mut rt, Key::Right, cmd_shift());
    assert_eq!(cols(&rt)[1], "ca");
}
#[test]
fn enter_on_last_row_adds_a_row_and_escape_enter_round_trips() {
    let mut rt = abc();
    press(&mut rt, "table-cell-r3-ca");
    send(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rows(&rt).len(), 4);
    send(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.editor.table_cell.is_none());
    assert!(matches!(&rt.state.editor.selection, Some(input::Selection::Blocks(ids)) if ids == &["table".to_owned()]));
    send(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.editor.selection.is_none());
    let cur = rt.state.editor.table_cell.clone().expect("back in the table");
    assert_eq!((cur.row.as_str(), cur.col.as_str()), ("r1", "ca"));
}
#[test]
fn dragging_across_cells_selects_a_range() {
    let mut rt = abc();
    let (x, y) = rt.find("table-cell-r1-ca").unwrap();
    let (x2, y2) = rt.find("table-cell-r3-cb").unwrap();
    rt.pointer_move(x, y); rt.frame(0.02);
    rt.pointer_down(x, y); rt.frame(0.02);
    rt.pointer_move((x + x2) / 2.0, (y + y2) / 2.0); rt.frame(0.02);
    rt.pointer_move(x2, y2); rt.frame(0.02);
    rt.pointer_up(x2, y2); rt.frame(0.05);
    let range = rt.state.editor.table_range.clone().expect("range");
    assert_eq!((range.from_row.as_str(), range.from_col.as_str(), range.to_row.as_str(), range.to_col.as_str()), ("r1", "ca", "r3", "cb"));
}
#[test]
fn dragging_a_row_rail_moves_the_row() {
    let mut rt = abc();
    let (x, y) = rt.find("table-row-menu-r1").unwrap();
    let (_, y3) = rt.find("table-row-menu-r3").unwrap();
    rt.pointer_move(x, y); rt.frame(0.02);
    rt.pointer_down(x, y); rt.frame(0.02);
    rt.pointer_move(x, y + 10.0); rt.frame(0.02);
    rt.pointer_move(x, y3); rt.frame(0.02); rt.frame(0.02);
    assert_eq!(rt.state.editor.table_move.as_ref().map(|m| m.to), Some(2));
    rt.pointer_up(x, y3); rt.frame(0.05);
    assert_eq!(rows(&rt), ["r2", "r3", "r1"]);
    assert!(rt.state.editor.table_menu.is_none());
}
#[test]
fn right_click_opens_cell_menu_with_column_insert() {
    let mut rt = abc();
    let (x, y) = rt.find("table-cell-r2-ca").unwrap();
    rt.pointer_move(x, y); rt.frame(0.02);
    rt.secondary_down(x, y); rt.secondary_up(x, y); rt.frame(0.05);
    assert!(matches!(rt.state.editor.table_menu.as_ref().unwrap().kind, crate::table::MenuKind::Cell { ref row, .. } if row == "r2"));
    press(&mut rt, "table-action-right");
    assert_eq!(cols(&rt).len(), 3);
    assert_eq!(cols(&rt)[0], "ca");
}
#[test]
fn distribute_evens_widths() {
    let mut s = grid_state(&[("r1", &["a", "b"])], &["ca", "cb"], false);
    let mut t = s.records.block("table").unwrap().value().clone();
    t["format"]["table_block_column_format"] = json!({"ca":{"width":100},"cb":{"width":300}});
    s.records.insert(Pointer::block("table", "space"), notion_model::Record::new(t, None));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0)); rt.frame(0.0);
    press(&mut rt, "table-corner");
    press(&mut rt, "table-action-distribute");
    let f = rt.state.records.block("table").unwrap().format()["table_block_column_format"].clone();
    assert_eq!(f["ca"]["width"], json!(200.0)); assert_eq!(f["cb"]["width"], json!(200.0));
}
#[test]
fn adding_a_column_keeps_the_table_width() {
    let mut rt = abc();
    let total = |rt: &Runtime<State>| { let t = rt.state.records.block("table").unwrap(); let f = t.format(); cols(rt).iter().map(|c| f["table_block_column_format"][c]["width"].as_f64().unwrap_or(240.0)).sum::<f64>() };
    assert_eq!(total(&rt), 480.0);
    press(&mut rt, "table-insert-col-2");
    assert_eq!(cols(&rt).len(), 3);
    assert!((total(&rt) - 480.0).abs() <= 1.0, "{}", total(&rt));
}
fn table_with_format(rows: &[(&str, &[&str])], cols: &[&str], format: serde_json::Value) -> State {
    let mut s = grid_state(rows, cols, false);
    let mut t = s.records.block("table").unwrap().value().clone();
    for (key, value) in format.as_object().unwrap() {
        t["format"][key] = value.clone();
    }
    s.records.insert(Pointer::block("table", "space"), notion_model::Record::new(t, None));
    s
}

fn element(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no element {key}"))
}

#[test]
fn narrow_tables_fill_the_text_column_and_wide_tables_scroll() {
    let narrow = table_with_format(
        &[("r1", &["A", "B"]), ("r2", &["C", "D"])],
        &["ca", "cb"],
        json!({"table_block_column_format":{"ca":{"width":120},"cb":{"width":180}}}),
    );
    let mut rt = Runtime::new(narrow, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let cell = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
    // Never narrower than the text column (708pt here): the columns stretch in proportion.
    let grid = cell("table-grid-table")[2];
    assert!((grid - 708.0).abs() < 0.01, "{grid}");
    let (a, b) = (cell("table-cell-r1-ca")[2], cell("table-cell-r1-cb")[2]);
    assert!((a / b - 120.0 / 180.0).abs() < 0.001, "{a} {b}");

    let names: Vec<String> = (0..12).map(|i| format!("c{i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let values: Vec<&str> = (0..12).map(|_| "x").collect();
    let formats: serde_json::Map<String, serde_json::Value> = names.iter().map(|c| (c.clone(), json!({"width":120}))).collect();
    let wide = table_with_format(&[("r1", values.as_slice())], &refs, json!({"table_block_column_header":true,"table_block_column_format":formats}));
    let mut rt = Runtime::new(wide, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let cell = |key: &str| elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap();
    assert_eq!(cell("table-cell-r1-c0").rect[2], 120.0);
    assert_eq!(cell("table-cell-r1-c11").rect[2], 120.0);
    // The frame adds the card inset on both sides.
    assert_eq!(cell("table-grid-table").rect[2], 1444.0);
    let scroller = cell("table-table");
    assert_eq!(scroller.scroll_axes[0], true);
    assert!(cell("table-cell-r1-c11").rect[0] + 120.0 > scroller.rect[0] + scroller.rect[2]);

    // A header word stays on one line instead of breaking inside the word.
    let narrow_header = table_with_format(
        // Wider than the page in total, so the 60pt column isn't stretched.
        &[("r1", &["Spalte", ""])],
        &["ca", "cb"],
        json!({"table_block_column_header":true,"table_block_column_format":{"ca":{"width":60},"cb":{"width":800}}}),
    );
    let mut rt = Runtime::new(narrow_header, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let elements = rt.elements();
    let cell = elements.iter().find(|e| e.key.as_deref() == Some("table-cell-r1-ca")).unwrap();
    assert_eq!(cell.rect[2], 60.0);
    let heading = elements.iter().find(|e| e.text.as_deref() == Some("Spalte")).unwrap();
    assert!(heading.text_size.unwrap()[1] < 30.0, "header wrapped inside the word: {:?}", heading.text_size);
}

#[test]
fn tables_a_little_wider_than_the_column_fit_it() {
    // Notion's default 3 × 240pt is 720pt, a little more than the 708pt column: it fits.
    let s = table_with_format(&[("r1", &["A", "B", "C"])], &["ca", "cb", "cc"], json!({"table_block_column_format": {"ca":{"width":240},"cb":{"width":240},"cc":{"width":240}}}));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let grid = element(&rt, "table-grid-table").rect[2];
    assert!((grid - 708.0).abs() < 0.01, "{grid}");
    // 10% wider still scrolls at its stored widths.
    let s = table_with_format(&[("r1", &["A", "B", "C"])], &["ca", "cb", "cc"], json!({"table_block_column_format": {"ca":{"width":260},"cb":{"width":260},"cc":{"width":260}}}));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert_eq!(element(&rt, "table-grid-table").rect[2], 780.0);
    // The scroll bar under it shows the arrow, not the text cursor.
    let grid = element(&rt, "table-grid-table").rect;
    rt.pointer_move(grid[0] + 100.0, grid[1] + grid[3] + 10.0);
    rt.frame(0.1);
    assert_eq!(rt.cursor(), rune::Cursor::Default);
}

#[test]
fn header_row_takes_the_database_look() {
    let s = table_with_format(
        &[("r1", &["H1", "H2"]), ("r2", &["A", "B"]), ("r3", &["C", "D"])],
        &["ca", "cb"],
        json!({
            "table_block_column_header": true,
            "table_block_row_header": true,
            "table_block_column_format": {"ca":{"width":200},"cb":{"width":200}},
        }),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let p = notion_ui::Pal::new(false);
    // A rounded, tinted frame holds the header; the body rows sit in a rounded card inside it.
    let frame = element(&rt, "table-grid-table");
    assert_eq!(frame.radius, 10.0);
    assert_eq!(frame.fill, p.table_frame_bg);
    assert_eq!(frame.border_color, Some(p.table_frame_border));
    assert_eq!(frame.rect[2], 708.0);
    let card = element(&rt, "table-card-table");
    assert_eq!(card.radius, 8.0);
    assert_eq!(card.fill, p.table_card_bg);
    assert_eq!(card.border_color, Some(p.table_card_border));
    let cell = |key: &str| element(&rt, key);
    // Header cells line up with the body's columns and draw no lines of their own.
    assert_eq!(cell("table-cell-r1-ca").rect[0], cell("table-cell-r2-ca").rect[0]);
    assert_eq!(cell("table-cell-r1-cb").rect[0], cell("table-cell-r2-cb").rect[0]);
    assert_eq!(cell("table-cell-r1-ca").rect[3], 32.0);
    assert_eq!(cell("table-cell-r1-ca").fill.a, 0.0);
    assert_eq!(cell("table-cell-r1-ca").border_color, None);
    // The header column stays grey in the body, and the body has hairlines between cells.
    assert_eq!(cell("table-cell-r2-ca").fill, p.table_frame_bg);
    assert_eq!(cell("table-cell-r2-cb").fill.a, 0.0);
    assert_eq!(cell("table-cell-r2-ca").border_color, Some(p.table_row_divider));
    let elements = rt.elements();
    let heading = elements.iter().find(|e| e.text.as_deref() == Some("H1")).unwrap();
    assert_eq!(heading.text_color, Some(p.text_muted));
    let style = heading.text_style.as_ref().expect("text style");
    assert_eq!((style.size, style.weight), (notion_ui::TextStyles::CHROME_SMALL.size, notion_ui::TextStyles::CHROME_SMALL.weight));
    let body = elements.iter().find(|e| e.text.as_deref() == Some("B")).unwrap();
    assert_eq!(body.text_color, Some(p.text));
    assert_eq!(body.text_style.as_ref().unwrap().weight, 400.0);
}

#[test]
fn table_without_header_row_is_just_the_card() {
    let s = table_with_format(&[("r1", &["A", "B"])], &["ca", "cb"], json!({"table_block_column_format": {"ca":{"width":200},"cb":{"width":200}}}));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let p = notion_ui::Pal::new(false);
    let grid = element(&rt, "table-grid-table");
    assert_eq!(grid.radius, 8.0);
    assert_eq!(grid.fill, p.table_card_bg);
    assert_eq!(grid.rect[2], 708.0);
    assert!(rt.find("table-card-table").is_none());
}

#[test]
fn resize_handle_line_is_centred_on_the_column_edge() {
    let s = table_with_format(&[("r1", &["A", "B"]), ("r2", &["C", "D"])], &["ca", "cb"], json!({"table_block_column_header": true, "table_block_column_format": {"ca":{"width":200},"cb":{"width":200}}}));
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let edge = element(&rt, "table-cell-r2-cb").rect[0];
    for key in ["table-resize-0-ca", "table-resize-1-ca"] {
        let strip = element(&rt, key).rect;
        assert_eq!(strip[0] + strip[2] / 2.0, edge, "{key}");
    }
}

#[test]
fn column_format_colors_tint_cells_and_text() {
    let s = table_with_format(
        &[("r1", &["A", "B"])],
        &["ca", "cb"],
        json!({
            "table_block_column_header": true,
            "table_block_column_format": {
                "ca": {"width": 200, "color": "red_background"},
                "cb": {"width": 200, "color": "blue"},
            },
        }),
    );
    let mut rt = Runtime::new(s, view, (1000.0, 800.0), Env::new(false, 1.0));
    rt.frame(0.0);
    let p = notion_ui::Pal::new(false);
    assert_eq!(element(&rt, "table-cell-r1-ca").fill, p.notion_color("red_background"));
    let elements = rt.elements();
    let ink = elements.iter().find(|e| e.text.as_deref() == Some("B")).unwrap();
    assert_eq!(ink.text_color, Some(p.notion_color("blue")));
    // A header cell keeps the database header's muted ink on a background colour.
    let tinted = elements.iter().find(|e| e.text.as_deref() == Some("A")).unwrap();
    assert_eq!(tinted.text_color, Some(p.text_muted));
}

#[test]
fn header_toolbar_toggles_header_row_and_column() {
    let mut rt = abc();
    assert!(rt.find("table-header-toolbar").is_none());
    press(&mut rt, "table-cell-r2-ca");
    press(&mut rt, "table-toggle-header-row");
    assert_eq!(rt.state.records.block("table").unwrap().format()["table_block_column_header"], json!(true));
    assert_eq!(rt.state.editor.table_cell.as_ref().unwrap().row, "r2");
    press(&mut rt, "table-toggle-header-col");
    assert_eq!(rt.state.records.block("table").unwrap().format()["table_block_row_header"], json!(true));
}
