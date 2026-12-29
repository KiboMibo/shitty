//! Fuzzy matcher ported from `lib/shitty/fuzzy.cpp`.
//!
//! Scoring constants and the greedy earliest-match walk are identical to the
//! C++: every occurrence of the query's first byte is tried as a start, each
//! later byte taken as early as it comes, and the best-scoring start wins.
//! Positions are byte offsets into `text` (the C++ works on `u8` too, folding
//! only ASCII case).

const MATCH_POINT: i32 = 16;
const WORD_START: i32 = 24;
const TEXT_START: i32 = 32;
const RUN_BONUS: i32 = 20;
const GAP_PENALTY: i32 = 1;
const LEAD_PENALTY: i32 = 2;
const LEAD_PENALTY_MAX: i32 = 12;

fn fold(c: u8) -> u8 {
    c.to_ascii_lowercase()
}

fn boundary(c: u8) -> bool {
    matches!(c, b'/' | b'-' | b'_' | b'.' | b' ' | b'@' | b':')
}

/// Score of the match starting at `start`, greedily taking each later query
/// byte as early as it comes; -1 when the rest does not fit. `positions`, when
/// given, is cleared and filled with the matched byte offsets.
fn match_from(q: &[u8], t: &[u8], start: usize, mut positions: Option<&mut Vec<usize>>) -> i32 {
    if let Some(p) = positions.as_mut() {
        p.clear();
    }
    let mut score = 0;
    let mut at = start;
    let mut previous: Option<usize> = None;
    for &qc in q {
        while at < t.len() && fold(t[at]) != fold(qc) {
            at += 1;
        }
        if at >= t.len() {
            return -1;
        }
        score += MATCH_POINT;
        if at == 0 {
            score += TEXT_START;
        } else if boundary(t[at - 1]) {
            score += WORD_START;
        }
        if let Some(prev) = previous {
            if at == prev + 1 {
                score += RUN_BONUS;
            } else {
                score -= (at - prev - 1) as i32 * GAP_PENALTY;
            }
        }
        if let Some(p) = positions.as_mut() {
            p.push(at);
        }
        previous = Some(at);
        at += 1;
    }
    let lead = start as i32 * LEAD_PENALTY;
    score -= lead.min(LEAD_PENALTY_MAX);
    score
}

/// Best score and its start byte. Empty query scores 0. Once a start fails to
/// fit, later starts cannot fit either (less room), so the walk stops.
fn best(q: &[u8], t: &[u8]) -> (i32, usize) {
    if q.is_empty() {
        return (0, 0);
    }
    let mut best = -1;
    let mut best_start = 0;
    for start in 0..t.len() {
        if fold(t[start]) != fold(q[0]) {
            continue;
        }
        let score = match_from(q, t, start, None);
        if score < 0 {
            break;
        }
        if score > best {
            best = score;
            best_start = start;
        }
    }
    (best, best_start)
}

/// The match score, or -1 when the query does not fit; 0 for an empty query.
/// Allocates nothing — the hot path for ranking many items.
pub fn score(query: &str, text: &str) -> i32 {
    best(query.as_bytes(), text.as_bytes()).0
}

/// The score together with the matched byte offsets (empty when no fit or the
/// query is empty). Used to draw the highlighted letters of a row's title.
pub fn match_positions(query: &str, text: &str) -> (i32, Vec<usize>) {
    let q = query.as_bytes();
    let t = text.as_bytes();
    let (score, start) = best(q, t);
    let mut positions = Vec::new();
    if score >= 0 {
        match_from(q, t, start, Some(&mut positions));
    }
    (score, positions)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mirrors palette_ut.cpp STD_TEST(ARunAtAWordStartBeatsStrewnLetters).
    #[test]
    fn run_at_word_start_beats_strewn_letters() {
        let (word, at) = match_positions("pro", "api-proxy");
        assert_eq!(at, vec![4, 5, 6]);
        assert_eq!(word, 104);
        let strewn = score("pro", "uplink-rollout");
        // Premise: both match, so the comparison below is meaningful.
        assert!(word > 0 && strewn > 0);
        assert!(word > strewn);
        assert_eq!(score("PRO", "prod"), score("pro", "prod"));
        assert!(score("xyz", "prod") < 0);
        assert_eq!(score("", "prod"), 0);
        // Same run after a boundary vs inside a word: only the word start tells them apart.
        assert!(score("db", "prod-db") > score("db", "prodxdb"));
        // The start of the name beats a later word start.
        assert!(score("db", "db-prod") > score("db", "prod-db"));
    }

    #[test]
    fn concrete_scores() {
        assert_eq!(score("pro", "uplink-rollout"), 85);
        assert_eq!(score("db", "prod-db"), 66);
        assert_eq!(score("db", "db-prod"), 84);
    }

    #[test]
    fn empty_query_has_no_positions() {
        assert_eq!(match_positions("", "prod"), (0, vec![]));
    }

    #[test]
    fn no_fit_returns_minus_one_without_positions() {
        assert_eq!(match_positions("xyz", "prod"), (-1, vec![]));
    }

    #[test]
    fn positions_are_byte_offsets_of_the_best_start() {
        // "pr" wants the second p of "api-proxy" (word start), not the first.
        let (s, at) = match_positions("pr", "api-proxy");
        assert!(s > 0);
        assert_eq!(at, vec![4, 5]);
    }
}
