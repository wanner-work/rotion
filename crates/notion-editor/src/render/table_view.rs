//! Read-only simple table presentation from legacy column properties.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Table {
    columns: Vec<(String, f32)>,
    rows: Vec<(String, Vec<Vec<Segment>>) >,
    column_header: bool,
    row_header: bool,
}
pub(super) fn data(block: Block<'_>, records: &RecordMap) -> Option<Table> {
    if block.block_type() != "table" {
        return None;
    }
    let format = block.format();
    // Columns come from the column order only: width entries in
    // table_block_column_format whose id is no longer in the order
    // (renamed or deleted columns) are ignored.
    let columns: Vec<_> = format["table_block_column_order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_str())
        .map(|id| {
            (
                id.to_owned(),
                format["table_block_column_format"][id]["width"]
                    .as_f64()
                    .unwrap_or(240.0)
                    .clamp(40.0, 2000.0) as f32,
            )
        })
        .collect();
    let rows = block
        .content_ids()
        .filter_map(|id| records.block(id))
        .filter(|r| r.alive())
        .map(|r| (r.id.to_owned(), columns.iter()
                .map(|(id, _)| display_cell(&r.properties()[id], records))
                .collect()))
        .collect();
    Some(Table {
        columns,
        rows,
        column_header: format["table_block_column_header"]
            .as_bool()
            .unwrap_or(false),
        row_header: format["table_block_row_header"].as_bool().unwrap_or(false),
    })
}
fn display_cell(value: &serde_json::Value, records: &RecordMap) -> Vec<Segment> {
    let mut parts=notion_model::parse_segments(value);
    for part in &mut parts {
        for mark in &part.marks {
            let label=match mark {
                Mark::Page{id,..}=>records.block(id).map(|b|b.crdt().map(|t|t.visible_text()).unwrap_or_else(|_|b.title())),
                Mark::User(id)=>records.get("notion_user",id).and_then(|u|u.value["name"].as_str()).map(str::to_owned),
                Mark::Date(date)=>date["start_date"].as_str().map(str::to_owned), _=>None,
            };
            if let Some(label)=label {part.text=label.replace(' ',"\u{00a0}");}
        }
    }
    parts
}
pub(super) fn view<S: 'static>(table: Option<&Table>, id: &str, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, read_only: bool, active: &Option<crate::table::Cell>, menu: &Option<crate::table::Menu>, range: &Option<crate::table::RangeSel>, content_width:f32) -> El {
    let Some(table) = table else { return el(); };
    let width: f32 = table.columns.iter().map(|(_, w)| w).sum::<f32>().max(content_width);
    let has_header = table.column_header && !table.rows.is_empty();
    let mut outer = col().w_full().min_w(width).radius(10.0).border(1.0, p.table_frame_border)
        .fill(p.table_frame_bg);
    if has_header {
        outer = outer.child(table_row(table, 0, id, p, lens, read_only, active, menu, range, width, true));
    }
    let mut body = col().w_full().radius(8.0).border(1.0, p.table_card_border).fill(p.table_card_bg).shadow(1.0, 1.0, p.table_card_shadow);
    for i in usize::from(has_header)..table.rows.len() {
        let mut item = table_row(table, i, id, p, lens, read_only, active, menu, range, width, false);
        if i > usize::from(has_header) { item = item.border_sides([1.0, 0.0, 0.0, 0.0], p.table_row_divider); }
        body = body.child(item);
    }
    if has_header { outer = outer.child(col().w_full().px(2.0).pb(2.0).child(body)); }
    else { outer = body.min_w(width); }
    let group = format!("table-hover-{id}");
    let mut card = col().w_full().hover_group_shared(group.clone()).hover_group_pointer().child(
        row().w_full().scroll_x().child(outer));
    if !read_only {
        let table_id = id.to_owned(); let last = table.rows.last().map(|r| r.0.clone());
        let plus = row().key("table-add-row").w_full().h(24.0).center().radius(4.0)
            .hover_fill(p.hover).child(row().hover_group_shared(group.clone()).hover_group_pointer().child(
                notion_ui::icons::ic(&notion_ui::icons::PLUS,14.0,p.text_muted).group_opacity(0.0,1.0)))
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S,tx| {crate::table::add_row(lens(s),&table_id,last.as_deref(),tx.clock()); tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false);tx.instant();});
        let table_id = id.to_owned(); let index=table.columns.len();
        let plus_col = row().key("table-add-column").absolute(width.max(0.0),0.0).size(24.0,32.0).center().radius(4.0)
            .hover_fill(p.hover).child(row().hover_group_shared(group.clone()).hover_group_pointer().child(
                notion_ui::icons::ic(&notion_ui::icons::PLUS,14.0,p.text_muted).group_opacity(0.0,1.0)))
            .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S,tx| {crate::table::add_column(lens(s),&table_id,index,tx.clock()); tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false);tx.instant();});
        card=card.child(plus).child(plus_col);
        // Row grips: the header row shares its line with the block gutter's + and grip, so
        // only body rows get one; each lights while its own row is hovered, and all sit past
        // the block gutter so the two handles never overlap.
        let handle_x=M::PLUS_X-M::PLUS_SIZE-2.0;
        for (i,(row_id,_)) in table.rows.iter().enumerate() {
            if has_header && i==0 {continue;}
            let y=if has_header && i>0 {32.0+36.0*(i-1) as f32} else {36.0*i as f32};
            let row_group=format!("table-row-{id}-{row_id}");
            let tid=id.to_owned();let rid=row_id.clone();
            let handle=row().key(format!("table-row-menu-{row_id}")).absolute(handle_x,y).size(20.0,30.0).center().radius(4.0).hover_fill(p.hover).raise()
                .child(row().hover_group_shared(row_group).hover_group_pointer().child(notion_ui::icons::ic(&notion_ui::icons::GRIP_VERTICAL,14.0,p.text_muted).group_opacity(0.0,1.0)))
                .cursor(rune::Cursor::Pointer).on_press(move |s: &mut S| lens(s).editor.table_menu=Some(crate::table::Menu{table:tid.clone(),row:Some(rid.clone()),col:None}));
            card=card.child(handle);
            if menu.as_ref().is_some_and(|m|m.table==id && m.row.as_deref()==Some(row_id) && m.col.is_none()) {
                card=card.child(menu_panel(p,lens,&[("Insert above","above"),("Insert below","below"),("Delete row","delete-row"),("Toggle header row","header-row"),("Toggle header column","header-col")]).absolute(0.0,y+24.0));
            }
        }
        // The header cells hold their own column-menu chevrons (see table_row); only the
        // open menu panel is placed here, hanging below the header row.
        let mut x=0.0;
        let panel_y=if has_header {36.0} else {8.0};
        for (col,w) in &table.columns {
            if menu.as_ref().is_some_and(|m|m.table==id && m.col.as_deref()==Some(col)) {
                card=card.child(menu_panel(p,lens,&[("Insert left","left"),("Insert right","right"),("Delete column","delete-col"),("Toggle header row","header-row"),("Toggle header column","header-col")]).absolute(x,panel_y));
            }
            x+=*w;
        }
    }
    card
}
fn table_row<S: 'static>(table: &Table, index: usize, id: &str, p: &Pal, lens: fn(&mut S)->EditorMut<'_>, read_only: bool, active: &Option<crate::table::Cell>, menu: &Option<crate::table::Menu>, range: &Option<crate::table::RangeSel>, table_width:f32, header: bool) -> El {
    let (row_id, cells) = &table.rows[index];
    let _ = menu;
    let mut line = row().w_full().min_h(if header {32.0} else {36.0});
    if !read_only { line=line.hover_group_shared(format!("table-row-{id}-{row_id}")).hover_group_pointer(); }
    for (j, cell) in cells.iter().enumerate() {
        let (col_id, width) = &table.columns[j];
        let selected = active.as_ref().filter(|a| a.table==id && a.row==*row_id && a.col==*col_id);
        let mut item = col().w(*width).min_h(if header {32.0} else {36.0}).px(12.0).py(if header {4.0} else {6.0});
        if j+1 == cells.len() {item=item.grow(1.0).min_w(*width);}
        if table.row_header && j == 0 && !header {item=item.fill(p.hover);}
        if range.as_ref().is_some_and(|r|r.table==id && crate::table::contains(r,&table.rows.iter().map(|r|r.0.clone()).collect::<Vec<_>>(),&table.columns.iter().map(|c|c.0.clone()).collect::<Vec<_>>(),row_id,col_id)) {item=item.fill(p.selection);}
        if let Some(cell_state) = selected {
            let input = rune::text_input(&cell_state.edit, T::BODY)
                .key(format!("table-input-{row_id}-{col_id}"))
                .w_full().color(p.text).caret(p.caret,p.text_selection)
                .on_edit(move |s: &mut S| &mut lens(s).editor.table_cell.as_mut().expect("active table cell").edit)
                .on_input_change(move |s: &mut S,tx| { crate::table::commit(lens(s),tx.clock()); tx.instant(); })
                .on_input_copy(move |s: &mut S,_cut,_tx| crate::table::copy(lens(s)))
                .on_input_paste(move |s: &mut S,content,tx| {let handled=crate::table::paste(lens(s),content.text(),tx.clock()); if handled { if let Some(cell)=&lens(s).editor.table_cell {tx.focus(format!("table-input-{}-{}",cell.row,cell.col),false);} tx.instant();} handled})
                .on_input_key(move |s: &mut S,ev,tx| {
                    if ev.is_command('c') {
                        if let Some(content)=crate::table::copy(lens(s)) {tx.copy_rich(content);return true;}
                    }
                    if ev.is_command('z') {
                        let mut state = lens(s);
                        let cell = state.editor.table_cell.clone();
                        crate::input::history(&mut state, ev.mods.shift, tx.clock());
                        if let Some(cell) = cell { if crate::table::open(state, &cell.table, &cell.row, &cell.col) {tx.focus(format!("table-input-{}-{}",cell.row,cell.col),false);} }
                        tx.instant(); return true;
                    }
                    let mark = if ev.is_command('b') { Some(rune_edit::Mark::Bold) }
                        else if ev.is_command('i') { Some(rune_edit::Mark::Italic) }
                        else if ev.is_command('u') { Some(rune_edit::Mark::Underline) } else { None };
                    if let Some(mark) = mark {
                        if let Some(cell) = lens(s).editor.table_cell.as_mut() { cell.edit.toggle_mark(mark); }
                        crate::table::commit(lens(s), tx.clock()); tx.instant(); return true;
                    }
                    let nav = match ev.key {
                        rune::Key::Tab => Some((0,if ev.mods.shift {-1} else {1})),
                        rune::Key::Enter if !ev.mods.shift => Some((1,0)),
                        rune::Key::Up => Some((-1,0)), rune::Key::Down => Some((1,0)),
                        rune::Key::Left if lens(s).editor.table_cell.as_ref().is_some_and(|c| c.edit.focus==0 && c.edit.anchor==0) => Some((0,-1)),
                        rune::Key::Right if lens(s).editor.table_cell.as_ref().is_some_and(|c| c.edit.focus==c.edit.text.len() && c.edit.anchor==c.edit.focus) => Some((0,1)),
                        rune::Key::Escape => { lens(s).editor.table_cell=None; tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false); tx.instant(); return true; },
                        _=>None,
                    };
                    if let Some((dr,dc))=nav { if let Some(key)=crate::table::navigate(lens(s),dr,dc,tx.clock()) {tx.focus(key,false);} tx.instant(); true } else {false}
                });
            item = item.border(1.0,p.accent).radius(4.0).child(input);
        } else {
            item = item.child(cell_lines(cell, p, header));
            if !read_only {
                let id=id.to_owned(); let row=row_id.clone(); let col=col_id.clone();
                item=item.key(format!("table-cell-{row}-{col}")).cursor(rune::Cursor::Text).on_press_tx(move |s: &mut S,tx| {
                    if tx.mods().shift {if let Some(key)=crate::table::select_range(lens(s),&id,&row,&col) {tx.focus(key,false);tx.instant();return;}}
                    if crate::table::open(lens(s),&id,&row,&col) {tx.focus(format!("table-input-{row}-{col}"),false); tx.instant();}
                });
            }
        }
        if header && !read_only {
            // Column-menu chevron inside the header cell, right-aligned and vertically
            // centred: shown while this cell is hovered or open for editing, and clear of
            // the resize strip pinned to the cell's right edge.
            let head_group=format!("table-head-{id}-{row_id}-{col_id}");
            item=item.hover_group_shared(head_group.clone()).hover_group_pointer();
            let mut chevron=notion_ui::icons::ic(&notion_ui::icons::CHEVRON_DOWN,14.0,p.text_muted);
            if selected.is_none() {chevron=chevron.group_opacity(0.0,1.0);}
            let tid=id.to_owned(); let cid=col_id.clone();
            let button=row().key(format!("table-column-menu-{col_id}")).pin(None,Some(0.0),Some(6.0),Some(0.0)).w(20.0).center().radius(4.0).hover_fill(p.hover)
                .child(row().hover_group_shared(head_group).hover_group_pointer().child(chevron))
                .cursor(rune::Cursor::Pointer).on_press(move |s: &mut S| lens(s).editor.table_menu=Some(crate::table::Menu{table:tid.clone(),row:None,col:Some(cid.clone())}));
            item=item.child(button);
        }
        if !read_only {
            let table_id=id.to_owned(); let col=col_id.clone();
            let base=if j+1==cells.len() { (table_width-table.columns.iter().take(j).map(|(_,w)|w).sum::<f32>()).max(*width) } else {*width};
            let resize=el().key(format!("table-resize-{index}-{col_id}"))
                .pin(None,Some(0.0),Some(0.0),Some(0.0)).w(6.0)
                .cursor(rune::Cursor::ResizeColumn).drag_threshold(0.0)
                .on_drag(move |s: &mut S,ev,tx| { if matches!(ev.phase,rune::Phase::Up) && !ev.cancelled() && ev.dx.abs()>1.0 {crate::table::resize(lens(s),&table_id,&col,base+ev.dx,tx.clock()); tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false);tx.instant();} });
            item=item.child(resize);
        }
        line=line.child(item);
    }
    line
}
/// A cell for reading: its segments split at newline boundaries into
/// lines -- Notion keeps soft breaks in a cell as "\n" inside the segment
/// text -- so each line lays out (and wraps) on its own like in the browser.
fn cell_lines(cell: &[Segment], p: &Pal, header: bool) -> El {
    let mut lines: Vec<Vec<Segment>> = vec![Vec::new()];
    for part in cell {
        let mut pieces = part.text.split('\n');
        if let Some(first) = pieces.next() {
            if !first.is_empty() {
                lines.last_mut().unwrap().push(Segment { text: first.to_owned(), marks: part.marks.clone() });
            }
        }
        for piece in pieces {
            lines.push(Vec::new());
            if !piece.is_empty() {
                lines.last_mut().unwrap().push(Segment { text: piece.to_owned(), marks: part.marks.clone() });
            }
        }
    }
    let mut stack = col().w_full();
    for line in &lines {
        let content = rich_text(line, " ", T::BODY, p);
        stack = stack.child(if header { content.color(p.text_muted) } else { content });
    }
    stack
}
fn menu_panel<S: 'static>(p:&Pal,lens:fn(&mut S)->EditorMut<'_>, items:&[(&str,&'static str)]) -> El {
    let mut panel=notion_ui::widgets::popover(p).key("table-context-menu").absolute(0.0,24.0).w(200.0).raise()
        // Click outside (or Esc) dismisses the menu, like the block menu.
        .modal_tx(true, move |s: &mut S, tx| { lens(s).editor.table_menu = None; tx.instant(); });
    for (label,choice) in items {let choice=*choice; panel=panel.child(row().key(format!("table-action-{choice}")).w_full().h(30.0).px(8.0).items_center().radius(4.0).hover_fill(p.hover)
        .child(text(*label).font(T::CHROME).color(p.text)).cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut S,tx| {crate::table::menu_action(lens(s),choice,tx.clock());tx.focus(format!("editor-scroll-{}",lens(s).editor.page_id()),false);tx.instant();}));}
    panel
}
