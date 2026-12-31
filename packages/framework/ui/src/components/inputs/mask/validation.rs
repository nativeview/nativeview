//! Outstanding parent answers, evicted proposal fingerprints, and validation lifecycle state.

use std::borrow::Cow;
use std::collections::VecDeque;

use nativeview_abi::xxh64;
use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskValidationState,
};
use nativeview_reactive::{StoredValue, has_pending_effects, on_post_mount};

use crate::components::inputs::mask::replay::Replay;

const MAX_OUTSTANDING: usize = 16;

/// Pre-sanitized value currently held by the active controlled prop (`raw_value` or `value`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParentValue {
    /// Exact controlled string before mask sanitization or formatting.
    pub text: String,
    /// `true` when read from `raw_value`, `false` when read from `value`.
    pub is_raw: bool,
}

/// Outstanding proposal recorded with both its raw slots and formatted display so formatted
/// `.value(model)` replies match even after `replay` is cleared or superseded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingProposal {
    /// Unmasked raw slot characters proposed by the edit.
    pub raw: String,
    /// Formatted display string proposed by the edit.
    pub formatted: String,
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
    /// Outstanding proposals waiting for a parent answer.
    pub pending_edits: VecDeque<PendingProposal>,
    evicted: VecDeque<(u64, u64)>,
    /// True while any `on_change` / `on_raw_change` callback's flush has not settled yet.
    pub in_change_flush: bool,
    /// True while a raw edit's sibling effects have not settled.
    pub in_edit_flush: bool,
    /// True when the current value is an accepted user edit.
    pub accepted: bool,
    /// Validation transitions waiting to be delivered.
    pub ready: VecDeque<(MaskValidationState, Option<String>)>,
    /// Last `InputMaskState::write_epoch` produced by `InputMask` itself (or observed in the
    /// handle effect), detecting every external handle mutation with zero allocation.
    last_internal_epoch: u64,
    /// Parent value already accepted during the active `in_edit_flush`, preventing a subsequent
    /// refused replay or second edit in the same flush from misclassifying Wave 1 as a refusal.
    accepted_parent: Option<ParentValue>,
    /// Unchanged parent text recorded when a controlled edit was refused during `in_edit_flush`,
    /// preventing an explicit reassertion `model.set(old)` from self-accepting in Wave 1.
    refused_parent: Option<ParentValue>,
    /// True when the displayed value came from an accepted user edit.
    pub user_owned: bool,
    /// One-shot replay of the original host edit after a pattern switch.
    pub replay: Option<Replay>,
    /// Monotonic input epoch preventing a deferred pre-edit blur from wiping a newer edit.
    pub edit_epoch: u64,
    /// True while a deferred blur is waiting to run in `on_post_mount`.
    pub blur_pending: bool,
    /// FIFO queue of deferred terminal callbacks (`on_blur` / `on_submit`), pumped one per round
    /// so a `Show` unmount inside the first terminal cancels subsequent terminals.
    pub deferred_terminals: VecDeque<Box<dyn FnOnce()>>,
    /// True while a round-by-round terminal pump is scheduled.
    pub terminal_pump_scheduled: bool,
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
            last_internal_epoch: 0,
            accepted_parent: None,
            refused_parent: None,
            user_owned: false,
            replay: None,
            edit_epoch: 0,
            blur_pending: false,
            deferred_terminals: VecDeque::new(),
            terminal_pump_scheduled: false,
        }
    }

    /// Creates validation tracking seeded with the initial editor epoch.
    pub fn from_state(state: &InputMaskState) -> Self {
        let mut v = Self::new(state.validation());
        v.last_internal_epoch = state.write_epoch();
        v
    }

    /// Stable fingerprint for an evicted proposal.
    pub fn fingerprint(raw: &str) -> u64 {
        xxh64(raw.as_bytes(), 0)
    }

    /// Records a proposal, evicting the oldest entry when the queue is full.
    pub fn propose(&mut self, raw: String, formatted: String) {
        if self.pending_edits.len() == MAX_OUTSTANDING
            && let Some(evicted) = self.pending_edits.pop_front()
        {
            if self.evicted.len() == MAX_OUTSTANDING {
                self.evicted.pop_front();
            }
            self.evicted.push_back((
                Self::fingerprint(&evicted.raw),
                Self::fingerprint(&evicted.formatted),
            ));
        }
        self.pending_edits
            .push_back(PendingProposal { raw, formatted });
    }

    /// Drops outstanding proposals and evicted fingerprints.
    pub fn clear_answers(&mut self) {
        self.pending_edits.clear();
        self.evicted.clear();
        self.refused_parent = None;
    }

    /// Clears user-owned and pending acceptance state after blur, a handle write, or a foreign overwrite.
    pub fn forget_user(&mut self) {
        self.user_owned = false;
        self.accepted = false;
        self.accepted_parent = None;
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

    /// Clears any settled one-shot replay once no edit flush remains active and either no pending
    /// parent answer remains or the stash already replayed once.
    pub fn settle_replay_if_idle(&mut self) {
        if !self.in_edit_flush
            && (self.pending_edits.is_empty() || self.replay.as_ref().is_some_and(|s| s.replayed))
        {
            self.replay = None;
        }
    }

    /// Ends the current change/edit flush round before post-mount delivery.
    pub fn finish_change_flush(&mut self) {
        self.in_change_flush = false;
        self.in_edit_flush = false;
        self.refused_parent = None;
        self.accepted_parent = None;
    }

    /// Checks whether an external `InputMaskHandle` write advanced `write_epoch` since our last
    /// recorded internal write, forgetting user ownership with zero allocation.
    pub fn detect_external_handle(&mut self, state: &InputMaskState) {
        let epoch = state.write_epoch();
        if epoch != self.last_internal_epoch {
            self.forget_user();
            self.last_reported = Some(state.validation());
            self.last_internal_epoch = epoch;
        }
    }

    /// Records the `write_epoch` produced by `InputMask`'s own internal write.
    pub fn record_editor_epoch(&mut self, epoch: u64) {
        self.last_internal_epoch = epoch;
    }

    /// Reconciles the external-handle reactive effect against our last recorded internal write,
    /// forgetting pending user state even when a controlled write is held during IME composition.
    pub fn reconcile_handle_effect(&mut self, state: &InputMaskState) {
        self.detect_external_handle(state);
    }

    /// Records acceptance or pending-proposal state right after an edit reconciles with the parent,
    /// classifying refusal from the pre-sanitized parent value rather than post-projection slots.
    pub fn on_edit_reconciled(
        &mut self,
        prev_val: MaskValidationState,
        res_raw: &str,
        res_formatted: &str,
        prev_parent: Option<&ParentValue>,
        next_parent: Option<&ParentValue>,
    ) {
        if !self.in_edit_flush && self.pending_edits.is_empty() && !self.accepted {
            self.last_reported = Some(prev_val);
        }
        self.in_edit_flush = true;
        let parent_echoed = next_parent
            .is_some_and(|p| p.text == res_raw || (!p.is_raw && p.text == res_formatted));
        let parent_unchanged = prev_parent.is_some() && next_parent == prev_parent;
        if !parent_echoed && parent_unchanged {
            if self.accepted_parent.is_none() {
                self.refused_parent = next_parent.cloned();
            }
            self.propose(res_raw.to_owned(), res_formatted.to_owned());
        } else {
            self.clear_answers();
            self.accepted = true;
            self.accepted_parent = next_parent.cloned();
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

    fn pre_sanitized_raw<'a>(
        &'a self,
        pattern: &MaskPattern,
        parent: Option<&'a ParentValue>,
    ) -> Option<Cow<'a, str>> {
        let parent = parent?;
        if parent.is_raw {
            return Some(Cow::Borrowed(parent.text.as_str()));
        }
        if let Some(stash) = &self.replay {
            if let Some(echo) = stash.echo_raw(pattern, &parent.text) {
                return Some(Cow::Borrowed(echo));
            }
            if *pattern != stash.prev_pattern {
                return Some(Cow::Owned(stash.prev_pattern.extract_raw(&parent.text)));
            }
        }
        None
    }

    /// Classifies a parent write against outstanding and evicted proposals, matching pre-sanitized
    /// parent text and stored formatted proposals even after `replay` is cleared.
    pub fn answer_matches(
        &mut self,
        pattern: &MaskPattern,
        raw: &str,
        parent: Option<&ParentValue>,
    ) -> Answer {
        if self.in_edit_flush {
            if self.refused_parent.is_some() && self.refused_parent.as_ref() == parent {
                self.forget_user();
                return Answer::Miss;
            }
            let echoed_prior_accept = self.accepted_parent.is_some()
                && self.accepted_parent.as_ref() == parent
                && !self.pending_edits.is_empty();
            if !echoed_prior_accept {
                self.clear_answers();
            }
            return Answer::Match;
        }
        if self.pending_edits.is_empty() {
            self.forget_user();
            return Answer::Miss;
        }
        let pre = self.pre_sanitized_raw(pattern, parent);
        let pre_str = pre.as_deref();
        let parent_text = parent.map(|p| p.text.as_str());
        let is_value_parent = parent.is_some_and(|p| !p.is_raw);
        let projected = |target: &str| {
            self.replay
                .as_ref()
                .map(|stash| stash.project_raw(pattern, target))
        };
        let index = self
            .pending_edits
            .iter()
            .position(|target| {
                if target.raw.is_empty() {
                    return raw.is_empty() && parent_text.is_none_or(str::is_empty);
                }
                target.raw == raw
                    || pre_str.is_some_and(|p| !p.is_empty() && target.raw == p)
                    || (is_value_parent
                        && parent_text.is_some_and(|t| {
                            !t.is_empty() && (target.formatted == t || target.raw == t)
                        }))
                    || (!raw.is_empty()
                        && (pattern.sanitize_raw(&target.raw) == raw
                            || projected(&target.raw).as_deref() == Some(raw)))
            })
            .or_else(|| {
                let allow_raw = !raw.is_empty();
                let allow_pre = pre_str.is_some_and(|p| !p.is_empty());
                let allow_val = is_value_parent && parent_text.is_some_and(|t| !t.is_empty());
                (allow_raw || allow_pre || allow_val)
                    .then(|| {
                        self.pending_edits.iter().position(|target| {
                            !target.raw.is_empty()
                                && ((allow_raw
                                    && (target.raw.starts_with(raw)
                                        || pattern.sanitize_raw(&target.raw).starts_with(raw)
                                        || projected(&target.raw)
                                            .is_some_and(|p| p.starts_with(raw))))
                                    || pre_str
                                        .is_some_and(|p| !p.is_empty() && target.raw.starts_with(p))
                                    || (allow_val
                                        && parent_text.is_some_and(|t| {
                                            target.formatted.starts_with(t)
                                                || target.raw.starts_with(t)
                                        })))
                        })
                    })
                    .flatten()
            });
        if let Some(index) = index {
            self.pending_edits.drain(..=index);
            self.evicted.clear();
            Answer::Match
        } else {
            let raw_fp = (!raw.is_empty()).then(|| Self::fingerprint(raw));
            let empty_fp =
                (raw.is_empty() && parent_text.is_none_or(str::is_empty)).then(|| Self::fingerprint(""));
            let pre_fp = pre_str.filter(|p| !p.is_empty()).map(Self::fingerprint);
            let val_fp = is_value_parent
                .then_some(parent_text)
                .flatten()
                .filter(|t| !t.is_empty())
                .map(Self::fingerprint);
            if self.evicted.iter().any(|&(r_fp, f_fp)| {
                raw_fp == Some(r_fp)
                    || empty_fp == Some(r_fp)
                    || pre_fp == Some(r_fp)
                    || val_fp.is_some_and(|fp| fp == f_fp || fp == r_fp)
            }) {
                Answer::Evicted
            } else {
                self.forget_user();
                Answer::Miss
            }
        }
    }

    /// Reconciles a controlled parent notification against pending answers.
    /// Returns `(should_try_replay, should_schedule_deliver)`.
    pub fn reconcile_parent(
        &mut self,
        state: &InputMaskState,
        parent: Option<&ParentValue>,
    ) -> (bool, bool) {
        let pre = self
            .pre_sanitized_raw(state.pattern(), parent)
            .map(Cow::into_owned);
        match self.answer_matches(state.pattern(), state.raw(), parent) {
            Answer::Match => {
                self.accepted = true;
                self.user_owned = true;
                if state.raw().is_empty()
                    && let Some(stash) = &self.replay
                    && let Some(emitted) = stash.emitted_raw()
                    && !emitted.is_empty()
                {
                    let exact_echo = pre.as_deref() == Some(emitted)
                        || parent.is_some_and(|p| {
                            !p.is_raw && stash.emitted_formatted() == Some(p.text.as_str())
                        });
                    if !exact_echo {
                        self.replay = None;
                    }
                }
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
/// mutation via an external handle and recording the resulting `write_epoch` afterward.
pub fn write_mask<R>(
    mask_handle: InputMaskHandle,
    has_external_handle: bool,
    validation: StoredValue<Validation>,
    f: impl FnOnce(&mut InputMaskState) -> R,
) -> Option<R> {
    if has_external_handle {
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| v.detect_external_handle(state));
        });
    }
    let out = mask_handle.write(f)?;
    if has_external_handle {
        let epoch = mask_handle.write_epoch();
        let _ = validation.try_write(|v| v.record_editor_epoch(epoch));
    }
    Some(out)
}

/// Syncs a controlled parent value into `mask_handle`, keeping parent writes separate from IME
/// preedit and resolving formatted echoes of pre-switch displays via `Validation::replay`.
pub fn sync_external_value(
    mask_handle: InputMaskHandle,
    has_external_handle: bool,
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    text: &str,
    raw: bool,
) -> Option<MaskEditResult> {
    let resolved: Option<String> = if raw {
        None
    } else {
        mask_handle
            .with_untracked(|s| {
                validation
                    .try_with(|v| {
                        v.replay
                            .as_ref()
                            .and_then(|stash| stash.echo_raw(s.pattern(), text))
                            .map(str::to_owned)
                    })
                    .ok()
                    .flatten()
            })
            .flatten()
    };
    let (text, raw) = match resolved.as_deref() {
        Some(echo_raw) => (echo_raw, true),
        None => (text, raw),
    };
    let (composing, changed) = mask_handle.with_untracked(|s| {
        let changed = if s.raw() == text {
            !s.matches_raw(text)
        } else if raw {
            !s.matches_raw(&s.pattern().sanitize_raw(text))
        } else {
            s.committed_formatted() != text && !s.matches_raw(&s.pattern().extract_raw(text))
        };
        (s.is_composing(), changed)
    })?;
    pending.set(composing && changed);
    if composing && changed {
        let _ = mask_handle.with(InputMaskState::is_composing);
        None
    } else if changed {
        write_mask(mask_handle, has_external_handle, validation, |s| {
            if raw {
                s.set_raw(text)
            } else {
                s.set_value(text)
            }
        })
    } else {
        None
    }
}

fn pump_deferred_terminal(validation: StoredValue<Validation>) {
    if !validation.is_alive() {
        return;
    }
    let next = validation
        .try_write(|v| {
            v.terminal_pump_scheduled = false;
            v.deferred_terminals.pop_front()
        })
        .ok()
        .flatten();
    if let Some(action) = next {
        action();
    }
    let schedule_next = validation
        .try_write(|v| {
            if !v.deferred_terminals.is_empty() && !v.terminal_pump_scheduled {
                v.terminal_pump_scheduled = true;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if schedule_next {
        on_post_mount(move || pump_deferred_terminal(validation));
    }
}

/// Reports whether a terminal (`on_blur` / `on_submit`) must defer behind pending reactive work
/// or an already-queued terminal rather than running synchronously in host order.
pub fn should_defer_terminal(validation: StoredValue<Validation>, pending: StoredValue<bool>) -> bool {
    pending.try_with(|p| *p) == Ok(true)
        || validation
            .try_with(|v| {
                v.in_change_flush || v.terminal_pump_scheduled || !v.deferred_terminals.is_empty()
            })
            .unwrap_or(false)
        || has_pending_effects()
}

/// Runs `action` immediately when the mask and reactive runtime are at rest (preserving exact
/// host event order), or queues it into `Validation::deferred_terminals` to pump one terminal
/// per post-mount round after Wave 1 reconcile and Round 1 `deliver()` so any `Show` unmount
/// cancels subsequent terminals.
pub fn defer_after_deliver(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    deliver: impl Fn() + 'static,
    action: impl FnOnce() + 'static,
) {
    if !should_defer_terminal(validation, pending) {
        action();
        return;
    }
    let has_pending_ime = pending.try_with(|p| *p) == Ok(true);
    let schedule_pump = validation
        .try_write(|v| {
            v.deferred_terminals.push_back(Box::new(action));
            if !v.terminal_pump_scheduled {
                v.terminal_pump_scheduled = true;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if schedule_pump {
        on_post_mount(move || {
            if validation.is_alive() {
                if has_pending_ime {
                    deliver();
                }
                on_post_mount(move || pump_deferred_terminal(validation));
            }
        });
    }
}
