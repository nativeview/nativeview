//! Pure, zero-allocation Unicode-safe ASCII case-insensitive fuzzy subsequence scorer for command
//! palettes, searchable lists, and quick-jump overlays.

/// Strict upper bound for non-contiguous subsequence scores so exact/contiguous matches
/// (`>= CONTIGUOUS_BASE`) ALWAYS outrank non-contiguous subsequences regardless of query length.
const SUBSEQ_MAX: u32 = 1_000_000;

/// Base score for any contiguous substring match (strictly above [`SUBSEQ_MAX`]).
const CONTIGUOUS_BASE: u32 = 2_500_000;

/// Maximum consecutive-character multiplier applied inside subsequence scoring to avoid quadratic
/// inflation and `i32` overflow on long queries.
const MAX_CONSECUTIVE_STREAK: i32 = 8;

/// Zero-allocation character view over either a single `&str` or two `&str` fields separated by an
/// implicit ASCII space (`left` + `' '` + `right`).
#[derive(Clone, Copy)]
struct Haystack<'a> {
    left: &'a str,
    right: Option<&'a str>,
}

impl<'a> Haystack<'a> {
    #[inline]
    fn single(text: &'a str) -> Self {
        Self {
            left: text,
            right: None,
        }
    }

    #[inline]
    fn pair(left: &'a str, right: &'a str) -> Self {
        Self {
            left,
            right: Some(right),
        }
    }

    #[inline]
    fn chars(self) -> HaystackChars<'a> {
        match self.right {
            Some(r) => HaystackChars {
                left: self.left.chars(),
                sep: true,
                right: r.chars(),
            },
            None => HaystackChars {
                left: self.left.chars(),
                sep: false,
                right: "".chars(),
            },
        }
    }
}

#[derive(Clone)]
struct HaystackChars<'a> {
    left: std::str::Chars<'a>,
    sep: bool,
    right: std::str::Chars<'a>,
}

impl Iterator for HaystackChars<'_> {
    type Item = char;

    #[inline]
    fn next(&mut self) -> Option<char> {
        if let Some(ch) = self.left.next() {
            return Some(ch);
        }
        if self.sep {
            self.sep = false;
            return Some(' ');
        }
        self.right.next()
    }
}

/// Returns `true` when `cur` begins a word boundary given the immediately preceding `char`
/// (start of haystack, immediately after a delimiter, or a `camelCase` ASCII lowercase->uppercase
/// transition).
#[inline]
fn is_word_boundary(prev: Option<char>, cur: char) -> bool {
    let Some(p) = prev else {
        return true;
    };
    matches!(p, ' ' | '-' | '_' | ':' | '#' | '/' | '.' | '(' | '[')
        || (p.is_ascii_lowercase() && cur.is_ascii_uppercase())
}

/// Finds the highest-scoring contiguous substring occurrence of `query` inside `haystack`
/// (comparing Unicode scalar values with ASCII case folding so multi-byte UTF-8 sequences can
/// never falsely match across codepoint boundaries).
fn best_contiguous_match(
    haystack: Haystack<'_>,
    cand_len: usize,
    first_q: char,
    tail_q: std::str::Chars<'_>,
    q_len: usize,
) -> Option<u32> {
    let last_start = cand_len.checked_sub(q_len)?;
    let extra_chars = ((cand_len - q_len) as u32).min(50_000);
    let mut best: Option<u32> = None;
    let mut cursor = haystack.chars();
    let mut prev_ch: Option<char> = None;

    for pos in 0..=last_start {
        let ch = cursor.next()?;
        if ch.eq_ignore_ascii_case(&first_q) {
            let mut scan_h = cursor.clone();
            let mut scan_q = tail_q.clone();
            let mut matched = true;
            for want in scan_q.by_ref() {
                let Some(got) = scan_h.next() else {
                    matched = false;
                    break;
                };
                if !got.eq_ignore_ascii_case(&want) {
                    matched = false;
                    break;
                }
            }
            if matched {
                let mut score = CONTIGUOUS_BASE;
                if cand_len == q_len {
                    score = score.saturating_add(400_000);
                }
                if pos == 0 {
                    score = score.saturating_add(200_000);
                } else if is_word_boundary(prev_ch, ch) {
                    score = score.saturating_add(100_000);
                }
                score = score
                    .saturating_sub((pos as u32).min(400_000))
                    .saturating_sub(extra_chars);
                best = Some(best.map_or(score, |b| b.max(score)));
                if pos == 0 {
                    break;
                }
            }
        }
        prev_ch = Some(ch);
    }

    best
}

