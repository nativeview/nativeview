//! Outstanding parent answers, evicted proposal fingerprints, and one-shot pattern replay.

use std::collections::VecDeque;

use nativeview_abi::xxh64;
use nativeview_primitives::input_mask::{
    InputMaskState, MaskEditResult, MaskPattern, MaskSlotKind, MaskToken, MaskValidationState,
    byte_to_char, char_to_byte,
};

const MAX_OUTSTANDING: usize = 16;

/// How a parent write relates to outstanding user proposals.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The write matches an outstanding proposal or an in-flush echo.
    Match,
    /// The write matches a proposal that already left the bounded queue.
    Evicted,
    /// The write is unrelated to any outstanding proposal.
    Miss,
}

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
    /// Selection anchor before the edit.
    pub prev_anchor: usize,
    /// Selection focus before the edit.
    pub prev_focus: usize,
    /// Pattern that truncated the original edit.
    pub prev_pattern: MaskPattern,
    /// Raw slots emitted under `prev_pattern`.
    pub emitted_raw: String,
    /// Formatted display emitted under `prev_pattern`.
    pub emitted_formatted: String,
    /// True once this edit has already been replayed against a new pattern.
    pub replayed: bool,
}

impl Replay {
    /// If `text` is a formatted echo of our own emission or pre-edit display under `prev_pattern`
    /// after the mask switched to `current_pat`, returns its original raw slots so `current_pat`
    /// does not re-parse `prev_pattern`'s literals (such as `+1`) as slot data.
    pub fn echo_raw(&self, current_pat: &MaskPattern, text: &str) -> Option<&str> {
        if *current_pat == self.prev_pattern {
            return None;
        }
        if !self.emitted_raw.is_empty() && text == self.emitted_formatted {
            Some(&self.emitted_raw)
        } else if text == self.prev_formatted {
            Some(&self.prev_raw)
        } else {
            None
        }
    }

