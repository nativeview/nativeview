//! ASCII-fast and Unicode-char-boundary-safe substring & whole-word matcher.

use super::types::{VirtualFindMatch, VirtualFindOptions};

/// Reusable scratch buffers avoiding per-row heap allocations during Unicode case-folded scans.
#[derive(Default)]
pub(crate) struct MatchScratch {
    folded: Vec<char>,
    orig_starts: Vec<usize>,
    orig_ends: Vec<usize>,
}

/// Precompiled query needle ready for scanning across hundreds of thousands of rows.
pub(crate) struct CompiledNeedle {
    raw: String,
    ascii_lower: Option<Vec<u8>>,
    folded_chars: Vec<char>,
    case_sensitive: bool,
    whole_word: bool,
}

impl CompiledNeedle {
    /// Compiles `query` under `options`, returning `None` when `query` is empty.
    pub(crate) fn compile(query: &str, options: VirtualFindOptions) -> Option<Self> {
        if query.is_empty() {
            return None;
        }
        let ascii_lower = if !options.case_sensitive && query.is_ascii() {
            Some(query.bytes().map(|b| b.to_ascii_lowercase()).collect())
        } else {
            None
        };
        let folded_chars = if !options.case_sensitive {
            let mut out = Vec::with_capacity(query.len());
            for ch in query.chars() {
                push_folded(ch, &mut out);
            }
            out
        } else {
            Vec::new()
        };
        Some(Self {
            raw: query.to_owned(),
            ascii_lower,
            folded_chars,
            case_sensitive: options.case_sensitive,
            whole_word: options.whole_word,
        })
    }

    /// Appends non-overlapping matches for `item_index` into `out`, stopping immediately once a
    /// genuine match would exceed `max_matches`. Returns `true` only if an additional passing
    /// match exists beyond `max_matches` (so hitting the exact cap with zero remaining matches
    /// never sets a spurious truncation flag).
    pub(crate) fn find_in_item(
        &self,
        item_index: usize,
        haystack: &str,
        max_matches: usize,
        scratch: &mut MatchScratch,
        out: &mut Vec<VirtualFindMatch>,
    ) -> bool {
        if haystack.is_empty() {
            return false;
        }
        if self.case_sensitive {
            return self.find_case_sensitive(item_index, haystack, max_matches, out);
        }
        if let Some(ref needle_ascii) = self.ascii_lower
            && haystack.is_ascii()
        {
            return self.find_ascii_case_insensitive(
                item_index,
                haystack,
                needle_ascii,
                max_matches,
                out,
            );
        }
        self.find_unicode_case_insensitive(item_index, haystack, max_matches, scratch, out)
    }

    fn find_case_sensitive(
        &self,
        item_index: usize,
        haystack: &str,
        max_matches: usize,
        out: &mut Vec<VirtualFindMatch>,
    ) -> bool {
        let needle = self.raw.as_str();
        let mut cursor = 0usize;
        let mut occurrence = 0usize;
        while cursor <= haystack.len() {
            let Some(tail) = haystack.get(cursor..) else {
                break;
            };
            let Some(rel) = tail.find(needle) else {
                break;
            };
            let start = cursor + rel;
            let end = start + needle.len();
            if !self.whole_word || passes_whole_word(haystack, start, end) {
                if out.len() >= max_matches {
                    return true;
                }
                out.push(VirtualFindMatch {
                    item_index,
                    byte_range: start..end,
                    occurrence_in_item: occurrence,
                });
                occurrence += 1;
                cursor = end;
            } else {
                cursor = next_char_boundary(haystack, start);
            }
        }
        false
    }

    fn find_ascii_case_insensitive(
        &self,
        item_index: usize,
        haystack: &str,
        needle_lower: &[u8],
        max_matches: usize,
        out: &mut Vec<VirtualFindMatch>,
    ) -> bool {
        let bytes = haystack.as_bytes();
        let nlen = needle_lower.len();
        if nlen == 0 || bytes.len() < nlen {
            return false;
        }
        let first = needle_lower[0];
        let last_start = bytes.len() - nlen;
        let mut pos = 0usize;
        let mut occurrence = 0usize;
        while pos <= last_start {
            if bytes[pos].to_ascii_lowercase() == first
                && bytes[pos..pos + nlen]
                    .iter()
                    .zip(needle_lower.iter())
                    .all(|(&hb, &nb)| hb.to_ascii_lowercase() == nb)
            {
                let end = pos + nlen;
                if !self.whole_word || passes_whole_word(haystack, pos, end) {
                    if out.len() >= max_matches {
                        return true;
                    }
                    out.push(VirtualFindMatch {
                        item_index,
                        byte_range: pos..end,
                        occurrence_in_item: occurrence,
                    });
                    occurrence += 1;
                    pos = end;
                    continue;
                }
            }
            pos += 1;
        }
        false
    }

