//! Outstanding parent answers, evicted proposal fingerprints, and validation lifecycle state.

use std::collections::VecDeque;

use nativeview_abi::xxh64;
use nativeview_primitives::input_mask::{InputMaskState, MaskValidationState};

use crate::components::inputs::mask::replay::Replay;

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

/// A model notification is an answer in the edit's own flush. Later writes
/// must identify an outstanding proposal by its normalized slots.
pub struct Validation {
    /// Last validation state already delivered to callbacks, or `None` after an
    /// unreported evicted transition diverged the editor from callbacks.
    pub last_reported: Option<MaskValidationState>,
    /// Outstanding raw proposals waiting for a parent answer.
    pub pending_edits: VecDeque<String>,
    evicted: VecDeque<u64>,
    /// True while any `on_change` / `on_raw_change` callback's flush has not settled yet.
    pub in_change_flush: bool,
    /// True while a raw edit's sibling effects have not settled.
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
    /// Monotonic input epoch preventing a deferred pre-edit blur from wiping a newer edit.
    pub edit_epoch: u64,
    /// True while a deferred blur is waiting to run in `on_post_mount`.
    pub blur_pending: bool,
}

impl Validation {
    /// Creates validation tracking for a freshly mounted mask.
    pub fn new(last_reported: MaskValidationState) -> Self {
        Self {
            last_reported: Some(last_reported),
            pending_edits: VecDeque::new(),
            evicted: VecDeque::new(),
            in_change_flush: false,
            in_edit_flush: false,
            accepted: false,
            ready: VecDeque::new(),
            editor_write: false,
            user_owned: false,
            replay: None,
            edit_epoch: 0,
            blur_pending: false,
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

    /// Clears user-owned and pending acceptance state after blur, a handle write, or a foreign overwrite.
    pub fn forget_user(&mut self) {
        self.user_owned = false;
        self.accepted = false;
        self.replay = None;
        self.clear_answers();
    }

    /// Advances the input epoch and forgets pre-blur state if a newer edit follows a deferred blur.
    pub fn begin_input_event(&mut self) {
        self.edit_epoch = self.edit_epoch.wrapping_add(1);
        if std::mem::take(&mut self.blur_pending) {
            self.forget_user();
        }
    }

    /// Completes a blur only clearing user state if no newer edit/composition started after it.
    pub fn finish_deferred_blur(&mut self, blur_epoch: u64) {
        if self.edit_epoch == blur_epoch {
            self.blur_pending = false;
            self.forget_user();
        }
    }

    /// Clears any settled one-shot replay once no edit flush or pending parent answer remains.
    pub fn settle_replay_if_idle(&mut self) {
        if !self.in_edit_flush && self.pending_edits.is_empty() {
            self.replay = None;
        }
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

    /// Reconciles a controlled parent notification against pending answers.
    /// Returns `(should_try_replay, should_schedule_deliver)`.
    pub fn reconcile_parent(&mut self, state: &InputMaskState) -> (bool, bool) {
        match self.answer_matches(state.raw()) {
            Answer::Match => {
                self.accepted = true;
                self.user_owned = true;
                let matched = self.replay.as_ref().is_some_and(|s| !s.replayed);
                let need_deliver = !self.in_edit_flush;
                (matched, need_deliver)
            }
            Answer::Evicted => {
                if !self.in_edit_flush
                    && !self.accepted
                    && self.last_reported != Some(state.validation())
                {
                    self.last_reported = None;
                }
                (false, false)
            }
            Answer::Miss if !self.in_edit_flush && !self.accepted => {
                self.last_reported = Some(state.validation());
                (false, false)
            }
            Answer::Miss => (false, false),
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
