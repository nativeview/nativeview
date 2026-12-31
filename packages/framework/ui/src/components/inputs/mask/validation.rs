//! Outstanding parent answers, evicted proposal fingerprints, and validation lifecycle state.

use std::collections::VecDeque;

use nativeview_abi::xxh64;
use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskPattern, MaskValidationState,
};
use nativeview_reactive::{StoredValue, on_post_mount};

use crate::components::inputs::mask::replay::Replay;

const MAX_OUTSTANDING: usize = 16;

#[derive(PartialEq, Eq)]
struct EditorSnapshot {
    raw: String,
    formatted: String,
    pattern: MaskPattern,
    composing: bool,
}

impl EditorSnapshot {
    fn capture(state: &InputMaskState) -> Self {
        Self {
            raw: state.raw().to_owned(),
            formatted: state.formatted().to_owned(),
            pattern: state.pattern().clone(),
            composing: state.is_composing(),
        }
    }
}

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
    /// Last editor state observed or written by `InputMask` itself so same-wave sibling
    /// mutations through an external `InputMaskHandle` (in either mount order) are detected.
    editor_state: Option<EditorSnapshot>,
    /// True when `InputMask` wrote the handle since the last handle-effect run.
    editor_dirty: bool,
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
            editor_state: None,
            editor_dirty: false,
            user_owned: false,
            replay: None,
            edit_epoch: 0,
            blur_pending: false,
        }
    }

    /// Creates validation tracking seeded with the initial editor snapshot.
    pub fn from_state(state: &InputMaskState) -> Self {
        let mut v = Self::new(state.validation());
        v.editor_state = Some(EditorSnapshot::capture(state));
        v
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

    /// Checks before an internal write whether a sibling mutated the external handle earlier in
    /// the same wave, forgetting user ownership before our write overwrites the snapshot.
    pub fn detect_external_handle(&mut self, state: &InputMaskState) {
        if let Some(expected) = &self.editor_state
            && *expected != EditorSnapshot::capture(state)
        {
            self.forget_user();
            self.last_reported = Some(state.validation());
        }
    }

    /// Records the editor state just written by `InputMask` itself.
    pub fn record_editor_state(&mut self, state: &InputMaskState) {
        self.editor_state = Some(EditorSnapshot::capture(state));
        self.editor_dirty = true;
    }

    /// Reconciles the external-handle reactive effect against our last recorded internal write.
    pub fn reconcile_handle_effect(&mut self, state: &InputMaskState, pending: bool) {
        let ours = std::mem::take(&mut self.editor_dirty);
        let actual = EditorSnapshot::capture(state);
        if !pending && (!ours || self.editor_state.as_ref() != Some(&actual)) {
            self.forget_user();
            self.last_reported = Some(state.validation());
        }
        self.editor_state = Some(actual);
    }

    /// Records acceptance or pending-proposal state right after a raw edit reconciles with the parent.
    pub fn on_edit_reconciled(
        &mut self,
        state: &InputMaskState,
        prev_val: MaskValidationState,
        prev_raw: &str,
        res_raw: &str,
        is_controlled: bool,
        parent_echoed: bool,
    ) {
        if !self.in_edit_flush && self.pending_edits.is_empty() && !self.accepted {
            self.last_reported = Some(prev_val);
        }
        self.in_edit_flush = true;
        let matches_prev = state.raw() == state.pattern().sanitize_raw(prev_raw)
            || self
                .replay
                .as_ref()
                .is_some_and(|s| s.matches_raw(state.pattern(), state.raw(), prev_raw));
        if is_controlled && !parent_echoed && state.raw() != res_raw && matches_prev {
            self.propose(res_raw.to_owned());
        } else {
            self.clear_answers();
            self.accepted = true;
            self.user_owned = true;
        }
    }

    /// Updates validation tracking after an external pattern update; returns `true` when `deliver`
    /// should be scheduled on post-mount.
    pub fn on_pattern_switched(
        &mut self,
        state: &InputMaskState,
        held: bool,
        composing: bool,
    ) -> bool {
        if self.user_owned && !held && !composing {
            self.accepted = true;
            !self.in_change_flush
        } else {
            if !self.user_owned {
                self.last_reported = Some(state.validation());
            }
            false
        }
    }

    /// Classifies a parent write against outstanding and evicted proposals.
    pub fn answer_matches(&mut self, pattern: &MaskPattern, raw: &str) -> Answer {
        if self.in_edit_flush {
            self.clear_answers();
            return Answer::Match;
        }
        if self.pending_edits.is_empty() {
            self.forget_user();
            return Answer::Miss;
        }
        let projected = |target: &str| {
            self.replay
                .as_ref()
                .map(|stash| stash.project_raw(pattern, target))
        };
        // Prefer an exact later answer over a possible truncation of an earlier proposal,
        // allowing `pattern` to normalize a proposal emitted under the previous pattern.
        let index = self
            .pending_edits
            .iter()
            .position(|target| {
                target == raw
                    || (!raw.is_empty()
                        && (pattern.sanitize_raw(target) == raw
                            || projected(target).as_deref() == Some(raw)))
            })
            .or_else(|| {
                (!raw.is_empty())
                    .then(|| {
                        self.pending_edits.iter().position(|target| {
                            target.starts_with(raw)
                                || pattern.sanitize_raw(target).starts_with(raw)
                                || projected(target).is_some_and(|p| p.starts_with(raw))
                        })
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
        match self.answer_matches(state.pattern(), state.raw()) {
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

/// Writes `mask_handle` on behalf of `InputMask`, checking first for any earlier same-wave
/// mutation via an external handle and recording the resulting snapshot afterward.
pub fn write_mask<R>(
    mask_handle: InputMaskHandle,
    has_external_handle: bool,
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    f: impl FnOnce(&mut InputMaskState) -> R,
) -> Option<R> {
    if has_external_handle && pending.try_with(|p| *p) != Ok(true) {
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| v.detect_external_handle(state));
        });
    }
    let out = mask_handle.write(f)?;
    if has_external_handle {
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| v.record_editor_state(state));
        });
    }
    Some(out)
}

/// Runs `action` immediately at rest, or in a second `on_post_mount` round after `deliver` so any
/// `Show` unmount triggered inside `on_change`, `on_validation_change`, or `on_complete` cancels
/// same-batch `on_blur` and `on_submit` callbacks.
pub fn defer_after_deliver(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    deliver: impl Fn() + 'static,
    action: impl FnOnce() + 'static,
) {
    if pending.try_with(|p| *p) == Ok(true) {
        on_post_mount(move || {
            if validation.is_alive() {
                deliver();
                on_post_mount(move || {
                    if validation.is_alive() {
                        action();
                    }
                });
            }
        });
    } else if validation.try_with(|v| v.in_change_flush) == Ok(true) {
        on_post_mount(move || {
            if validation.is_alive() {
                on_post_mount(move || {
                    if validation.is_alive() {
                        action();
                    }
                });
            }
        });
    } else {
        action();
    }
}
