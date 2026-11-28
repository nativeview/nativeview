//! Pure, zero-allocation scroll-spy and search-match highlighting helpers for `nve-docs`.

/// Determines the active ToC heading ID for the current scroll position without heap allocations.
///
/// `headings` contains `(heading_id, top_relative_to_scroll_container)` in document order.
/// - Returns `None` when `headings` is empty.
/// - Returns the final heading when `at_bottom` is `true` so short trailing sections activate.
/// - Otherwise returns the last heading whose `top <= activation_offset`, defaulting to the first
///   heading when scrolled above all headings.
#[inline]
pub fn active_heading_for_scroll<'a>(
    headings: &'a [(&'a str, f32)],
    activation_offset: f32,
    at_bottom: bool,
) -> Option<&'a str> {
    if headings.is_empty() {
        return None;
    }
    if at_bottom {
        return headings.last().map(|&(id, _)| id);
    }
    let threshold = if activation_offset.is_finite() {
        activation_offset
    } else {
        0.0
    };
    let mut active = headings[0].0;
    for &(id, top) in headings {
        if top.is_finite() && top <= threshold {
            active = id;
        }
    }
    Some(active)
}

/// Splits `text` into borrowed `(slice, is_match)` segments matching whitespace-separated tokens
/// from `query` case-insensitively and Unicode-safely with zero heap allocations in steady state.
///
/// Overlapping or adjacent matches are merged into a single `is_match == true` segment, and the
/// concatenation of all emitted slices always equals `text` verbatim.
pub fn search_match_segments<'a>(text: &'a str, query: &str, out: &mut Vec<(&'a str, bool)>) {
    out.clear();
    if text.is_empty() {
        return;
    }
    if !query.split_whitespace().any(|t| !t.is_empty()) {
        out.push((text, false));
        return;
    }

    let mut unmatched_start = 0usize;
    let mut cur_match: Option<(usize, usize)> = None;

    for (byte_idx, _) in text.char_indices() {
        let mut best_len = 0usize;
        for tok in query.split_whitespace() {
            if tok.is_empty() {
                continue;
            }
            if let Some(mlen) = match_token_ci_prefix(&text[byte_idx..], tok)
                && mlen > best_len
            {
                best_len = mlen;
            }
        }
        if best_len > 0 {
            let end = byte_idx + best_len;
            match cur_match {
                Some((ms, me)) if byte_idx <= me => {
                    cur_match = Some((ms, me.max(end)));
                }
                Some((ms, me)) => {
                    if unmatched_start < ms {
                        out.push((&text[unmatched_start..ms], false));
                    }
                    out.push((&text[ms..me], true));
                    unmatched_start = me;
                    cur_match = Some((byte_idx, end));
                }
                None => {
                    cur_match = Some((byte_idx, end));
                }
            }
        }
    }

    if let Some((ms, me)) = cur_match {
        if unmatched_start < ms {
            out.push((&text[unmatched_start..ms], false));
        }
        out.push((&text[ms..me], true));
        unmatched_start = me;
    }
    if unmatched_start < text.len() {
        out.push((&text[unmatched_start..], false));
    }
}

#[inline]
fn match_token_ci_prefix(haystack: &str, token: &str) -> Option<usize> {
    let mut h_chars = haystack.char_indices();
    let mut t_chars = token.chars();
    let mut matched_end = 0usize;
    loop {
        let Some(tc) = t_chars.next() else {
            return Some(matched_end);
        };
        let (idx, hc) = h_chars.next()?;
        if hc.is_ascii() && tc.is_ascii() {
            if !hc.eq_ignore_ascii_case(&tc) {
                return None;
            }
        } else if !hc.to_lowercase().eq(tc.to_lowercase()) {
            return None;
        }
        matched_end = idx + hc.len_utf8();
    }
}

#[cfg(test)]
mod tests {
    use super::{active_heading_for_scroll, search_match_segments};

    #[test]
    fn active_heading_for_scroll_handles_edges_and_bottom() {
        assert_eq!(active_heading_for_scroll(&[], 80.0, false), None);
        let hs = [("intro", 200.0), ("arch", 520.0), ("api", 900.0)];
        assert_eq!(active_heading_for_scroll(&hs, 80.0, false), Some("intro"));

        let scrolled = [("intro", -300.0), ("arch", 40.0), ("api", 420.0)];
        assert_eq!(
            active_heading_for_scroll(&scrolled, 80.0, false),
            Some("arch")
        );
        assert_eq!(active_heading_for_scroll(&scrolled, 80.0, true), Some("api"));

        let with_nan = [("intro", f32::NAN), ("arch", 60.0)];
        assert_eq!(
            active_heading_for_scroll(&with_nan, 80.0, false),
            Some("arch")
        );
    }

    #[test]
    fn search_match_segments_merges_multi_token_and_unicode_safely() {
        let mut out = Vec::new();
        search_match_segments("Button & Tabs Guide", "button tabs", &mut out);
        assert_eq!(
            out,
            vec![
                ("Button", true),
                (" & ", false),
                ("Tabs", true),
                (" Guide", false),
            ]
        );

        // Overlapping / adjacent tokens merge cleanly without duplicating characters.
        search_match_segments("banana", "ban ana", &mut out);
        assert_eq!(out, vec![("banana", true)]);

        // Unicode case folding and CJK text never panic or split mid-character.
        search_match_segments("Über Café 日本語 Button", "über button", &mut out);
        assert_eq!(
            out,
            vec![
                ("Über", true),
                (" Café 日本語 ", false),
                ("Button", true),
            ]
        );

        // Empty query emits whole string unmatched.
        search_match_segments("Hello World", "   ", &mut out);
        assert_eq!(out, vec![("Hello World", false)]);
    }
}
