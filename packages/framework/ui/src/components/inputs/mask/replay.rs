//! One-shot host edit replay across reactive pattern switches without leaking literals
//! or truncating pre-edit slots before splicing.

use nativeview_primitives::input_mask::{
    InputMaskState, MaskEditResult, MaskPattern, MaskSlotKind, MaskToken, byte_to_char,
    char_to_byte,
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
                strip_pattern_literals(&self.prev_pattern, &inserted, raw_start)
            };

            let prefix: String = prev_raw_chars[..raw_start].iter().collect();
            let mut combined = next_pat.sanitize_raw(&prefix);
            let prefix_len = combined.chars().count();
            let next_inserted = next_pat.extract_raw_from_slot(&clean_inserted, prefix_len);
            if next_inserted.is_empty() && (!inserted.is_empty() || raw_start == raw_end) {
                let full = next_pat.sanitize_raw(&self.prev_raw);
                return commit_with_caret(state, &next_pat, &full, prefix_len, false);
            }
            combined.push_str(&next_inserted);
            let caret_raw = prefix_len + next_inserted.chars().count();
            append_suffix(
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

        // Fallback when the edit did not match the pre-edit selection: extract under `next_pat`
        // after stripping `prev_pattern`'s literals and preserve the reported caret offset.
        let clean = strip_pattern_literals(&self.prev_pattern, &self.next, 0);
        let combined = next_pat.extract_raw(&clean);
        let changed_end = post_char
            .map(|pos| pos.min(new_chars.len()))
            .unwrap_or_else(|| shortest_diff_new_end(&old_chars, &new_chars));
        let until_byte = char_to_byte(&self.next, changed_end);
        let clean_until = strip_pattern_literals(&self.prev_pattern, &self.next[..until_byte], 0);
        let caret_raw = next_pat.extract_raw(&clean_until).chars().count();
        commit_with_caret(state, &next_pat, &combined, caret_raw, true)
    }
}

fn append_suffix(
    prev_pat: &MaskPattern,
    next_pat: &MaskPattern,
    suffix: &[char],
    prev_start: usize,
    dest_start: usize,
    out: &mut String,
) {
    let mut src = suffix.iter().copied().enumerate();
    for kind in next_pat
        .tokens()
        .iter()
        .filter_map(|t| match *t {
            MaskToken::Slot(k) => Some(k),
            MaskToken::Literal(_) => None,
        })
        .skip(dest_start)
    {
        let Some(ch) = src.find_map(|(offset, ch)| {
            if prev_pat.slot_kind(prev_start + offset) == Some(kind) {
                Some(ch)
            } else {
                kind.accept(ch)
            }
        }) else {
            break;
        };
        out.push(ch);
    }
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
fn strip_pattern_literals(pattern: &MaskPattern, input: &str, start_slot: usize) -> String {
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
    let chars: Vec<char> = input.chars().filter(|&ch| guide != Some(ch)).collect();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0usize;

    while pos < chars.len() {
        let rem = &tokens[token_idx..];
        let Some((run_len, kind)) = rem.iter().enumerate().find_map(|(i, token)| match *token {
            MaskToken::Slot(kind) => Some((i, kind)),
            MaskToken::Literal(_) => None,
        }) else {
            if let Some(len) = matched_trailing_literals(rem, last_slot, &chars[pos..]) {
                pos += len;
            }
            out.extend(&chars[pos..]);
            break;
        };
        if let Some(len) = matched_literal_run(&rem[..run_len], kind, &chars[pos..], rem) {
            pos += len;
            token_idx += run_len;
            continue;
        }
        if kind.accept(chars[pos]).is_some() {
            token_idx += run_len + 1;
            last_slot = Some(kind);
        }
        out.push(chars[pos]);
        pos += 1;
    }
    out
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