/// Core zero-allocation scorer shared by [`fuzzy_score`] and [`fuzzy_score_pair`].
fn score_haystack(query: &str, haystack: Haystack<'_>) -> Option<u32> {
    let q = query.trim_ascii();
    let mut q_iter = q.chars();
    let Some(first_q) = q_iter.next() else {
        return Some(0);
    };
    let q_len = 1 + q_iter.clone().count();
    let cand_len = haystack.chars().count();
    if q_len > cand_len {
        return None;
    }

    if let Some(score) = best_contiguous_match(haystack, cand_len, first_q, q_iter.clone(), q_len) {
        return Some(score);
    }

    // Evaluate every candidate start matching `first_q` so a tight word-boundary hit
    // (e.g. "yga" -> "Yoga" in "Layout Engine: Yoga") always outranks a scattered earlier hit.
    let last_start = cand_len - q_len;
    let mut best_score: Option<u32> = None;
    let mut cursor = haystack.chars();
    let mut prev_start_ch: Option<char> = None;

    for start_ci in 0..=last_start {
        let start_ch = cursor.next()?;
        if start_ch.eq_ignore_ascii_case(&first_q) {
            let mut score: i32 = if is_word_boundary(prev_start_ch, start_ch) {
                30
            } else {
                10
            };
            score = score.saturating_add(14);
            let mut consecutive: i32 = 0;
            let mut prev_match_ci: usize = start_ci;
            let mut prev_ch = Some(start_ch);
            let mut scan = cursor.clone();
            let mut scan_ci = start_ci + 1;
            let mut rem_q = q_iter.clone();
            let mut next_q = rem_q.next();

            while let Some(want) = next_q {
                let Some(ch) = scan.next() else {
                    break;
                };
                if ch.eq_ignore_ascii_case(&want) {
                    score = score.saturating_add(14);
                    if is_word_boundary(prev_ch, ch) {
                        score = score.saturating_add(18);
                    }
                    let gap = scan_ci - prev_match_ci - 1;
                    if gap == 0 {
                        consecutive = (consecutive + 1).min(MAX_CONSECUTIVE_STREAK);
                        score = score.saturating_add(12 * consecutive);
                    } else {
                        consecutive = 0;
                        let penalty = (gap.min(12) as i32) * 2;
                        score = score.saturating_sub(penalty);
                    }
                    prev_match_ci = scan_ci;
                    next_q = rem_q.next();
                }
                prev_ch = Some(ch);
                scan_ci += 1;
            }

            if next_q.is_none() {
                let candidate_score = score.clamp(1, SUBSEQ_MAX as i32) as u32;
                best_score = Some(best_score.map_or(candidate_score, |b| b.max(candidate_score)));
            } else {
                // If greedy earliest matching from `start_ci` runs out of haystack before
                // completing `query`, no later start position can possibly match either.
                break;
            }
        }
        prev_start_ch = Some(start_ch);
    }

    best_score
}

/// Deterministic, zero-allocation Unicode-safe fuzzy subsequence scorer (ASCII case-insensitive).
///
/// Returns `Some(score)` where higher is better, or `None` when `query` is not an ordered
/// subsequence of `candidate`.
///
/// Scoring strictly orders:
/// 1. Exact matches and prefix matches,
/// 2. Contiguous substring matches (especially at word boundaries) — ALWAYS outranking any
///    non-contiguous subsequence regardless of length,
/// 3. Tight ordered subsequences with word-boundary (`"view board"`, `"camelCase"`, `"foo_bar"`)
///    and bounded consecutive-match bonuses while penalizing wide gaps.
///
/// Performs **zero heap allocations**.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<u32> {
    score_haystack(query, Haystack::single(candidate))
}

/// Zero-allocation fuzzy match over two logical fields separated by an implicit space (e.g.
/// `category` + `" "` + `label`), used by `CommandItem::match_score` so cross-field queries like
/// `"view board"` match without allocating a concatenated haystack `String`.
pub(super) fn fuzzy_score_pair(query: &str, left: &str, right: &str) -> Option<u32> {
    score_haystack(query, Haystack::pair(left, right))
}