    fn find_unicode_case_insensitive(
        &self,
        item_index: usize,
        haystack: &str,
        max_matches: usize,
        scratch: &mut MatchScratch,
        out: &mut Vec<VirtualFindMatch>,
    ) -> bool {
        let needle = &self.folded_chars;
        let nlen = needle.len();
        if nlen == 0 {
            return false;
        }
        scratch.folded.clear();
        scratch.orig_starts.clear();
        scratch.orig_ends.clear();

        for (byte_start, ch) in haystack.char_indices() {
            let byte_end = byte_start + ch.len_utf8();
            let before = scratch.folded.len();
            push_folded(ch, &mut scratch.folded);
            let added = scratch.folded.len() - before;
            for _ in 0..added {
                scratch.orig_starts.push(byte_start);
                scratch.orig_ends.push(byte_end);
            }
        }

        let flen = scratch.folded.len();
        if flen < nlen {
            return false;
        }
        let first = needle[0];
        let mut i = 0usize;
        let mut occurrence = 0usize;
        while i + nlen <= flen {
            // Only begin a match on an original character boundary (never mid-expansion).
            let starts_on_char = i == 0 || scratch.orig_starts[i] != scratch.orig_starts[i - 1];
            if starts_on_char
                && scratch.folded[i] == first
                && scratch.folded[i..i + nlen] == needle[..]
            {
                let end_i = i + nlen;
                let ends_on_char = end_i == flen
                    || scratch.orig_starts[end_i] != scratch.orig_starts[end_i - 1];
                if ends_on_char {
                    let byte_start = scratch.orig_starts[i];
                    let byte_end = scratch.orig_ends[end_i - 1];
                    if !self.whole_word || passes_whole_word(haystack, byte_start, byte_end) {
                        if out.len() >= max_matches {
                            return true;
                        }
                        out.push(VirtualFindMatch {
                            item_index,
                            byte_range: byte_start..byte_end,
                            occurrence_in_item: occurrence,
                        });
                        occurrence += 1;
                        i = end_i;
                        continue;
                    }
                }
            }
            i += 1;
        }
        false
    }
}

#[inline]
fn push_folded(ch: char, out: &mut Vec<char>) {
    // Normalize Greek final sigma so case-insensitive search matches Σ / σ / ς uniformly.
    if ch == 'ς' {
        out.push('σ');
        return;
    }
    for lower in ch.to_lowercase() {
        out.push(if lower == 'ς' { 'σ' } else { lower });
    }
}

#[inline]
fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}' // Combining Diacritical Marks
            | '\u{0483}'..='\u{0489}' // Cyrillic combining marks
            | '\u{0591}'..='\u{05BD}' | '\u{05BF}' | '\u{05C1}'..='\u{05C2}' | '\u{05C4}'..='\u{05C5}' | '\u{05C7}' // Hebrew
            | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{06D6}'..='\u{06ED}' // Arabic
            | '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{094F}' | '\u{0951}'..='\u{0957}' | '\u{0962}'..='\u{0963}' // Devanagari
            | '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}' // Thai
            | '\u{1AB0}'..='\u{1AFF}' // Combining Diacritical Marks Extended
            | '\u{1DC0}'..='\u{1DFF}' // Combining Diacritical Marks Supplement
            | '\u{200C}'..='\u{200D}' // ZWNJ / ZWJ
            | '\u{20D0}'..='\u{20FF}' // Combining Diacritical Marks for Symbols
            | '\u{FE00}'..='\u{FE0F}' // Variation Selectors
            | '\u{FE20}'..='\u{FE2F}' // Combining Half Marks
            | '\u{E0100}'..='\u{E01EF}' // Variation Selectors Supplement
    )
}

#[inline]
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || is_combining_mark(ch)
}

#[inline]
fn passes_whole_word(haystack: &str, start: usize, end: usize) -> bool {
    let Some(matched) = haystack.get(start..end) else {
        return false;
    };
    let mut chars = matched.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let last = chars.next_back().unwrap_or(first);
    if is_word_char(first)
        && let Some(prev) = haystack.get(..start).and_then(|s| s.chars().next_back())
        && is_word_char(prev)
    {
        return false;
    }
    if is_word_char(last)
        && let Some(next) = haystack.get(end..).and_then(|s| s.chars().next())
        && is_word_char(next)
    {
        return false;
    }
    true
}

#[inline]
fn next_char_boundary(s: &str, idx: usize) -> usize {
    match s.get(idx..).and_then(|tail| tail.chars().next()) {
        Some(ch) => idx + ch.len_utf8(),
        None => s.len().saturating_add(1),
    }
}
