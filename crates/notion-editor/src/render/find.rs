//! Find on page (⌘F): every occurrence of a query in the page's text, in document order,
//! the text of closed toggles included (reaching a match there opens them, like a browser
//! opens a closed `<details>`), the highlights the rows paint and how a match is revealed.
use super::*;

/// The key of the current match's highlight: scroll requests centre it.
pub(crate) const FIND_CURRENT: &str = "find-current";

/// One occurrence of the query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Match {
    /// The flattened row whose text holds it (the table, for a cell).
    pub block: String,
    /// A table cell: its row block and column id.
    pub cell: Option<(String, String)>,
    /// Display bytes of the row's (or the cell's) text.
    pub start: usize,
    pub end: usize,
    /// Document order: row, cell, start.
    pos: (usize, usize, usize),
    /// Toggles (and toggle headings) around it, outermost first.
    toggles: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Find {
    pub query: String,
    pub case_sensitive: bool,
    pub matches: Vec<Match>,
    pub current: Option<usize>,
    /// The document revision the matches were found in.
    revision: u64,
}

/// The current match is being scrolled to: `probe` is its text (or cell) element, `row` the
/// virtual row that holds it, mounted first when it is not.
#[derive(Clone, Debug)]
pub(crate) struct Reveal {
    probe: String,
    row: String,
    tries: u8,
}

/// `text` folded for matching (lower case unless `case_sensitive`, no-break spaces as
/// spaces) and, for every folded byte, the byte of `text` it came from (plus the end).
fn fold(text: &str, case_sensitive: bool) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    for (at, c) in text.char_indices() {
        let c = if c == '\u{00a0}' { ' ' } else { c };
        let before = out.len();
        if case_sensitive {
            out.push(c);
        } else {
            out.extend(c.to_lowercase());
        }
        map.extend(std::iter::repeat_n(at, out.len() - before));
    }
    map.push(text.len());
    (out, map)
}

/// Byte ranges of `text` where the (already folded) `needle` occurs, without overlaps.
pub(crate) fn occurrences(text: &str, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let (hay, map) = fold(text, case_sensitive);
    hay.match_indices(needle)
        .filter_map(|(at, found)| {
            let (start, end) = (map[at], map[(at + found.len()).min(map.len() - 1)]);
            (start < end).then_some((start, end))
        })
        .collect()
}

/// Rows whose text the page shows as text (and so can highlight).
fn searchable(index: usize, kind: &str) -> bool {
    index == 0 || (kind != "equation" && text_view::is_text_kind(kind)) || matches!(kind, "page" | "link_to_page" | "alias")
}

/// Every match of `query` on the page, toggles open or not.
fn search(editor: &Editor, records: &RecordMap, query: &str, case_sensitive: bool) -> Vec<Match> {
    let needle = fold(query, case_sensitive).0;
    if needle.is_empty() {
        return Vec::new();
    }
    let mut rows = flatten_with(records, &editor.page_id, &FxHashSet::default(), true);
    let mut out: Vec<Match> = Vec::new();
    let mut around: Vec<(String, usize)> = Vec::new();
    for (index, row) in rows.iter_mut().enumerate() {
        around.retain(|(_, end)| *end > index);
        let toggles: Vec<String> = around.iter().map(|(id, _)| id.clone()).collect();
        apply_mention_labels(row, &editor.mention_labels);
        // A synced block shown twice on the page is one text: count it once.
        let seen = |out: &Vec<Match>, id: &str| out.iter().any(|m| m.block == id && m.pos.0 != index);
        if let Some(table) = &row.table {
            for (cell_index, (row_id, column, cell)) in table
                .rows
                .iter()
                .flat_map(|(row_id, cells)| cells.iter().zip(&table.columns).map(move |(cell, (col, _))| (row_id, col, cell)))
                .enumerate()
            {
                let content: String = cell.iter().map(|s| s.text.as_str()).collect();
                for (start, end) in occurrences(&content, &needle, case_sensitive) {
                    out.push(Match {
                        block: row.id.clone(),
                        cell: Some((row_id.clone(), column.clone())),
                        start,
                        end,
                        pos: (index, cell_index, start),
                        toggles: toggles.clone(),
                    });
                }
            }
        } else if searchable(index, &row.kind) && !seen(&out, &row.id) {
            let content: String = row.segments.iter().map(|s| s.text.as_str()).collect();
            for (start, end) in occurrences(&content, &needle, case_sensitive) {
                out.push(Match { block: row.id.clone(), cell: None, start, end, pos: (index, 0, start), toggles: toggles.clone() });
            }
        }
        if let Some(end) = row.toggle_end {
            around.push((row.id.clone(), end));
        }
    }
    out
}

