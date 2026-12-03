//! Local editing state for one simple-table cell.
use crate::{EditorEffect, EditorMut, input};
use notion_model::{Mark, Segment, actions};
use rune_edit::{Mark as EditMark, MarkRange, TextEdit};

#[derive(Clone, Debug)]
pub(crate) struct Cell { pub table: String, pub row: String, pub col: String, pub edit: TextEdit, extra: Vec<(usize, usize, Mark)>, original: String }
fn to_edit(mark: &Mark) -> Option<EditMark> {
    Some(match mark { Mark::Bold=>EditMark::Bold, Mark::Italic=>EditMark::Italic, Mark::Underline=>EditMark::Underline, Mark::Strikethrough=>EditMark::Strike, Mark::Code=>EditMark::Code, Mark::Link(s)=>EditMark::Link(s.clone()), Mark::Page {..}|Mark::User(_)|Mark::Date(_)=>EditMark::Pill(mark.to_wire().to_string()), _=>return None })
}
fn to_notion(mark: &EditMark) -> Option<Mark> {
    Some(match mark { EditMark::Bold=>Mark::Bold, EditMark::Italic=>Mark::Italic, EditMark::Underline=>Mark::Underline, EditMark::Strike=>Mark::Strikethrough, EditMark::Code=>Mark::Code, EditMark::Link(s)=>Mark::Link(s.clone()), EditMark::Pill(s)=>Mark::from_wire(&serde_json::from_str(s).ok()?), _=>return None })
}
pub(crate) fn open(state: EditorMut<'_>, table: &str, row: &str, col: &str) -> bool {
    if state.env.read_only { return false; }
    input::stop_typing(state.editor);
    let Some(record) = state.records.block(row) else { return false; };
    let parts = notion_model::parse_segments(&record.properties()[col]);
    let mut text = String::new(); let mut marks = Vec::new(); let mut extra = Vec::new();
    for part in parts {
        let start = text.len(); text.push_str(&part.text);
        for mark in &part.marks {
            if let Some(mark) = to_edit(mark) { marks.push(MarkRange::new(start..text.len(), mark)); }
            else { extra.push((start,text.len(),mark.clone())); }
        }
    }
    state.editor.selection = Some(input::Selection::Blocks(vec![table.to_owned()]));
    state.editor.table_range = None;
    state.editor.table_cell = Some(Cell { table:table.into(), row:row.into(), col:col.into(), edit:TextEdit::from_parts(text.clone(), marks, vec![]), extra, original:text });
    state.editor.invalidate_structure();
    true
}
fn segments(cell: &Cell) -> Vec<Segment> {
    let edit = &cell.edit;
    let mut points = vec![0, edit.text.len()];
    for m in edit.marks() { points.extend([m.start, m.end]); }
    for (start,end,_) in &cell.extra { points.extend([*start,*end]); }
    points.sort_unstable(); points.dedup();
    points.windows(2).filter_map(|w| {
        let text = edit.text.get(w[0]..w[1])?; if text.is_empty() { return None; }
        let mut marks: Vec<_> = edit.marks().iter().filter(|m| m.start<=w[0] && m.end>=w[1]).filter_map(|m| to_notion(&m.mark)).collect();
        marks.extend(cell.extra.iter().filter(|(start,end,_)| *start<=w[0] && *end>=w[1]).map(|(_,_,mark)|mark.clone()));
        Some(Segment {text:text.to_owned(),marks})
    }).collect()
}
pub(crate) fn commit(mut state: EditorMut<'_>, now: f64) {
    let Some(cell) = state.editor.table_cell.as_mut() else {return};
    let old = &cell.original; let new = &cell.edit.text;
    let mut prefix = old.bytes().zip(new.bytes()).take_while(|(a,b)|a==b).count();
    while prefix>0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {prefix-=1;}
    let mut suffix = old[prefix..].bytes().rev().zip(new[prefix..].bytes().rev()).take_while(|(a,b)|a==b).count();
    while suffix>0 && (!old.is_char_boundary(old.len()-suffix) || !new.is_char_boundary(new.len()-suffix)) {suffix-=1;}
    let old_end = old.len()-suffix; let new_end = new.len()-suffix;
    let adjust = |at:usize| if at<=prefix {at} else if at>=old_end {new_end+(at-old_end)} else {new_end};
    for (start,end,_) in &mut cell.extra { *start=adjust(*start); *end=adjust(*end); }
    cell.extra.retain(|(a,b,_)|a<b); cell.original = new.clone();
    let (row,col) = (cell.row.clone(),cell.col.clone());
    let value = serde_json::Value::Array(segments(cell).iter().map(Segment::to_wire).collect());
    if state.records.block(&row).is_some_and(|b| b.properties()[&col] == value) { return; }
    match actions::table_set_cell(state.records, &state.env.ctx, &row, &col, value) {
        Ok(action) => { input::apply(&mut state, action, false, now); state.editor.invalidate_structure(); },
        Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}
pub(crate) fn navigate(mut state: EditorMut<'_>, dr: isize, dc: isize, grow: bool, now: f64) -> Option<String> {
    let cell = state.editor.table_cell.clone()?;
    let table = state.records.block(&cell.table)?;
    let mut rows: Vec<_> = table.content_ids().filter(|id| state.records.block(id).is_some_and(|b| b.alive())).map(str::to_owned).collect();
    let cols: Vec<_> = table.format()["table_block_column_order"].as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    if rows.is_empty() || cols.is_empty() {return None;}
    let mut r = rows.iter().position(|x|x==&cell.row)? as isize + dr;
    let mut c = cols.iter().position(|x|x==&cell.col)? as isize + dc;
    if c >= cols.len() as isize { c=0; r+=1; } else if c<0 { c=cols.len() as isize-1; r-=1; }
    if r>=rows.len() as isize && grow && dr>=0 {
        let action = actions::table_add_row(state.records, &state.env.ctx, &cell.table, rows.last().map(String::as_str)).ok()?;
        let id = match &action.caret { notion_model::CaretHint::Blocks(ids)=>ids.first()?.clone(), _=>return None };
        if !input::apply(&mut state, action, true, now) {return None;} rows.push(id);
    }
    if r<0 || r>=rows.len() as isize {return None;}
    let (row,col)=(&rows[r as usize],&cols[c as usize]);
    if open(state, &cell.table, row, col) {Some(format!("table-input-{row}-{col}"))} else {None}
}
#[derive(Clone, Debug)]
pub(crate) struct RangeSel {pub table:String, pub from_row:String, pub from_col:String, pub to_row:String, pub to_col:String}
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn select_range(state: EditorMut<'_>, table:&str, row:&str, col:&str) -> Option<String> {
    let cell=state.editor.table_cell.as_ref().filter(|c|c.table==table)?;
    let key=format!("table-input-{}-{}",cell.row,cell.col);
    state.editor.table_range=Some(RangeSel {table:table.into(),from_row:cell.row.clone(),from_col:cell.col.clone(),to_row:row.into(),to_col:col.into()});
    Some(key)
}
pub(crate) fn contains(range:&RangeSel, rows:&[String], cols:&[String], row:&str,col:&str)->bool {
    let (Some(a),Some(b),Some(r),Some(c),Some(d),Some(e))=(rows.iter().position(|x|x==&range.from_row),rows.iter().position(|x|x==&range.to_row),rows.iter().position(|x|x==row),cols.iter().position(|x|x==&range.from_col),cols.iter().position(|x|x==&range.to_col),cols.iter().position(|x|x==col)) else{return false};
    (a.min(b)..=a.max(b)).contains(&r) && (c.min(d)..=c.max(d)).contains(&e)
}
fn grid(state:&EditorMut<'_>, table:&str)->Option<(Vec<String>,Vec<String>)> {
    let t=state.records.block(table)?;
    Some((t.content_ids().map(str::to_owned).collect(),t.format()["table_block_column_order"].as_array()?.iter().filter_map(|v|v.as_str().map(str::to_owned)).collect()))
}
fn escape(s:&str)->String {s.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;")}
pub(crate) fn copy(state:EditorMut<'_>) -> Option<rune::ClipboardContent> {
    let range=state.editor.table_range.as_ref()?; let (rows,cols)=grid(&state,&range.table)?;
    let mut lines=Vec::new();let mut html=String::from("<table>");
    for row in &rows {
        let mut cells=Vec::new(); let mut h=String::new();
        for col in &cols {if !contains(range,&rows,&cols,row,col) {continue;}
            let b=state.records.block(row)?;
            let value=notion_model::parse_segments(&b.properties()[col]).iter().map(|s|s.text.as_str()).collect::<String>();
            h.push_str(&format!("<td>{}</td>",escape(&value))); cells.push(value);
        }
        if !cells.is_empty() {lines.push(cells.join("\t"));html.push_str(&format!("<tr>{h}</tr>"));}
    }
    html.push_str("</table>"); Some(rune::ClipboardContent::new(lines.join("\n")).with_html(html))
}
pub(crate) fn paste(mut state:EditorMut<'_>, value:&str, now:f64)->bool {
    if !value.contains('\t') && !value.contains('\n') {return false;}
    let Some(cell)=state.editor.table_cell.clone() else{return false};
    let Some((mut rows,mut cols))=grid(&state,&cell.table) else{return false};
    let Some(mut r)=rows.iter().position(|id|id==&cell.row) else{return false};
    let Some(mut c)=cols.iter().position(|id|id==&cell.col) else{return false};
    if let Some(range)=state.editor.table_range.as_ref().filter(|range|range.table==cell.table) {
        if let (Some(other_r),Some(other_c))=(rows.iter().position(|id|id==&range.to_row),cols.iter().position(|id|id==&range.to_col)) {r=r.min(other_r);c=c.min(other_c);}
    }
    let matrix:Vec<Vec<&str>>=value.trim_end_matches('\n').split('\n').map(|s|s.trim_end_matches('\r').split('\t').collect()).collect();
    let mut staged=state.records.clone(); let mut txs=Vec::new(); let mut inverse=Vec::new();
    let result: notion_model::Result<()> = (|| {
    while rows.len() < r + matrix.len() {
        let a=actions::table_add_row(&staged,&state.env.ctx,&cell.table,rows.last().map(String::as_str))?;
        let id=match &a.caret {notion_model::CaretHint::Blocks(ids)=>ids.first().cloned(),_=>None}.ok_or(notion_model::ModelError::Unavailable("new table row missing"))?;
        stage(&mut staged,a,&mut txs,&mut inverse)?;rows.push(id);
    }
    let required=c+matrix.iter().map(Vec::len).max().unwrap_or(0);
    while cols.len() < required {
        let a=actions::table_add_column(&staged,&state.env.ctx,&cell.table,cols.len())?;
        stage(&mut staged,a,&mut txs,&mut inverse)?;
        cols=staged.block(&cell.table).unwrap().format()["table_block_column_order"].as_array().unwrap().iter().filter_map(|v|v.as_str().map(str::to_owned)).collect();
    }
    for (i,line) in matrix.iter().enumerate() {for (j,text) in line.iter().enumerate() {
        let value=if text.is_empty() {serde_json::json!([])} else {serde_json::json!([[text]])};
        let a=actions::table_set_cell(&staged,&state.env.ctx,&rows[r+i],&cols[c+j],value)?;
        stage(&mut staged,a,&mut txs,&mut inverse)?;
    }}
    Ok(()) })();
    if let Err(error)=result {state.editor.effects.push(EditorEffect::Toast(error.to_string()));return true;}
    if txs.is_empty(){return true;}
    let first=txs.remove(0);
    let action=notion_model::Action {transaction:first,follow_up:txs,inverse,caret:notion_model::CaretHint::Keep};
    if input::apply(&mut state,action,true,now) { let table=cell.table.clone();let row=cell.row.clone();let col=cell.col.clone();open(state,&table,&row,&col); }
    true
}
fn stage(map:&mut notion_model::RecordMap, action:notion_model::Action, txs:&mut Vec<notion_model::Transaction>, inverse:&mut Vec<notion_model::Operation>) -> notion_model::Result<()> {
    action.apply(map)?; txs.extend(action.transactions().cloned()); let mut ops=action.inverse; ops.append(inverse); *inverse=ops; Ok(())
}
// ---------------------------------------------------------------------------
// Confluence-style table editing: rails, selections, menus, keyboard, drags.
// ---------------------------------------------------------------------------

/// What a table menu was opened on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuKind { Row(String), Col(String), Table, Cell { row: String, col: String } }
#[derive(Clone, Debug)]
pub(crate) struct Menu { pub table: String, pub kind: MenuKind, pub danger: Option<Danger> }
/// The part a hovered destructive menu item would remove, tinted red as a preview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Danger { Row, Col, Table, Cells }
impl Menu {
    pub(crate) fn row(&self) -> Option<&str> { match &self.kind { MenuKind::Row(r) | MenuKind::Cell { row: r, .. } => Some(r), _ => None } }
    pub(crate) fn col(&self) -> Option<&str> { match &self.kind { MenuKind::Col(c) | MenuKind::Cell { col: c, .. } => Some(c), _ => None } }
}
/// A column border being dragged: how far it moved (drawn live, saved on release). The
/// column right of it gives up what this one gains, so the table keeps the page width.
#[derive(Clone, Debug)]
pub(crate) struct Resize { pub table: String, pub col: String, pub dx: f32 }
/// A row or column being dragged by its rail to a new position.
#[derive(Clone, Debug)]
pub(crate) struct Moving { pub table: String, pub row: bool, pub id: String, pub to: usize }

pub(crate) fn grid_of(records: &notion_model::RecordMap, table: &str) -> Option<(Vec<String>, Vec<String>)> {
    let t = records.block(table)?;
    Some((
        t.content_ids().filter(|id| records.block(id).is_some_and(|b| b.alive())).map(str::to_owned).collect(),
        t.format()["table_block_column_order"].as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
    ))
}
fn cell_text(records: &notion_model::RecordMap, row: &str, col: &str) -> String {
    records.block(row).map(|b| notion_model::parse_segments(&b.properties()[col]).iter().map(|s| s.text.as_str()).collect()).unwrap_or_default()
}
/// The cell a `table-cell-{row}-{col}` / `table-input-{row}-{col}` key names.
pub(crate) fn parse_cell_key(key: &str, rows: &[String], cols: &[String]) -> Option<(String, String)> {
    let rest = key.strip_prefix("table-cell-").or_else(|| key.strip_prefix("table-input-"))?;
    for row in rows {
        if let Some(col) = rest.strip_prefix(row.as_str()).and_then(|r| r.strip_prefix('-')) {
            if cols.iter().any(|c| c == col) { return Some((row.clone(), col.to_owned())); }
        }
    }
    None
}
/// Bounds of the selected range as (row from..=to, col from..=to), if it belongs to `table`.
pub(crate) fn range_bounds(range: &RangeSel, rows: &[String], cols: &[String]) -> Option<((usize, usize), (usize, usize))> {
    let a = rows.iter().position(|x| x == &range.from_row)?; let b = rows.iter().position(|x| x == &range.to_row)?;
    let c = cols.iter().position(|x| x == &range.from_col)?; let d = cols.iter().position(|x| x == &range.to_col)?;
    Some(((a.min(b), a.max(b)), (c.min(d), c.max(d))))
}
/// Open the anchor cell and select from it to the far corner.
fn select(mut state: EditorMut<'_>, table: &str, from: (&str, &str), to: (&str, &str)) -> Option<String> {
    if !open(state.reborrow(), table, from.0, from.1) { return None; }
    state.editor.table_range = Some(RangeSel { table: table.into(), from_row: from.0.into(), from_col: from.1.into(), to_row: to.0.into(), to_col: to.1.into() });
    if let Some(cell) = state.editor.table_cell.as_mut() { let end = cell.edit.text.len(); cell.edit.anchor = end; cell.edit.focus = end; }
    Some(format!("table-input-{}-{}", from.0, from.1))
}
pub(crate) fn select_row(state: EditorMut<'_>, table: &str, row: &str) -> Option<String> {
    let (_, cols) = grid_of(state.records, table)?;
    let (first, last) = (cols.first()?.clone(), cols.last()?.clone());
    select(state, table, (row, &first), (row, &last))
}
pub(crate) fn select_col(state: EditorMut<'_>, table: &str, col: &str) -> Option<String> {
    let (rows, _) = grid_of(state.records, table)?;
    let (first, last) = (rows.first()?.clone(), rows.last()?.clone());
    select(state, table, (&first, col), (&last, col))
}
pub(crate) fn select_all(state: EditorMut<'_>, table: &str) -> Option<String> {
    let (rows, cols) = grid_of(state.records, table)?;
    let (r0, r1, c0, c1) = (rows.first()?.clone(), rows.last()?.clone(), cols.first()?.clone(), cols.last()?.clone());
    select(state, table, (&r0, &c0), (&r1, &c1))
}
/// Set the moving end of the range (a mouse drag or shift-click), keeping the anchor cell.
pub(crate) fn drag_to(state: EditorMut<'_>, table: &str, row: &str, col: &str) {
    let Some(cell) = state.editor.table_cell.as_ref().filter(|c| c.table == table) else { return };
    if cell.row == row && cell.col == col && state.editor.table_range.is_none() { return; }
    let range = RangeSel { table: table.into(), from_row: cell.row.clone(), from_col: cell.col.clone(), to_row: row.into(), to_col: col.into() };
    state.editor.table_range = Some(range);
}
/// Shift+arrow: grow or shrink the range from its moving end.
pub(crate) fn extend(state: EditorMut<'_>, dr: isize, dc: isize) -> bool {
    let Some(cell) = state.editor.table_cell.clone() else { return false };
    let Some((rows, cols)) = grid_of(state.records, &cell.table) else { return false };
    let (to_row, to_col) = state.editor.table_range.as_ref().filter(|r| r.table == cell.table)
        .map(|r| (r.to_row.clone(), r.to_col.clone())).unwrap_or((cell.row.clone(), cell.col.clone()));
    let (Some(r), Some(c)) = (rows.iter().position(|x| *x == to_row), cols.iter().position(|x| *x == to_col)) else { return false };
    let r = (r as isize + dr).clamp(0, rows.len() as isize - 1) as usize;
    let c = (c as isize + dc).clamp(0, cols.len() as isize - 1) as usize;
    state.editor.table_range = Some(RangeSel { table: cell.table.clone(), from_row: cell.row.clone(), from_col: cell.col.clone(), to_row: rows[r].clone(), to_col: cols[c].clone() });
    true
}
/// More than the anchor cell is selected.
pub(crate) fn multi(state: &EditorMut<'_>) -> bool {
    let (Some(cell), Some(range)) = (&state.editor.table_cell, &state.editor.table_range) else { return false };
    range.table == cell.table && !(range.from_row == range.to_row && range.from_col == range.to_col)
}
/// Every cell of the range, row by row.
fn range_cells(state: &EditorMut<'_>) -> Vec<(String, String)> {
    let Some(range) = state.editor.table_range.as_ref() else { return Vec::new() };
    let Some((rows, cols)) = grid_of(state.records, &range.table) else { return Vec::new() };
    let Some(((r0, r1), (c0, c1))) = range_bounds(range, &rows, &cols) else { return Vec::new() };
    (r0..=r1).flat_map(|r| (c0..=c1).map({ let rows = &rows; let cols = &cols; move |c| (rows[r].clone(), cols[c].clone()) })).collect()
}
/// Run several table actions as one undo step, each built on the result of the last.
fn batch(mut state: EditorMut<'_>, build: impl FnOnce(&mut notion_model::RecordMap, &EditorMut<'_>, &mut Vec<notion_model::Transaction>, &mut Vec<notion_model::Operation>) -> notion_model::Result<()>, now: f64) -> bool {
    let mut staged = state.records.clone(); let mut txs = Vec::new(); let mut inverse = Vec::new();
    if let Err(error) = build(&mut staged, &state, &mut txs, &mut inverse) {
        state.editor.effects.push(EditorEffect::Toast(error.to_string())); return false;
    }
    if txs.is_empty() { return false; }
    let first = txs.remove(0);
    let action = notion_model::Action { transaction: first, follow_up: txs, inverse, caret: notion_model::CaretHint::Keep };
    input::apply(&mut state, action, true, now)
}
/// Empty every selected cell (Backspace/Delete on a range, Cut, "Clear contents").
pub(crate) fn clear_cells(mut state: EditorMut<'_>, cells: &[(String, String)], now: f64) -> bool {
    let cells: Vec<_> = cells.iter().filter(|(r, c)| !cell_text(state.records, r, c).is_empty()).cloned().collect();
    let done = batch(state.reborrow(), |staged, state, txs, inverse| {
        for (row, col) in &cells {
            let a = actions::table_set_cell(staged, &state.env.ctx, row, col, serde_json::json!([]))?;
            stage(staged, a, txs, inverse)?;
        }
        Ok(())
    }, now);
    if let Some(cell) = state.editor.table_cell.clone() {
        let range = state.editor.table_range.take();
        open(state.reborrow(), &cell.table, &cell.row, &cell.col);
        state.editor.table_range = range;
    }
    done
}
pub(crate) fn clear_range(state: EditorMut<'_>, now: f64) -> bool {
    let cells = range_cells(&state);
    clear_cells(state, &cells, now)
}
/// Insert a row at a zero-based position and put the caret in its first cell.
pub(crate) fn insert_row_at(mut state: EditorMut<'_>, table: &str, index: usize, col: Option<&str>, now: f64) -> Option<String> {
    if state.env.read_only { return None; }
    let (rows, cols) = grid_of(state.records, table)?;
    let after = index.checked_sub(1).and_then(|i| rows.get(i)).cloned();
    let action = match actions::table_add_row(state.records, &state.env.ctx, table, after.as_deref()) {
        Ok(a) => a, Err(e) => { state.editor.effects.push(EditorEffect::Toast(e.to_string())); return None; }
    };
    let id = match &action.caret { notion_model::CaretHint::Blocks(ids) => ids.first()?.clone(), _ => return None };
    state.editor.table_cell = None; state.editor.table_range = None;
    if !input::apply(&mut state, action, true, now) { return None; }
    state.editor.table_menu = None;
    let col = col.filter(|c| cols.iter().any(|x| x == c)).map(str::to_owned).or_else(|| cols.first().cloned())?;
    open(state, table, &id, &col).then(|| format!("table-input-{id}-{col}"))
}
/// Insert a column at a zero-based position and put the caret in its top cell.
pub(crate) fn insert_col_at(mut state: EditorMut<'_>, table: &str, index: usize, row: Option<&str>, now: f64) -> Option<String> {
    if state.env.read_only { return None; }
    let (rows, before) = grid_of(state.records, table)?;
    let action = match actions::table_add_column(state.records, &state.env.ctx, table, index) {
        Ok(a) => a, Err(e) => { state.editor.effects.push(EditorEffect::Toast(e.to_string())); return None; }
    };
    state.editor.table_cell = None; state.editor.table_range = None; state.editor.table_menu = None;
    if !input::apply(&mut state, action, true, now) { return None; }
    let (_, after) = grid_of(state.records, table)?;
    let col = after.into_iter().find(|c| !before.contains(c))?;
    let row = row.filter(|r| rows.iter().any(|x| x == r)).map(str::to_owned).or_else(|| rows.first().cloned())?;
    open(state, table, &row, &col).then(|| format!("table-input-{row}-{col}"))
}
/// Move a row or column one step (keyboard) or to an index (rail drag), keeping the caret.
pub(crate) fn move_to(mut state: EditorMut<'_>, table: &str, row: bool, id: &str, to: usize, now: f64) -> bool {
    if state.env.read_only { return false; }
    let Some((rows, cols)) = grid_of(state.records, table) else { return false };
    if (if row { &rows } else { &cols }).iter().position(|x| x == id) == Some(to) { return false; }
    let result = if row { actions::table_move_row(state.records, &state.env.ctx, table, id, to) } else { actions::table_move_column(state.records, &state.env.ctx, table, id, to) };
    let action = match result { Ok(a) => a, Err(e) => { state.editor.effects.push(EditorEffect::Toast(e.to_string())); return false; } };
    let cell = state.editor.table_cell.clone(); let range = state.editor.table_range.clone();
    let done = input::apply(&mut state, action, true, now);
    if let Some(cell) = cell { open(state.reborrow(), &cell.table, &cell.row, &cell.col); state.editor.table_range = range; }
    done
}
pub(crate) fn move_step(state: EditorMut<'_>, row: bool, delta: isize, now: f64) -> bool {
    let Some(cell) = state.editor.table_cell.clone() else { return false };
    let Some((rows, cols)) = grid_of(state.records, &cell.table) else { return false };
    let (list, id) = if row { (&rows, &cell.row) } else { (&cols, &cell.col) };
    let Some(i) = list.iter().position(|x| x == id) else { return false };
    let to = i as isize + delta;
    if to < 0 || to >= list.len() as isize { return false; }
    move_to(state, &cell.table, row, id, to as usize, now)
}
/// Sort the body rows by one column (numbers by value, text case-insensitively);
/// a header row stays on top.
pub(crate) fn sort(mut state: EditorMut<'_>, table: &str, col: &str, descending: bool, now: f64) -> bool {
    let Some((rows, _)) = grid_of(state.records, table) else { return false };
    let header = state.records.block(table).is_some_and(|t| t.format()["table_block_column_header"].as_bool().unwrap_or(false));
    let skip = usize::from(header && !rows.is_empty());
    let mut body: Vec<(String, String)> = rows[skip..].iter().map(|r| (r.clone(), cell_text(state.records, r, col))).collect();
    body.sort_by(|(_, a), (_, b)| {
        let ord = match (a.trim().replace(['\'', ','], "").parse::<f64>(), b.trim().replace(['\'', ','], "").parse::<f64>()) {
            (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
            _ => match (a.is_empty(), b.is_empty()) {
                (true, false) => return std::cmp::Ordering::Greater,
                (false, true) => return std::cmp::Ordering::Less,
                _ => a.to_lowercase().cmp(&b.to_lowercase()),
            },
        };
        if descending { ord.reverse() } else { ord }
    });
    let order: Vec<String> = rows[..skip].iter().cloned().chain(body.into_iter().map(|(r, _)| r)).collect();
    if order == rows { return false; }
    match actions::table_reorder_rows(state.records, &state.env.ctx, table, &order) {
        Ok(action) => input::apply(&mut state, action, true, now),
        Err(e) => { state.editor.effects.push(EditorEffect::Toast(e.to_string())); false }
    }
}
/// Give every column the same width, keeping the table's total width.
pub(crate) fn distribute(mut state: EditorMut<'_>, table: &str, now: f64) -> bool {
    let Some(t) = state.records.block(table) else { return false };
    let format = t.format();
    let Some((_, cols)) = grid_of(state.records, table) else { return false };
    if cols.is_empty() { return false; }
    let widths: Vec<f64> = cols.iter().map(|c| format["table_block_column_format"][c]["width"].as_f64().unwrap_or(240.0)).collect();
    let each = (widths.iter().sum::<f64>() / cols.len() as f64).round();
    let all: Vec<(String, f64)> = cols.iter().map(|c| (c.clone(), each)).collect();
    match actions::table_set_widths(state.records, &state.env.ctx, table, &all) {
        Ok(action) => input::apply(&mut state, action, true, now),
        Err(e) => { state.editor.effects.push(EditorEffect::Toast(e.to_string())); false }
    }
}
/// The rows or columns a menu acts on: the selected ones when the menu's own row/column is
/// part of a multi-row/column selection, else just that one.
fn targets(state: &EditorMut<'_>, menu: &Menu, rows_axis: bool) -> Vec<String> {
    let Some((rows, cols)) = grid_of(state.records, &menu.table) else { return Vec::new() };
    let own = if rows_axis { menu.row() } else { menu.col() };
    if let Some(((r0, r1), (c0, c1))) = state.editor.table_range.as_ref().filter(|r| r.table == menu.table).and_then(|r| range_bounds(r, &rows, &cols)) {
        let picked: Vec<String> = if rows_axis { rows[r0..=r1].to_vec() } else { cols[c0..=c1].to_vec() };
        if own.is_none_or(|o| picked.iter().any(|p| p == o)) { return picked; }
    }
    own.map(|o| vec![o.to_owned()]).unwrap_or_default()
}
/// Run a menu choice. Returns the key to focus afterwards (a cell input) if any.
pub(crate) fn menu_action(mut state: EditorMut<'_>, choice: &str, now: f64) -> Option<String> {
    let menu = state.editor.table_menu.take()?;
    if state.env.read_only { return None; }
    let table = state.records.block(&menu.table)?;
    let (rows, cols) = grid_of(state.records, &menu.table)?;
    let format = table.format().clone();
    let row_i = menu.row().and_then(|r| rows.iter().position(|x| x == r));
    let col_i = menu.col().and_then(|c| cols.iter().position(|x| x == c));
    let focus_back = |state: EditorMut<'_>| state.editor.table_cell.as_ref().map(|c| format!("table-input-{}-{}", c.row, c.col));
    match choice {
        "above" | "below" => { let i = row_i?; insert_row_at(state, &menu.table, i + usize::from(choice == "below"), menu.col(), now) }
        "left" | "right" => { let i = col_i?; insert_col_at(state, &menu.table, i + usize::from(choice == "right"), menu.row(), now) }
        "move-up" | "move-down" => { let r = menu.row()?.to_owned(); let i = row_i? as isize + if choice == "move-up" { -1 } else { 1 }; if i >= 0 { move_to(state.reborrow(), &menu.table, true, &r, i as usize, now); } focus_back(state) }
        "move-left" | "move-right" => { let c = menu.col()?.to_owned(); let i = col_i? as isize + if choice == "move-left" { -1 } else { 1 }; if i >= 0 { move_to(state.reborrow(), &menu.table, false, &c, i as usize, now); } focus_back(state) }
        "duplicate-row" => {
            let action = actions::table_duplicate_row(state.records, &state.env.ctx, &menu.table, menu.row()?);
            match action { Ok(a) => { input::apply(&mut state, a, true, now); } Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())) }
            focus_back(state)
        }
        "clear" => {
            let cells: Vec<(String, String)> = match &menu.kind {
                MenuKind::Row(_) | MenuKind::Col(_) | MenuKind::Table if state.editor.table_range.as_ref().is_some_and(|r| r.table == menu.table) => range_cells(&state),
                MenuKind::Row(r) => cols.iter().map(|c| (r.clone(), c.clone())).collect(),
                MenuKind::Col(c) => rows.iter().map(|r| (r.clone(), c.clone())).collect(),
                MenuKind::Table => rows.iter().flat_map(|r| cols.iter().map(move |c| (r.clone(), c.clone()))).collect(),
                MenuKind::Cell { .. } if multi(&state) => range_cells(&state),
                MenuKind::Cell { row, col } => vec![(row.clone(), col.clone())],
            };
            clear_cells(state.reborrow(), &cells, now); focus_back(state)
        }
        "delete-row" => {
            let doomed = targets(&state, &menu, true);
            if doomed.len() >= rows.len() { crate::gutter::delete(state.reborrow(), &menu.table, now); state.editor.table_cell = None; state.editor.table_range = None; return None; }
            state.editor.table_cell = None; state.editor.table_range = None;
            state.editor.selection = Some(input::Selection::Blocks(vec![menu.table.clone()]));
            batch(state, |staged, state, txs, inverse| { for r in &doomed { let a = actions::table_delete_row(staged, &state.env.ctx, &menu.table, r)?; stage(staged, a, txs, inverse)?; } Ok(()) }, now);
            None
        }
        "delete-col" => {
            let doomed = targets(&state, &menu, false);
            if doomed.len() >= cols.len() { crate::gutter::delete(state.reborrow(), &menu.table, now); state.editor.table_cell = None; state.editor.table_range = None; return None; }
            state.editor.table_cell = None; state.editor.table_range = None;
            state.editor.selection = Some(input::Selection::Blocks(vec![menu.table.clone()]));
            batch(state, |staged, state, txs, inverse| { for c in &doomed { let a = actions::table_delete_column(staged, &state.env.ctx, &menu.table, c)?; stage(staged, a, txs, inverse)?; } Ok(()) }, now);
            None
        }
        "delete-table" => { state.editor.table_cell = None; state.editor.table_range = None; crate::gutter::delete(state, &menu.table, now); None }
        "header-row" | "header-col" => {
            let row_header = choice == "header-col";
            let key = if row_header { "table_block_row_header" } else { "table_block_column_header" };
            let enabled = !format[key].as_bool().unwrap_or(false);
            match actions::table_header(state.records, &state.env.ctx, &menu.table, row_header, enabled) {
                Ok(a) => { input::apply(&mut state, a, true, now); } Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string()))
            }
            focus_back(state)
        }
        "sort-asc" | "sort-desc" => { sort(state.reborrow(), &menu.table, menu.col()?, choice == "sort-desc", now); focus_back(state) }
        "distribute" => { distribute(state.reborrow(), &menu.table, now); focus_back(state) }
        _ => None,
    }
}
/// Live column resize while dragging; release saves both columns' widths. Widths are in
/// drawn points; `factor` converts stored widths to drawn ones.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resize_drag(mut state: EditorMut<'_>, table: &str, left: (&str, f32), right: (&str, f32), factor: f32, dx: f32, phase: rune::Phase, cancelled: bool, now: f64) -> bool {
    const MIN: f32 = 64.0;
    let dx = dx.clamp(MIN - left.1, right.1 - MIN);
    match phase {
        rune::Phase::Down | rune::Phase::Move => { state.editor.table_resize = Some(Resize { table: table.into(), col: left.0.into(), dx: if matches!(phase, rune::Phase::Down) { 0.0 } else { dx } }); false }
        rune::Phase::Up => {
            state.editor.table_resize = None;
            if cancelled || dx.abs() <= 1.0 || factor <= 0.0 { return false; }
            let cell = state.editor.table_cell.clone(); let range = state.editor.table_range.clone();
            let widths = [(left.0.to_owned(), ((left.1 + dx) / factor).round() as f64), (right.0.to_owned(), ((right.1 - dx) / factor).round() as f64)];
            state.editor.table_cell = None;
            match actions::table_set_widths(state.records, &state.env.ctx, table, &widths) {
                Ok(action) => { input::apply(&mut state, action, true, now); }
                Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
            }
            if let Some(cell) = cell { open(state.reborrow(), &cell.table, &cell.row, &cell.col); state.editor.table_range = range; return true; }
            state.editor.selection = Some(input::Selection::Blocks(vec![table.to_owned()]));
            false
        }
    }
}
/// Turn the header row (or header column) on or off, keeping the caret where it is.
pub(crate) fn toggle_header(mut state: EditorMut<'_>, table: &str, column: bool, now: f64) {
    if state.env.read_only { return; }
    let key = if column { "table_block_row_header" } else { "table_block_column_header" };
    let enabled = !state.records.block(table).is_some_and(|t| t.format()[key].as_bool().unwrap_or(false));
    match actions::table_header(state.records, &state.env.ctx, table, column, enabled) {
        Ok(a) => { input::apply(&mut state, a, true, now); }
        Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}
/// Keys inside a table cell. Returns whether the key was handled.
pub(crate) fn key(s_lens: EditorMut<'_>, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    use rune::Key;
    let mut state = s_lens;
    let now = tx.clock();
    let Some(cell) = state.editor.table_cell.clone() else { return false };
    let focus = |tx: &mut rune::Tx, state: &EditorMut<'_>| {
        if let Some(c) = &state.editor.table_cell { tx.focus(format!("table-input-{}-{}", c.row, c.col), false); }
        else { tx.focus(format!("editor-scroll-{}", state.editor.page_id()), false); }
        tx.instant();
    };
    let arrow = |k: &Key| match k { Key::Up => Some((-1isize, 0isize)), Key::Down => Some((1, 0)), Key::Left => Some((0, -1)), Key::Right => Some((0, 1)), _ => None };
    if state.editor.table_menu.is_some() && matches!(ev.key, Key::Escape) { state.editor.table_menu = None; tx.instant(); return true; }
    // ⌥⌘ + arrow inserts a row or column next to the caret's cell (and moves into it).
    if ev.mods.cmd && ev.mods.alt && !state.env.read_only {
        if let Some((dr, dc)) = arrow(&ev.key) {
            let Some((rows, cols)) = grid_of(state.records, &cell.table) else { return true };
            let r = rows.iter().position(|x| *x == cell.row).unwrap_or(0); let c = cols.iter().position(|x| *x == cell.col).unwrap_or(0);
            let key = if dr != 0 { insert_row_at(state.reborrow(), &cell.table, r + usize::from(dr > 0), Some(&cell.col), now) }
                else { insert_col_at(state.reborrow(), &cell.table, c + usize::from(dc > 0), Some(&cell.row), now) };
            if let Some(key) = key { tx.focus(key, false); } tx.instant();
            return true;
        }
    }
    // ⌘⇧ + arrow moves the caret's row or column (like moving blocks).
    if ev.mods.cmd && ev.mods.shift && !ev.mods.alt && !state.env.read_only {
        if let Some((dr, dc)) = arrow(&ev.key) {
            move_step(state.reborrow(), dr != 0, if dr != 0 { dr } else { dc }, now);
            focus(tx, &state); return true;
        }
    }
    // Shift + arrow grows the cell selection (left/right once the caret is at the text's edge).
    if ev.mods.shift && !ev.mods.cmd && !ev.mods.alt {
        let at_start = cell.edit.focus == 0; let at_end = cell.edit.focus == cell.edit.text.len();
        let ranged = state.editor.table_range.as_ref().is_some_and(|r| r.table == cell.table);
        let step = match ev.key { Key::Up => Some((-1, 0)), Key::Down => Some((1, 0)), Key::Left if ranged || at_start && cell.edit.anchor == 0 => Some((0, -1)), Key::Right if ranged || at_end && cell.edit.anchor == cell.edit.text.len() => Some((0, 1)), _ => None };
        if let Some((dr, dc)) = step { extend(state.reborrow(), dr, dc); focus(tx, &state); return true; }
    }
    if ev.is_command('a') {
        let all = cell.edit.text.is_empty() || (cell.edit.anchor.min(cell.edit.focus) == 0 && cell.edit.anchor.max(cell.edit.focus) == cell.edit.text.len());
        if all || multi(&state) { if let Some(key) = select_all(state.reborrow(), &cell.table) { tx.focus(key, false); } tx.instant(); return true; }
        return false;
    }
    if multi(&state) {
        match &ev.key {
            Key::Backspace | Key::Delete if !state.env.read_only => { clear_range(state.reborrow(), now); focus(tx, &state); return true; }
            Key::Command('x') if ev.mods.cmd => { if let Some(content) = copy(state.reborrow()) { tx.copy_rich(content); } clear_range(state.reborrow(), now); focus(tx, &state); return true; }
            Key::Escape => { state.editor.table_range = None; tx.instant(); return true; }
            Key::Text(_) if !ev.mods.cmd => { state.editor.table_range = None; }
            Key::Up | Key::Down | Key::Left | Key::Right | Key::Tab | Key::Enter => { state.editor.table_range = None; }
            _ => {}
        }
    }
    let nav = match ev.key {
        Key::Tab => Some((0, if ev.mods.shift { -1 } else { 1 })),
        Key::Enter if !ev.mods.shift && !ev.mods.cmd => Some((1, 0)),
        Key::Up if !ev.mods.cmd => Some((-1, 0)), Key::Down if !ev.mods.cmd => Some((1, 0)),
        Key::Left if !ev.mods.cmd && !ev.mods.alt && cell.edit.focus == 0 && cell.edit.anchor == 0 => Some((0, -1)),
        Key::Right if !ev.mods.cmd && !ev.mods.alt && cell.edit.focus == cell.edit.text.len() && cell.edit.anchor == cell.edit.focus => Some((0, 1)),
        Key::Escape => {
            state.editor.table_cell = None; state.editor.table_range = None;
            state.editor.selection = Some(input::Selection::Blocks(vec![cell.table.clone()]));
            focus(tx, &state); return true;
        }
        _ => None,
    };
    let Some((dr, dc)) = nav else { return false };
    // Enter on the last row adds a row below, like Tab in the last cell.
    let grow = matches!(ev.key, Key::Enter) || dc > 0;
    if let Some(key) = navigate(state.reborrow(), dr, dc, grow, now) { tx.focus(key, false); }
    tx.instant();
    true
}
/// Enter on a selected table block puts the caret in its first cell.
pub(crate) fn enter_table(state: EditorMut<'_>, table: &str) -> Option<String> {
    let (rows, cols) = grid_of(state.records, table)?;
    let (row, col) = (rows.first()?.clone(), cols.first()?.clone());
    open(state, table, &row, &col).then(|| format!("table-input-{row}-{col}"))
}
/// Snapshot of the table editing state the view draws from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ui { pub cell: Option<Cell>, pub menu: Option<Menu>, pub range: Option<RangeSel>, pub resize: Option<Resize>, pub moving: Option<Moving> }
impl Ui {
    /// Memo version of the parts that belong to one table.
    pub(crate) fn version(&self, table: &str) -> String {
        format!("{:?}{:?}{:?}{:?}{:?}",
            self.cell.as_ref().filter(|c| c.table == table), self.menu.as_ref().filter(|c| c.table == table),
            self.range.as_ref().filter(|c| c.table == table), self.resize.as_ref().filter(|c| c.table == table),
            self.moving.as_ref().filter(|c| c.table == table))
    }
}
