//! One-shot host edit replay across reactive pattern switches without leaking literals
//! or truncating pre-edit slots before splicing.

use nativeview_primitives::input_mask::{
    InputMaskState, MaskEditResult, MaskPattern, MaskSelection, MaskSlotKind, MaskToken,
    byte_to_char, char_to_byte,
};

/// Original host edit kept so a later reactive pattern switch can re-apply it once.
#[derive(Clone)]
pub struct Replay {
    /// Host buffer after the original edit.
    pub next: String,
    /// UTF-8 caret in `next`, when the host reported one.
    pub caret: Option<usize>,
    /// Raw slots before the edit.
    pub prev_raw: String,
    /// Formatted display before the edit.
    pub prev_formatted: String,
    /// Selection anchor before the edit (chars in `prev_formatted`).
    pub prev_anchor: usize,
    /// Selection focus before the edit (chars in `prev_formatted`).
    pub prev_focus: usize,
    /// Pattern active when the original edit occurred.
    pub prev_pattern: MaskPattern,
    /// First `(raw, formatted)` emitted under `prev_pattern` (preserved even if `raw` is empty).
    pub emitted: Option<(String, String)>,
    /// True once this edit has already been replayed against a new pattern.
    pub replayed: bool,
}

impl Replay {
    /// Captures a pre-edit host snapshot for a potential reactive pattern switch.
    pub fn capture(
        state: &InputMaskState,
        sel: MaskSelection,
        next: String,
        caret: Option<usize>,
    ) -> Self {
        Self {
            next,
            caret,
            prev_raw: state.raw().to_owned(),
            prev_formatted: state.formatted().to_owned(),
            prev_anchor: sel.anchor,
            prev_focus: sel.focus,
            prev_pattern: state.pattern().clone(),
            emitted: None,
            replayed: false,
        }
    }

    /// Returns the raw slots emitted under `prev_pattern`, once recorded.
    pub fn emitted_raw(&self) -> Option<&str> {
        self.emitted.as_ref().map(|(raw, _)| raw.as_str())
    }

    /// Records the first emission under `prev_pattern`.
    pub fn record_emitted(&mut self, raw: &str, formatted: &str) {
        if self.emitted.is_none() {
            self.emitted = Some((raw.to_owned(), formatted.to_owned()));
        }
    }

    /// If `text` is a formatted echo of our own emission or pre-edit display under `prev_pattern`
    /// after the mask switched to `current_pat`, returns its original raw slots so `current_pat`
    /// does not re-parse `prev_pattern`'s literals (such as `+1` or `-00`) as slot data.
    pub fn echo_raw(&self, current_pat: &MaskPattern, text: &str) -> Option<&str> {
        if *current_pat == self.prev_pattern {
            return None;
        }
        if let Some((emitted_raw, emitted_fmt)) = &self.emitted
            && text == emitted_fmt
        {
            return Some(emitted_raw.as_str());
        }
        (text == self.prev_formatted).then_some(self.prev_raw.as_str())
    }

    /// Projects `raw` (stored under `self.prev_pattern`) into `next_pat` using identical-slot
    /// preservation and `Custom` output-alphabet matching, matching [`InputMaskState::set_pattern`].
    pub fn project_raw(&self, next_pat: &MaskPattern, raw: &str) -> String {
        let chars: Vec<char> = raw.chars().collect();
        let mut out = String::with_capacity(raw.len());
        project_slots(&self.prev_pattern, next_pat, &chars, 0, 0, &mut out);
        out
    }

    /// Reports whether `actual` (stored under `next_pat`) equals `expected` (stored under
    /// `self.prev_pattern`) either literally or after projecting/sanitizing into `next_pat`.
    pub fn matches_raw(&self, next_pat: &MaskPattern, actual: &str, expected: &str) -> bool {
        actual == expected
            || actual == self.project_raw(next_pat, expected)
            || actual == next_pat.sanitize_raw(expected)
    }