impl Find {
    /// Finds the matches again when the page changed since; the current match stays the
    /// same occurrence, or the next one when it is gone.
    pub(crate) fn refresh(&mut self, editor: &Editor, records: &RecordMap) {
        let revision = editor.document_revision.get();
        if revision == self.revision {
            return;
        }
        let was = self.current.and_then(|i| self.matches.get(i)).map(|m| m.pos);
        self.matches = search(editor, records, &self.query, self.case_sensitive);
        self.revision = revision;
        self.current = pick(&self.matches, was);
    }
}

/// The first match at or after `from` (wrapping to the first), none when there are none.
fn pick(matches: &[Match], from: Option<(usize, usize, usize)>) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(from.and_then(|from| matches.iter().position(|m| m.pos >= from)).unwrap_or(0))
}

/// A new query (or case setting): the matches, the current one the first at or after the
/// previous current match, else after the caret, else the first on the page.
pub(crate) fn set_query(editor: &Editor, records: &RecordMap, previous: Option<&Find>, query: &str, case_sensitive: bool) -> Find {
    let matches = search(editor, records, query, case_sensitive);
    let from = previous
        .and_then(|f| f.current.and_then(|i| f.matches.get(i)))
        .map(|m| m.pos)
        .or_else(|| {
            let (block, focus) = match editor.selection.as_ref()? {
                Selection::Text { block, anchor, focus } => (block, (*anchor).min(*focus)),
                Selection::Cross { focus_block, focus, .. } => (focus_block, *focus),
                Selection::Blocks(ids) => (ids.first()?, 0),
            };
            let rows = flatten_with(records, &editor.page_id, &FxHashSet::default(), true);
            let index = rows.iter().position(|r| &r.id == block)?;
            Some((index, 0, display_offset(editor, records, block, focus)))
        });
    let current = pick(&matches, from);
    Find {
        query: query.to_owned(),
        case_sensitive,
        matches,
        current,
        revision: editor.document_revision.get(),
    }
}

/// How to bring the current match into view: the closed toggles around it to open, and the
/// pending scroll (its text element and the virtual row it sits in once they are open).
pub(crate) fn reveal(editor: &Editor, records: &RecordMap, find: &Find, toggles: &FxHashSet<String>) -> Option<(Vec<String>, Reveal)> {
    let m = find.matches.get(find.current?)?;
    let open: Vec<String> = m.toggles.iter().filter(|id| !toggles.contains(*id)).cloned().collect();
    let mut shown = toggles.clone();
    shown.extend(open.iter().cloned());
    let mut rows = flatten(records, &editor.page_id, &shown);
    if let Some(first) = rows.first_mut() {
        first.kind = "page_title".into();
    }
    let rows: Vec<Rc<Row>> = rows.into_iter().map(Rc::new).collect();
    let index = rows.iter().position(|r| r.id == m.block)?;
    let group = containers::groups(&rows).into_iter().take_while(|&g| g <= index).last().unwrap_or(0);
    let probe = match &m.cell {
        Some((row, column)) => format!("table-cell-{row}-{column}"),
        None => format!("text-{}", m.block),
    };
    Some((open, Reveal { probe, row: rows[group].id.clone(), tries: 0 }))
}

