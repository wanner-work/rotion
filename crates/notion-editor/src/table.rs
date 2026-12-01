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
pub(crate) fn navigate(mut state: EditorMut<'_>, dr: isize, dc: isize, now: f64) -> Option<String> {
    let cell = state.editor.table_cell.clone()?;
    let table = state.records.block(&cell.table)?;
    let mut rows: Vec<_> = table.content_ids().map(str::to_owned).collect();
    let cols: Vec<_> = table.format()["table_block_column_order"].as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    if rows.is_empty() || cols.is_empty() {return None;}
    let mut r = rows.iter().position(|x|x==&cell.row)? as isize + dr;
    let mut c = cols.iter().position(|x|x==&cell.col)? as isize + dc;
    if c >= cols.len() as isize { c=0; r+=1; } else if c<0 { c=cols.len() as isize-1; r-=1; }
    if r>=rows.len() as isize && dc>0 {
        let action = actions::table_add_row(state.records, &state.env.ctx, &cell.table, rows.last().map(String::as_str)).ok()?;
        let id = match &action.caret { notion_model::CaretHint::Blocks(ids)=>ids.first()?.clone(), _=>return None };
        if !input::apply(&mut state, action, true, now) {return None;} rows.push(id);
    }
    if r<0 || r>=rows.len() as isize {return None;}
    let (row,col)=(&rows[r as usize],&cols[c as usize]);
    if open(state, &cell.table, row, col) {Some(format!("table-input-{row}-{col}"))} else {None}
}
pub(crate) fn add_row(mut state: EditorMut<'_>, table: &str, after: Option<&str>, now: f64) {
    if state.env.read_only {return;}
    match actions::table_add_row(state.records,&state.env.ctx,table,after) {
        Ok(action)=>{input::apply(&mut state,action,true,now);state.editor.table_cell=None;},
        Err(e)=>state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}
pub(crate) fn add_column(mut state: EditorMut<'_>, table: &str, index: usize, now: f64) {
    if state.env.read_only {return;}
    state.editor.table_cell=None;
    state.editor.selection=Some(input::Selection::Blocks(vec![table.to_owned()]));
    match actions::table_add_column(state.records,&state.env.ctx,table,index) {
        Ok(action)=>{input::apply(&mut state,action,true,now);},
        Err(e)=>state.editor.effects.push(EditorEffect::Toast(e.to_string())),
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Menu { pub table: String, pub row: Option<String>, pub col: Option<String> }
pub(crate) fn menu_action(mut state: EditorMut<'_>, choice: &str, now: f64) {
    let Some(menu)=state.editor.table_menu.take() else {return};
    if state.env.read_only {return;}
    state.editor.selection=Some(input::Selection::Blocks(vec![menu.table.clone()]));
    let Some(table)=state.records.block(&menu.table) else {return};
    let rows:Vec<String>=table.content_ids().map(str::to_owned).collect();
    let cols:Vec<String>=table.format()["table_block_column_order"].as_array().into_iter().flatten().filter_map(|v|v.as_str().map(str::to_owned)).collect();
    let result=match choice {
        "above"|"below"=>{ let Some(i)=menu.row.as_ref().and_then(|r|rows.iter().position(|id|id==r)) else{return};
            let after=if choice=="above" {i.checked_sub(1).map(|i|rows[i].as_str())} else {Some(rows[i].as_str())};
            actions::table_add_row(state.records,&state.env.ctx,&menu.table,after) },
        "left"|"right"=>{ let Some(i)=menu.col.as_ref().and_then(|c|cols.iter().position(|id|id==c)) else{return};
            actions::table_add_column(state.records,&state.env.ctx,&menu.table,i+usize::from(choice=="right")) },
        "delete-row"=> {let Some(row)=menu.row.as_deref() else{return}; actions::table_delete_row(state.records,&state.env.ctx,&menu.table,row)},
        "delete-col"=> {let Some(col)=menu.col.as_deref() else{return}; actions::table_delete_column(state.records,&state.env.ctx,&menu.table,col)},
        "header-row"|"header-col"=>{let row_header=choice=="header-col"; let key=if row_header {"table_block_row_header"}else{"table_block_column_header"}; let enabled=!table.format()[key].as_bool().unwrap_or(false); actions::table_header(state.records,&state.env.ctx,&menu.table,row_header,enabled)},
        _=>return,
    };
    match result {Ok(action)=>{state.editor.table_cell=None;input::apply(&mut state,action,true,now);},Err(e)=>state.editor.effects.push(EditorEffect::Toast(e.to_string()))}
}
pub(crate) fn resize(mut state: EditorMut<'_>, table: &str, col: &str, width:f32, now:f64) {
    if state.env.read_only {return;}
    state.editor.table_cell=None;
    state.editor.selection=Some(input::Selection::Blocks(vec![table.to_owned()]));
    match actions::table_resize_column(state.records,&state.env.ctx,table,col,width as f64) {
        Ok(action)=>{input::apply(&mut state,action,true,now);},Err(e)=>state.editor.effects.push(EditorEffect::Toast(e.to_string()))
    }
}
#[derive(Clone, Debug)]
pub(crate) struct RangeSel {pub table:String, pub from_row:String, pub from_col:String, pub to_row:String, pub to_col:String}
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