    /// Replays the original host edit against `next_pat` by splicing in `prev_raw` space first
    /// (preserving overflow/incompatible slots until spliced) and projecting the exact caret.
    pub fn apply(&self, state: &mut InputMaskState, next_pat: MaskPattern) -> MaskEditResult {
        if *state.pattern() != next_pat {
            let _ = state.set_pattern(next_pat.clone());
        }
        let old_chars: Vec<char> = self.prev_formatted.chars().collect();
        let new_chars: Vec<char> = self.next.chars().collect();
        let post_char = self.caret.map(|offset| byte_to_char(&self.next, offset));
        let sel_start = self.prev_anchor.min(self.prev_focus);
        let sel_end = self.prev_anchor.max(self.prev_focus);

        if let Some((start, old_end, new_end)) =
            edit_span(&old_chars, &new_chars, sel_start, sel_end, post_char)
        {
            let prev_raw_chars: Vec<char> = self.prev_raw.chars().collect();
            let old_raw_len = prev_raw_chars.len();
            let mut raw_start = self
                .prev_pattern
                .raw_index_from_display_char(old_raw_len, start);
            let mut raw_end = self
                .prev_pattern
                .raw_index_from_display_char(old_raw_len, old_end);
            let inserted: String = new_chars[start..new_end].iter().collect();

            let clean_inserted = if inserted.is_empty() && start < old_end && raw_start == raw_end {
                if sel_start == sel_end {
                    if sel_start > start && raw_start > 0 {
                        raw_start -= 1;
                    } else if sel_start <= start && raw_end < old_raw_len {
                        raw_end += 1;
                    }
                }
                String::new()
            } else {
                strip_pattern_literals_with_split(&self.prev_pattern, &inserted, raw_start, None).0
            };

            let mut combined = String::with_capacity(self.prev_raw.len() + clean_inserted.len());
            project_slots(
                &self.prev_pattern,
                &next_pat,
                &prev_raw_chars[..raw_start],
                0,
                0,
                &mut combined,
            );
            let prefix_len = combined.chars().count();
            let next_inserted = next_pat.extract_raw_from_slot(&clean_inserted, prefix_len);
            if next_inserted.is_empty() && (!inserted.is_empty() || raw_start == raw_end) {
                let mut full = String::with_capacity(self.prev_raw.len());
                project_slots(
                    &self.prev_pattern,
                    &next_pat,
                    &prev_raw_chars,
                    0,
                    0,
                    &mut full,
                );
                return commit_with_caret(state, &next_pat, &full, prefix_len, false);
            }
            combined.push_str(&next_inserted);
            let caret_raw = prefix_len + next_inserted.chars().count();
            project_slots(
                &self.prev_pattern,
                &next_pat,
                &prev_raw_chars[raw_end..],
                raw_end,
                caret_raw,
                &mut combined,
            );
            return commit_with_caret(
                state,
                &next_pat,
                &combined,
                caret_raw,
                !next_inserted.is_empty(),
            );
        }

        // Fallback when the edit did not match the pre-edit selection: strip `prev_pattern`'s
        // literals in one pass (preserving full literal context across the caret) and protect
        // unchanged `Custom` prefix/suffix outputs from double-transformation.
        let changed_end = post_char
            .map(|pos| pos.min(new_chars.len()))
            .unwrap_or_else(|| shortest_diff_new_end(&old_chars, &new_chars));
        let (clean, clean_split_byte) = strip_pattern_literals_with_split(
            &self.prev_pattern,
            &self.next,
            0,
            Some(changed_end),
        );
        let (combined, caret_raw) = self.extract_fallback(&next_pat, &clean, clean_split_byte);
        commit_with_caret(state, &next_pat, &combined, caret_raw, true)
    }

