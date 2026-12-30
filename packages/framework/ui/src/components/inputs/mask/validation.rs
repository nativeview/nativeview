//! Outstanding parent answers, evicted proposal fingerprints, and one-shot pattern replay.

use std::collections::VecDeque;

use nativeview_abi::xxh64;
use nativeview_primitives::input_mask::{InputMaskState, MaskPattern, MaskValidationState};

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
    /// Selection anchor before the edit.
    pub prev_anchor: usize,
    /// Selection focus before the edit.
    pub prev_focus: usize,
    /// Pattern that truncated the original edit.
    pub prev_pattern: MaskPattern,
    /// Raw slots emitted under `prev_pattern`.
    pub emitted_raw: String,
}

/// A model notification is an answer in the edit's own flush. Later writes
/// must identify an outstanding proposal by its normalized slots.
pub struct Validation {
    /// Last validation state already delivered to callbacks.
    pub last_reported: MaskValidationState,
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
    /// True after `on_blur` has already been delivered for this edit.
    pub blur_done: bool,
}

impl Validation {
    /// Creates validation tracking for a freshly mounted mask.
    pub fn new(last_reported: MaskValidationState) -> Self {
        Self {
            last_reported,
            pending_edits: VecDeque::new(),
            evicted: VecDeque::new(),
            in_edit_flush: false,
            accepted: false,
            ready: VecDeque::new(),
            editor_write: false,
            user_owned: false,
            replay: None,
            blur_done: false,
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
            return Answer::Miss;
        }
        // Prefer an exact later answer over a possible truncation of an
        // earlier proposal. A newer answer supersedes older proposals.
        let index = self
            .pending_edits
            .iter()
            .position(|target| target == raw)
            .or_else(|| {
                self.pending_edits
                    .iter()
                    .position(|target| target.starts_with(raw))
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
        if self.last_reported != current {
            self.last_reported = current;
            let text = (complete && current.is_complete()).then(|| state.formatted().to_owned());
            self.ready.push_back((current, text));
        }
    }
}
