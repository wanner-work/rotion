//! Small fuzzy matcher for the quick find palette.
//!
//! Case-insensitive subsequence matching with a score that prefers prefixes,
//! word-boundary hits and consecutive runs, plus the matched ranges so the
//! palette can highlight them.

/// A match result: the score (higher is better) and highlight ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    pub ranges: Vec<(usize, usize)>,
}

/// Scores `query` against `text` (byte offsets in `text`). `None` when the
/// query is not a subsequence of the (lowercased) text. An empty query
/// matches everything with score 0.
pub fn match_query(query: &str, text: &str) -> Option<Match> {
    if query.is_empty() {
        return Some(Match { score: 0, ranges: Vec::new() });
    }
    // Work in chars; ranges are returned as char indices into the text.
    let query: Vec<char> = query.chars().flat_map(|c| c.to_lowercase()).collect();
    let text_chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text_chars.iter().flat_map(|c| c.to_lowercase()).collect();
    // to_lowercase can change the char count; fall back to a whole-string
    // compare when it does (rare: e.g. 'İ').
    if lower.len() != text_chars.len() {
        return whole_fold_match(&query, text, &text_chars);
    }

    let mut ranges = Vec::new();
    let mut score = 0i32;
    let mut qi = 0usize;
    let mut run = 0i32;
    for (index, &c) in lower.iter().enumerate() {
        if qi < query.len() && c == query[qi] {
            run += 1;
            score += 1 + run;
            if index == 0 {
                score += 12; // prefix
            } else {
                let boundary = !lower[index - 1].is_alphanumeric();
                if boundary {
                    score += 6; // word boundary
                }
            }
            ranges.push((index, index + 1));
            qi += 1;
        } else {
            run = 0;
        }
    }
    if qi < query.len() {
        return None;
    }
    // Prefer shorter texts among equally good matches.
    score -= (text_chars.len() as i32) / 8;
    Some(Match { score, ranges })
}

fn whole_fold_match(query: &[char], text: &str, text_chars: &[char]) -> Option<Match> {
    // Exact folded-subsequence over the folded strings; ranges left empty.
    let folded: String = text.chars().flat_map(|c| c.to_lowercase()).collect();
    let folded: Vec<char> = folded.chars().collect();
    let mut qi = 0usize;
    for &c in &folded {
        if qi < query.len() && c == query[qi] {
            qi += 1;
        }
    }
    let matched = qi == query.len();
    matched.then(|| Match {
        score: 10 - (text_chars.len() as i32) / 8,
        ranges: Vec::new(),
    })
}

/// Picks the best hits out of `candidates`, highest score first.
/// Each candidate is (id, title); returns at most `limit` with indices into
/// the input slice preserved.
pub fn ranked<'a>(
    query: &str,
    candidates: impl Iterator<Item = (usize, &'a str)>,
    limit: usize,
) -> Vec<(usize, Match)> {
    let mut hits: Vec<(usize, Match)> = candidates
        .filter_map(|(index, title)| match_query(query, title).map(|m| (index, m)))
        .collect();
    hits.sort_by(|a, b| b.1.score.cmp(&a.1.score).then(a.0.cmp(&b.0)));
    hits.truncate(limit);
    hits
}

#[cfg(test)]
#[path = "fuzzy_tests.rs"]
mod tests;