/// Scrolls to a pending reveal: the match is centred when its text is not well inside the
/// page; a row that is not mounted yet is scrolled to first and the match on a later tick.
pub(crate) fn poll_reveal<S: 'static>(editor: &mut Editor, tx: &mut rune::Tx, lens: fn(&mut S) -> EditorMut<'_>) {
    let Some(reveal) = editor.find_reveal.take() else { return };
    let scroller = format!("editor-scroll-{}", editor.page_id);
    let viewport = editor.viewport;
    tx.read_layout(reveal.probe.clone(), move |s: &mut S, rect, tx| match rect {
        Some([_, y, _, h]) => {
            let [_, top, _, height] = viewport;
            // The find bar covers the top of the page; keep clear of it and of the edge fade.
            if y < top + 64.0 || y + h > top + height - 32.0 {
                tx.scroll_center_in(scroller.clone(), FIND_CURRENT);
            }
        }
        None => {
            tx.scroll_center_in(scroller.clone(), reveal.row.clone());
            if reveal.tries < 4 {
                lens(s).editor.find_reveal = Some(Reveal { tries: reveal.tries + 1, ..reveal.clone() });
                tx.request_poll();
            }
        }
    });
}

/// The highlights of one row's text (or of one table cell), current match marked.
pub(super) fn marks(row: &Row, cell: Option<(&str, &str)>, p: &Pal) -> Vec<rune::TextHighlight> {
    row.find
        .iter()
        .filter(|m| m.cell.as_ref().map(|(r, c)| (r.as_str(), c.as_str())) == cell)
        .map(|m| highlight(m.start..m.end, m.current, p))
        .collect()
}

pub(super) fn highlight(range: std::ops::Range<usize>, current: bool, p: &Pal) -> rune::TextHighlight {
    let color = |hex: &str| rune::color::hex(hex).unwrap_or(rune::Color::TRANSPARENT);
    if current {
        rune::TextHighlight::new(range, color(if p.dark { "#E8891C" } else { "#FFB23E" }))
            .color(if p.dark { rune::Color::WHITE } else { p.text })
            .radius(3.0)
            .key(FIND_CURRENT)
    } else {
        rune::TextHighlight::new(range, color(if p.dark { "#E3B22B" } else { "#FBE38E" }).alpha(if p.dark { 0.32 } else { 0.85 }))
            .radius(3.0)
    }
}

/// A row's share of the matches, as painted.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mark {
    pub cell: Option<(String, String)>,
    pub start: usize,
    pub end: usize,
    pub current: bool,
}

/// Hands every row its matches (rows without any keep their shared data).
pub(super) fn apply(rows: &mut Rc<Vec<Rc<Row>>>, find: &Find) {
    if find.matches.is_empty() {
        return;
    }
    let mut by_block: FxHashMap<&str, Vec<Mark>> = FxHashMap::default();
    for (i, m) in find.matches.iter().enumerate() {
        by_block.entry(m.block.as_str()).or_default().push(Mark {
            cell: m.cell.clone(),
            start: m.start,
            end: m.end,
            current: find.current == Some(i),
        });
    }
    for row in Rc::make_mut(rows).iter_mut() {
        if let Some(marks) = by_block.get(row.id.as_str()) {
            Rc::make_mut(row).find = marks.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::occurrences;

    #[test]
    fn occurrences_ignore_case_and_map_back_to_the_text() {
        assert_eq!(occurrences("Über über UBER", "über", false), vec![(0, 5), (6, 11)]);
        assert_eq!(occurrences("Über über", "über", true), vec![(6, 11)]);
        assert_eq!(occurrences("aaaa", "aa", false), vec![(0, 2), (2, 4)]);
        assert_eq!(occurrences("Anna\u{00a0}Muster", "anna m", false), vec![(0, 7)]);
        assert_eq!(occurrences("text", "", false), Vec::<(usize, usize)>::new());
    }
}