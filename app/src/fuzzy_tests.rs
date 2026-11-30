use super::*;

#[test]
fn empty_query_matches_everything() {
    let m = match_query("", "Roadmap").unwrap();
    assert_eq!(m.score, 0);
    assert!(m.ranges.is_empty());
}

#[test]
fn non_matching_query_returns_none() {
    assert!(match_query("zzz", "Roadmap").is_none());
}

#[test]
fn match_is_case_insensitive() {
    assert!(match_query("RM", "roadMap").is_some());
    assert!(match_query("road", "ROADMAP").is_some());
}

#[test]
fn prefix_beats_scattered_match() {
    let prefix = match_query("roa", "Roadmap").unwrap();
    let scattered = match_query("rma", "Roadmap").unwrap();
    assert!(prefix.score > scattered.score);
}

#[test]
fn consecutive_runs_score_higher() {
    let exact = match_query("road", "Roadmap").unwrap();
    let split = match_query("rmp", "Roadmap").unwrap();
    assert!(exact.score > split.score);
    assert_eq!(exact.ranges, vec![(0, 1), (1, 2), (2, 3), (3, 4)]);
}

#[test]
fn word_boundary_beats_mid_word() {
    let boundary = match_query("qf", "Quick find").unwrap();
    let mid = match_query("ui", "Quick find").unwrap();
    assert!(boundary.score > mid.score);
}

#[test]
fn shorter_titles_win_ties() {
    let short = match_query("lab", "Lab").unwrap();
    let long = match_query("lab", "Laboratory notebook").unwrap();
    assert!(short.score > long.score);
}

#[test]
fn ranked_orders_and_truncates() {
    let titles = ["Zebra Roadmap", "Roadmap", "Not a match"];
    let hits = ranked("road", titles.iter().enumerate().map(|(i, t)| (i, *t)), 2);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].0, 1); // "Roadmap" first
    assert_eq!(hits[1].0, 0);
}