    /// Replays the original host edit against `next_pat` without leaking `prev_pattern`
    /// literals (such as `+1` in `\+1 (999) 999-9999`) as slot data in `next_pat`.
    pub fn apply(&self, state: &mut InputMaskState, next_pat: MaskPattern) -> MaskEditResult {
        if *state.pattern() != next_pat {
            let _ = state.set_pattern(next_pat.clone());
        }
        let _ = state.set_raw(&self.prev_raw);
        let old_chars: Vec<char> = self.prev_formatted.chars().collect();
        let new_chars: Vec<char> = self.next.chars().collect();
        let post_char = self.caret.map(|offset| byte_to_char(&self.next, offset));
        let sel_start = self.prev_anchor.min(self.prev_focus);
        let sel_end = self.prev_anchor.max(self.prev_focus);

        if let Some((start, old_end, new_end)) =
            edit_span(&old_chars, &new_chars, sel_start, sel_end, post_char)
        {
            let old_raw_len = self.prev_raw.chars().count();
            let raw_start = self
                .prev_pattern
                .raw_index_from_display_char(old_raw_len, start);
            let raw_end = self
                .prev_pattern
                .raw_index_from_display_char(old_raw_len, old_end);
            let inserted: String = new_chars[start..new_end].iter().collect();

            if inserted.is_empty() && start < old_end && raw_start == raw_end {
                let next_raw_len = state.raw().chars().count();
                let next_fmt_len = state.formatted().chars().count();
                let disp = next_pat.display_char_from_raw_index(
                    next_fmt_len,
                    next_raw_len,
                    raw_start,
                    false,
                );
                state.set_selection_chars(disp, disp);
                return if sel_start > start {
                    state.apply_backspace()
                } else {
                    state.apply_delete()
                };
            }

            let clean = strip_pattern_literals(&self.prev_pattern, &inserted, raw_start);
            let next_raw_len = state.raw().chars().count();
            let next_fmt_len = state.formatted().chars().count();
            let disp_start = next_pat.display_char_from_raw_index(
                next_fmt_len,
                next_raw_len,
                raw_start,
                false,
            );
            let disp_end = next_pat.display_char_from_raw_index(
                next_fmt_len,
                next_raw_len,
                raw_end,
                false,
            );
            let current = state.formatted();
            let byte_start = char_to_byte(current, disp_start);
            let byte_end = char_to_byte(current, disp_end);
            let mut replayed = String::with_capacity(current.len() + clean.len());
            replayed.push_str(&current[..byte_start]);
            replayed.push_str(&clean);
            replayed.push_str(&current[byte_end..]);
            let caret_byte = byte_start + clean.len();
            state.set_selection_chars(disp_start, disp_end);
            return state.apply_change_at(&replayed, Some(caret_byte));
        }

        let clean = strip_pattern_literals(&self.prev_pattern, &self.next, 0);
        let caret_byte = self.caret.map(|offset| {
            let clamped = char_to_byte(&self.next, byte_to_char(&self.next, offset));
            strip_pattern_literals(&self.prev_pattern, &self.next[..clamped], 0).len()
        });
        let fmt_len = state.formatted().chars().count();
        state.set_selection_chars(0, fmt_len);
        state.apply_change_at(&clean, caret_byte)
    }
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

/// Strips literal runs of `pattern` starting at `start_slot` without truncating
/// past `pattern`'s slot count or dropping characters meant for another pattern.
fn strip_pattern_literals(pattern: &MaskPattern, input: &str, start_slot: usize) -> String {
    let tokens = pattern.tokens();
    let mut token_idx = if start_slot == 0 {
        0
    } else {
        pattern
            .token_index_of_slot(start_slot - 1)
            .map_or(tokens.len(), |i| i + 1)
    };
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

/// A model notification is an answer in the edit's own flush. Later writes
/// must identify an outstanding proposal by its normalized slots.
pub struct Validation {
    /// Last validation state already delivered to callbacks, or `None` after an
    /// unreported evicted transition diverged the editor from callbacks.
    pub last_reported: Option<MaskValidationState>,
    /// Outstanding raw proposals waiting for a parent answer.
    pub pending_edits: VecDeque<String>,
    evicted: VecDeque<u64>,
    /// True while an edit's sibling effects have not settled.
    pub in_edit_flush: bool,
    /// True when the current value is an accepted user edit.
    pub accepted: bool,
    /// Validation transitions waiting to be delivered.
    pub ready: VecDeque<(MaskValidationState, Option<String>)>,
    /// True when the external handle wrote the editor.
    pub editor_write: bool,
    /// True when the displayed value came from an accepted user edit.
    pub user_owned: bool,
    /// One-shot replay of the original host edit after a pattern switch.
    pub replay: Option<Replay>,
}

impl Validation {
    /// Creates validation tracking for a freshly mounted mask.
    pub fn new(last_reported: MaskValidationState) -> Self {
        Self {
            last_reported: Some(last_reported),
            pending_edits: VecDeque::new(),
            evicted: VecDeque::new(),
            in_edit_flush: false,
            accepted: false,
            ready: VecDeque::new(),
            editor_write: false,
            user_owned: false,
            replay: None,
        }
    }

    /// Stable fingerprint for an evicted proposal.
    pub fn fingerprint(raw: &str) -> u64 {
        xxh64(raw.as_bytes(), 0)
    }

    /// Records a raw proposal, evicting the oldest entry when the queue is full.
    pub fn propose(&mut self, raw: String) {
        if self.pending_edits.len() == MAX_OUTSTANDING
            && let Some(evicted) = self.pending_edits.pop_front()
        {
            if self.evicted.len() == MAX_OUTSTANDING {
                self.evicted.pop_front();
            }
            self.evicted.push_back(Self::fingerprint(&evicted));
        }
        self.pending_edits.push_back(raw);
    }

    /// Drops outstanding proposals and evicted fingerprints.
    pub fn clear_answers(&mut self) {
        self.pending_edits.clear();
        self.evicted.clear();
    }

    /// Clears user-owned state after blur, a handle write, or a foreign overwrite.
    pub fn forget_user(&mut self) {
        self.user_owned = false;
        self.replay = None;
        self.clear_answers();
    }

    /// Classifies a parent write against outstanding and evicted proposals.
    pub fn answer_matches(&mut self, raw: &str) -> Answer {
        if self.in_edit_flush {
            self.clear_answers();
            return Answer::Match;
        }
        if self.pending_edits.is_empty() {
            self.forget_user();
            return Answer::Miss;
        }
        // Prefer an exact later answer over a possible truncation of an
        // earlier proposal. A newer answer supersedes older proposals.
        let index = self
            .pending_edits
            .iter()
            .position(|target| target == raw)
            .or_else(|| {
                (!raw.is_empty())
                    .then(|| {
                        self.pending_edits
                            .iter()
                            .position(|target| target.starts_with(raw))
                    })
                    .flatten()
            });
        if let Some(index) = index {
            self.pending_edits.drain(..=index);
            self.evicted.clear();
            Answer::Match
        } else if self.evicted.contains(&Self::fingerprint(raw)) {
            Answer::Evicted
        } else {
            self.forget_user();
            Answer::Miss
        }
    }

    /// Queues a validation transition when the accepted state changed.
    pub fn capture(&mut self, state: &InputMaskState, complete: bool) {
        if !std::mem::take(&mut self.accepted) {
            return;
        }
        let current = state.validation();
        if self.last_reported != Some(current) {
            self.last_reported = Some(current);
            let text = (complete && current.is_complete()).then(|| state.formatted().to_owned());
            self.ready.push_back((current, text));
        }
    }
}