    fn extract_fallback(
        &self,
        next_pat: &MaskPattern,
        clean: &str,
        clean_split_byte: usize,
    ) -> (String, usize) {
        let has_custom = next_pat
            .tokens()
            .iter()
            .any(|t| matches!(t, MaskToken::Slot(MaskSlotKind::Custom(_))));
        if !has_custom {
            let combined = next_pat.extract_raw(clean);
            let caret_raw = next_pat
                .extract_raw(&clean[..clean_split_byte])
                .chars()
                .count();
            return (combined, caret_raw);
        }

        let prev_chars: Vec<char> = self.prev_raw.chars().collect();
        let clean_chars: Vec<char> = clean.chars().collect();
        let common_prefix = prev_chars
            .iter()
            .zip(&clean_chars)
            .take_while(|(a, b)| a == b)
            .count();
        let common_suffix = prev_chars[common_prefix..]
            .iter()
            .rev()
            .zip(clean_chars[common_prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();

        if common_prefix == 0 && common_suffix == 0 {
            let combined = next_pat.extract_raw(clean);
            let caret_raw = next_pat
                .extract_raw(&clean[..clean_split_byte])
                .chars()
                .count();
            return (combined, caret_raw);
        }

        let split_chars = clean[..clean_split_byte].chars().count();
        let suffix_clean_start = clean_chars.len() - common_suffix;
        let suffix_prev_start = prev_chars.len() - common_suffix;

        let mut combined = String::with_capacity(clean.len());
        let prefix_caret = project_slots_tracked(
            &self.prev_pattern,
            next_pat,
            &clean_chars[..common_prefix],
            0,
            0,
            split_chars,
            &mut combined,
        );
        let prefix_len = combined.chars().count();

        let mid_start_byte = char_to_byte(clean, common_prefix);
        let mid_end_byte = char_to_byte(clean, suffix_clean_start);
        let mid = next_pat.extract_raw_from_slot(&clean[mid_start_byte..mid_end_byte], prefix_len);
        combined.push_str(&mid);
        let mid_end_len = prefix_len + mid.chars().count();

        let suffix_caret = project_slots_tracked(
            &self.prev_pattern,
            next_pat,
            &clean_chars[suffix_clean_start..],
            suffix_prev_start,
            mid_end_len,
            split_chars.saturating_sub(suffix_clean_start),
            &mut combined,
        );

        let caret_raw = if split_chars <= common_prefix {
            prefix_caret
        } else if split_chars <= suffix_clean_start {
            let mid_split_byte = char_to_byte(clean, split_chars);
            prefix_len
                + next_pat
                    .extract_raw_from_slot(&clean[mid_start_byte..mid_split_byte], prefix_len)
                    .chars()
                    .count()
        } else {
            mid_end_len + suffix_caret
        };
        (combined, caret_raw)
    }
}

fn accept_custom_raw(kind: MaskSlotKind, ch: char) -> Option<char> {
    let mut buf = [0u8; 4];
    let s = ch.encode_utf8(&mut buf);
    MaskPattern::custom(vec![MaskToken::Slot(kind)])
        .sanitize_raw(s)
        .chars()
        .next()
}

fn project_slot(
    prev_kind: Option<MaskSlotKind>,
    next_kind: MaskSlotKind,
    ch: char,
) -> Option<char> {
    if prev_kind == Some(next_kind) {
        Some(ch)
    } else {
        next_kind.accept(ch).or_else(|| {
            matches!(next_kind, MaskSlotKind::Custom(_))
                .then(|| accept_custom_raw(next_kind, ch))
                .flatten()
        })
    }
}

fn project_slots(
    prev_pat: &MaskPattern,
    next_pat: &MaskPattern,
    slice: &[char],
    prev_start: usize,
    dest_start: usize,
    out: &mut String,
) {
    let _ = project_slots_tracked(prev_pat, next_pat, slice, prev_start, dest_start, 0, out);
}

fn project_slots_tracked(
    prev_pat: &MaskPattern,
    next_pat: &MaskPattern,
    slice: &[char],
    prev_start: usize,
    dest_start: usize,
    split_offset: usize,
    out: &mut String,
) -> usize {
    let mut src = slice.iter().copied().enumerate();
    let mut pushed_before_split = 0usize;
    let mut pushed = 0usize;
    for kind in next_pat
        .tokens()
        .iter()
        .filter_map(|t| match *t {
            MaskToken::Slot(k) => Some(k),
            MaskToken::Literal(_) => None,
        })
        .skip(dest_start)
    {
        let Some((offset, ch)) = src.find_map(|(offset, ch)| {
            project_slot(prev_pat.slot_kind(prev_start + offset), kind, ch).map(|c| (offset, c))
        }) else {
            break;
        };
        out.push(ch);
        pushed += 1;
        if offset < split_offset {
            pushed_before_split = pushed;
        }
    }
    pushed_before_split
}

fn commit_with_caret(
    state: &mut InputMaskState,
    next_pat: &MaskPattern,
    combined: &str,
    caret_raw: usize,
    advance_literals: bool,
) -> MaskEditResult {
    let res = state.set_raw(combined);
    let raw_len = state.raw().chars().count();
    let fmt_len = state.formatted().chars().count();
    let caret_char = next_pat.display_char_from_raw_index(
        fmt_len,
        raw_len,
        caret_raw,
        advance_literals && caret_raw < next_pat.slot_count(),
    );
    state.set_selection_chars(caret_char, caret_char);
    let caret_byte = char_to_byte(state.formatted(), caret_char);
    MaskEditResult {
        caret_char,
        caret_byte,
        ..res
    }
}

fn shortest_diff_new_end(old: &[char], new: &[char]) -> usize {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let same_end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    new.len() - same_end
}

fn edit_span(
    old: &[char],
    new: &[char],
    sel_start: usize,
    sel_end: usize,
    post_caret: Option<usize>,
) -> Option<(usize, usize, usize)> {
    let removed = old.len().saturating_sub(new.len());
    let deletes = sel_start == sel_end && removed > 0;
    let mut candidates = [
        Some((sel_start, sel_end)),
        sel_start
            .checked_sub(removed)
            .filter(|_| deletes)
            .map(|from| (from, sel_start)),
        deletes.then_some((sel_start, sel_start + removed)),
    ]
    .into_iter()
    .flatten()
    .filter_map(|(start, old_end)| {
        let (before, after) = (old.get(..start)?, old.get(old_end..)?);
        let new_end = new
            .len()
            .checked_sub(after.len())
            .filter(|&end| end >= start)?;
        (new.starts_with(before) && new.ends_with(after)).then_some((start, old_end, new_end))
    });
    let first = candidates.next()?;
    if post_caret.is_none_or(|post| post == first.2) {
        return Some(first);
    }
    candidates
        .find(|span| Some(span.2) == post_caret)
        .or(Some(first))
}

/// Strips literal runs of `pattern` (leading, interior, and trailing) starting at `start_slot`
/// without truncating overflow characters or dropping characters meant for another pattern.
/// When `split_char` is provided, also returns the corresponding UTF-8 byte offset in the
/// returned cleaned string while keeping full literal context across the split point.
fn strip_pattern_literals_with_split(
    pattern: &MaskPattern,
    input: &str,
    start_slot: usize,
    split_char: Option<usize>,
) -> (String, usize) {
    let tokens = pattern.tokens();
    let mut token_idx = if start_slot == 0 {
        0
    } else {
        pattern
            .token_index_of_slot(start_slot - 1)
            .map_or(tokens.len(), |i| i + 1)
    };
    let mut last_slot = start_slot
        .checked_sub(1)
        .and_then(|idx| pattern.slot_kind(idx));
    let guide = pattern.guide_char();
    let mut chars = Vec::with_capacity(input.len());
    let mut mapped_split = 0usize;
    for (idx, ch) in input.chars().enumerate() {
        if guide != Some(ch) {
            if split_char.is_some_and(|split| idx < split) {
                mapped_split += 1;
            }
            chars.push(ch);
        }
    }
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;
    let mut split_byte = None;

    while pos < chars.len() {
        if split_byte.is_none() && pos >= mapped_split {
            split_byte = Some(out.len());
        }
        let rem = &tokens[token_idx..];
        let Some((run_len, kind)) = rem.iter().enumerate().find_map(|(i, token)| match *token {
            MaskToken::Slot(kind) => Some((i, kind)),
            MaskToken::Literal(_) => None,
        }) else {
            if let Some(len) = matched_trailing_literals(rem, last_slot, &chars[pos..]) {
                pos += len;
                if split_byte.is_none() && pos >= mapped_split {
                    split_byte = Some(out.len());
                }
            }
            for &ch in &chars[pos..] {
                if split_byte.is_none() && pos >= mapped_split {
                    split_byte = Some(out.len());
                }
                out.push(ch);
                pos += 1;
            }
            break;
        };
        if let Some(len) = matched_literal_run(&rem[..run_len], kind, &chars[pos..], rem) {
            pos += len;
            token_idx += run_len;
            continue;
        }
        let accepts_slot = kind.accept(chars[pos]).is_some()
            || (matches!(kind, MaskSlotKind::Custom(_))
                && accept_custom_raw(kind, chars[pos]).is_some());
        if accepts_slot {
            token_idx += run_len + 1;
            last_slot = Some(kind);
        }
        out.push(chars[pos]);
        pos += 1;
    }
    let final_split = split_byte.unwrap_or(out.len());
    (out, final_split)
}

fn matched_literal_run(
    run: &[MaskToken],
    kind: MaskSlotKind,
    input: &[char],
    remaining: &[MaskToken],
) -> Option<usize> {
    let mut len = 0usize;
    let mut has_separator = false;
    let mut is_complete = !run.is_empty();
    for token in run {
        let MaskToken::Literal(literal) = *token else {
            return None;
        };
        let is_separator = kind.accept(literal).is_none();
        if input.get(len) == Some(&literal) {
            len += 1;
            has_separator |= is_separator;
        } else if is_separator {
            is_complete = false;
        } else {
            return None;
        }
    }
    if len == 0 || has_separator {
        return has_separator.then_some(len);
    }
    let formatted = is_complete
        && remaining.iter().zip(input).skip(len).any(|(token, &ch)| {
            matches!(token, MaskToken::Literal(c) if *c == ch && kind.accept(ch).is_none())
        });
    formatted.then_some(len)
}

fn matched_trailing_literals(
    rem: &[MaskToken],
    last_slot: Option<MaskSlotKind>,
    input: &[char],
) -> Option<usize> {
    if rem.is_empty() || input.len() < rem.len() {
        return None;
    }
    let mut has_separator = false;
    for (token, &ch) in rem.iter().zip(input) {
        let MaskToken::Literal(literal) = *token else {
            return None;
        };
        if ch != literal {
            return None;
        }
        has_separator |= last_slot.is_none_or(|kind| kind.accept(literal).is_none());
    }
    has_separator.then_some(rem.len())
}
