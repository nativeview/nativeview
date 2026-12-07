//! Pure, zero-allocation ASCII case-insensitive fuzzy subsequence scorer for command palettes,
//! searchable lists, and quick-jump overlays.

/// Returns `true` when byte index `idx` begins a word boundary inside `bytes` (start of string,
/// immediately after a delimiter, or a `camelCase` lowercase->uppercase transition).
#[inline]
fn is_word_boundary(bytes: &[u8], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = bytes[idx - 1];
    matches!(prev, b' ' | b'-' | b'_' | b':' | b'#' | b'/' | b'.' | b'(' | b'[')
        || (prev.is_ascii_lowercase() && bytes[idx].is_ascii_uppercase())
}

/// Finds the highest-scoring contiguous ASCII case-insensitive substring occurrence of `needle`
/// inside `haystack`, preferring prefix (`pos == 0`) and word-boundary matches over mid-word hits.
fn best_contiguous_match(haystack: &[u8], needle: &[u8]) -> Option<u32> {
    let nlen = needle.len();
    if nlen == 0 || nlen > haystack.len() {
        return None;
    }
    let last_start = haystack.len() - nlen;
    let first = needle[0];
    let mut best: Option<u32> = None;

    for pos in 0..=last_start {
        if !haystack[pos].eq_ignore_ascii_case(&first) {
            continue;
        }
        let mut matched = true;
        for j in 1..nlen {
            if !haystack[pos + j].eq_ignore_ascii_case(&needle[j]) {
                matched = false;
                break;
            }
        }
        if !matched {
            continue;
        }
        let mut score = 200u32.saturating_sub((pos as u32).min(120));
        if pos == 0 {
            score += 60;
        } else if is_word_boundary(haystack, pos) {
            score += 35;
        }
        if haystack.len() == nlen {
            score += 50;
        }
        best = Some(best.map_or(score, |b| b.max(score)));
        if pos == 0 {
            break;
        }
    }
    best
}

/// Deterministic, zero-allocation fuzzy subsequence scorer (ASCII case-insensitive).
///
/// Returns `Some(score)` where higher is better, or `None` when `query` is not an ordered
/// subsequence of `candidate`.
///
/// Scoring favors:
/// 1. Exact matches and prefix matches,
/// 2. Contiguous substring matches (especially at word boundaries),
/// 3. Tight ordered subsequences with word-boundary (`"view board"`, `"camelCase"`, `"foo_bar"`)
///    and consecutive-match bonuses while penalizing wide gaps.
///
/// Performs **zero heap allocations**.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<u32> {
    let q = query.trim_ascii().as_bytes();
    if q.is_empty() {
        return Some(0);
    }
    let c = candidate.as_bytes();
    if q.len() > c.len() {
        return None;
    }

    if let Some(score) = best_contiguous_match(c, q) {
        return Some(score);
    }

    // Evaluate every candidate start matching `q[0]` so a tight word-boundary hit
    // (e.g. "yga" -> "Yoga" in "Layout Engine: Yoga") always outranks a scattered earlier hit.
    let mut best_score: Option<u32> = None;
    let first = q[0];
    for start_ci in 0..=(c.len() - q.len()) {
        if !c[start_ci].eq_ignore_ascii_case(&first) {
            continue;
        }
        let mut qi = 0usize;
        let mut score: i32 = if is_word_boundary(c, start_ci) { 30 } else { 10 };
        let mut consecutive: i32 = 0;
        let mut prev_ci: Option<usize> = None;

        for ci in start_ci..c.len() {
            if c[ci].eq_ignore_ascii_case(&q[qi]) {
                score += 14;
                if qi > 0 && is_word_boundary(c, ci) {
                    score += 18;
                }
                if let Some(prev) = prev_ci {
                    let gap = ci - prev - 1;
                    if gap == 0 {
                        consecutive += 1;
                        score += 12 * consecutive;
                    } else {
                        consecutive = 0;
                        score -= ((gap as i32) * 2).min(24);
                    }
                }
                prev_ci = Some(ci);
                qi += 1;
                if qi == q.len() {
                    break;
                }
            }
        }

        if qi == q.len() {
            let candidate_score = score.max(1) as u32;
            best_score = Some(best_score.map_or(candidate_score, |b| b.max(candidate_score)));
        }
    }

    best_score
}

/// Zero-allocation fuzzy match over two logical fields separated by an implicit space (e.g.
/// `category` + `" "` + `label`), used by `CommandItem::match_score` so cross-field queries like
/// `"view board"` match without allocating a concatenated haystack `String`.
pub(super) fn fuzzy_score_pair(query: &str, left: &str, right: &str) -> Option<u32> {
    let q = query.trim_ascii().as_bytes();
    if q.is_empty() {
        return Some(0);
    }
    let l = left.as_bytes();
    let r = right.as_bytes();
    let total_len = l.len() + 1 + r.len();
    if q.len() > total_len {
        return None;
    }

    let byte_at = |idx: usize| -> u8 {
        if idx < l.len() {
            l[idx]
        } else if idx == l.len() {
            b' '
        } else {
            r[idx - l.len() - 1]
        }
    };
    let is_boundary = |idx: usize| -> bool {
        if idx == 0 {
            return true;
        }
        let prev = byte_at(idx - 1);
        let cur = byte_at(idx);
        matches!(prev, b' ' | b'-' | b'_' | b':' | b'#' | b'/' | b'.' | b'(' | b'[')
            || (prev.is_ascii_lowercase() && cur.is_ascii_uppercase())
    };

    let mut best_score: Option<u32> = None;
    let first = q[0];
    for start_ci in 0..=(total_len - q.len()) {
        if !byte_at(start_ci).eq_ignore_ascii_case(&first) {
            continue;
        }
        let mut qi = 0usize;
        let mut score: i32 = if is_boundary(start_ci) { 30 } else { 10 };
        let mut consecutive: i32 = 0;
        let mut prev_ci: Option<usize> = None;

        for ci in start_ci..total_len {
            if byte_at(ci).eq_ignore_ascii_case(&q[qi]) {
                score += 14;
                if qi > 0 && is_boundary(ci) {
                    score += 18;
                }
                if let Some(prev) = prev_ci {
                    let gap = ci - prev - 1;
                    if gap == 0 {
                        consecutive += 1;
                        score += 12 * consecutive;
                    } else {
                        consecutive = 0;
                        score -= ((gap as i32) * 2).min(24);
                    }
                }
                prev_ci = Some(ci);
                qi += 1;
                if qi == q.len() {
                    break;
                }
            }
        }

        if qi == q.len() {
            let candidate_score = score.max(1) as u32;
            best_score = Some(best_score.map_or(candidate_score, |b| b.max(candidate_score)));
        }
    }

    best_score
}
