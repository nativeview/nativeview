//! Outstanding parent answers, evicted proposal fingerprints, and validation lifecycle state.

use std::borrow::Cow;
use std::collections::VecDeque;

use nativeview_abi::xxh64;
use nativeview_primitives::input_mask::{InputMaskState, MaskPattern, MaskValidationState};
use nativeview_reactive::{EffectId, ScopeId, SharedAtomBridge, Trigger, scope_fault_epoch};

use crate::components::inputs::mask::binding::BindingKind;
use crate::components::inputs::mask::replay::Replay;

const MAX_OUTSTANDING: usize = 16;

fn same_parent_unchanged(
    ref_dc: u64,
    ref_kind: BindingKind,
    cur_dc: u64,
    cur_kind: BindingKind,
) -> bool {
    match (ref_kind, cur_kind) {
        (BindingKind::NoSameValueRefusal, BindingKind::NoSameValueRefusal) => true,
        (BindingKind::Direct(rv), BindingKind::Direct(cv)) if rv != 0 && cv != 0 => cv == rv,
        _ => cur_dc <= ref_dc,
    }
}

/// Pre-sanitized value currently held by the active controlled prop (`raw_value` or `value`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParentValue {
    /// Exact controlled string before mask sanitization or formatting.
    pub text: String,
    /// `true` when read from `raw_value`, `false` when read from `value`.
    pub is_raw: bool,
}

/// Outstanding proposal recorded with its raw slots, formatted display, and originating pattern
/// so formatted `.value(model)` replies match accurately even after `replay` is cleared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingProposal {
    /// Unmasked raw slot characters proposed by the edit.
    pub raw: String,
    /// Formatted display string proposed by the edit.
    pub formatted: String,
    /// Pattern active when `formatted` was produced, used to reject literal-only prefixes.
    pub pattern: MaskPattern,
}

/// Validation transition captured at a specific `edit_epoch` so pre-change terminals only flush
/// transitions captured before them.
pub struct ReadyTransition {
    /// `last_reported` value prior to capturing this transition, restored if aborted undelivered.
    pub prev_reported: Option<MaskValidationState>,
    /// Captured validation state.
    pub status: MaskValidationState,
    /// Optional formatted completion string when `on_complete` is bound.
    pub complete: Option<String>,
    /// Input `edit_epoch` active when this transition was captured.
    pub epoch: u64,
}

/// Queued terminal action (`on_blur` / `on_submit`) tagged with the input `edit_epoch` active
/// when it arrived so pre-change terminals still run before a later change's delivery if an
/// enclosing `Show` stays alive across the batch.
pub struct DeferredTerminal {
    /// Input epoch at the time this terminal arrived.
    pub epoch: u64,
    /// Callback to execute when causal predecessors have settled.
    pub action: Box<dyn FnOnce()>,
}

/// Resume closure parked across a payload-less `flush()`, tagged with the scope's monotonic
/// `fault_epoch` at park time so any fault occurring while parked discards the stale closure
/// instead of resurrecting aborted Frame-1 callbacks after recovery.
pub struct ParkedResume {
    /// `scope_fault_epoch(mask_scope)` captured when the callback was parked.
    pub fault_epoch: u64,
    /// Deferred resume closure to post once `flush_with_payload` resolves ancestor owners.
    pub cb: Box<dyn FnOnce()>,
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
    /// Scope owning this `InputMask` instance, used to detect pending enclosing unmounts.
    pub mask_scope: ScopeId,
    /// Optional surface [`SharedAtomBridge`] synced on UI-thread checks so `SharedSignal::set`
    /// notifications become visible immediately inside the current host event batch.
    pub shared_bridge: Option<SharedAtomBridge>,
    /// Controlled parent reconciliation effect, if mounted in controlled mode.
    pub reconcile_effect: Option<EffectId>,
    /// Reactive pattern synchronization effect.
    pub pattern_effect: Option<EffectId>,
    /// Dirty count, active binding kind, and parent snapshot already settled eagerly before
    /// a same-batch edit.
    pub pre_blur_settled: Option<(u64, BindingKind, Option<ParentValue>)>,
    /// Dirty count of `pattern_effect` already settled eagerly before a same-batch edit.
    pub pre_blur_pattern_settled: Option<u64>,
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
    /// Last parent value and active binding kind reconciled by `reconcile_effect` or
    /// `settle_effects`, enabling out-of-flush early cutoff for unchanged `Memo`/`Static` and
    /// same-version direct `value` bindings across incidental `raw_value(None)` writes.
    pub last_reconciled_parent: Option<(Option<ParentValue>, BindingKind)>,
    /// Validation transitions waiting to be delivered.
    pub ready: VecDeque<ReadyTransition>,
    /// Last `InputMaskState::write_epoch` produced by `InputMask` itself (or observed in the
    /// handle effect), detecting every external handle mutation with zero allocation.
    last_internal_epoch: u64,
    /// Parent value already accepted during the active `in_edit_flush`, preventing a subsequent
    /// refused replay or second edit in the same flush from misclassifying Wave 1 as a refusal.
    accepted_parent: Option<ParentValue>,
    /// Unchanged parent text, baseline `(dirty_count, active_binding_kind)`, and whether an
    /// explicit refusal already happened synchronously during the callback.
    refused_parent: Option<(ParentValue, u64, BindingKind, bool)>,
    /// True when the displayed value came from an accepted user edit.
    pub user_owned: bool,
    /// One-shot replay of the original host edit after a pattern switch.
    pub replay: Option<Replay>,
    /// Monotonic input epoch preventing a deferred pre-edit blur from wiping a newer edit.
    pub edit_epoch: u64,
    /// True while a deferred blur is waiting to run in `on_post_mount`.
    pub blur_pending: bool,
    /// FIFO queue of deferred terminal callbacks (`on_blur` / `on_submit`).
    pub deferred_terminals: VecDeque<DeferredTerminal>,
    /// True while a post-mount terminal pump hook is scheduled.
    pub terminal_pump_scheduled: bool,
    /// Monotonic generation token invalidating aborted/superseded terminal pump hooks.
    pub terminal_pump_gen: u64,
    /// True if a queued terminal arrived while an IME-held write needed Round-1 delivery.
    pub pump_deliver_ime: bool,
    /// True while `pump_pre_edit_and_deliver` is yielding across post-mount rounds so
    /// `pump_deferred_terminal` waits until pre-edit delivery finishes.
    pub pre_edit_pump_active: bool,
    /// Monotonic generation token identifying the single active `pump_pre_edit_and_deliver` owner.
    pub pre_edit_pump_gen: u64,
    /// Monotonic generation token invalidating superseded `ChangeFlush` post-mount hooks.
    pub change_flush_gen: u64,
    /// Monotonic generation token identifying the active guarded `Deliver` post-mount hook.
    pub deliver_hook_gen: u64,
    /// True after a batch aborted while the editor may have diverged from `last_reported`.
    pub aborted_undelivered: bool,
    /// Last observed `scope_fault_epoch(mask_scope)`, used to purge stale pre-fault state.
    pub last_fault_epoch: u64,
    /// Number of consecutive non-causal wave-only yields spent in the active terminal pump cycle.
    pub wave_yields: u8,
    /// Lazily created trigger bridging a payload-less `flush()` with pending `WithPayload`
    /// ancestor unmounts (`Show`/`ErrorBoundary`) onto the next `flush_with_payload`.
    pub payload_resume_trigger: Option<Trigger>,
    /// Resume closures queued to run after the next `flush_with_payload` wave finishes.
    pub payload_resume_callbacks: VecDeque<ParkedResume>,
}

impl Validation {
    /// Creates validation tracking for a freshly mounted mask.
    pub fn new(
        last_reported: MaskValidationState,
        mask_scope: ScopeId,
        shared_bridge: Option<SharedAtomBridge>,
    ) -> Self {
        Self {
            mask_scope,
            shared_bridge,
            reconcile_effect: None,
            pattern_effect: None,
            pre_blur_settled: None,
            pre_blur_pattern_settled: None,
            last_reported: Some(last_reported),
            pending_edits: VecDeque::new(),
            evicted: VecDeque::new(),
            in_change_flush: false,
            in_edit_flush: false,
            accepted: false,
            last_reconciled_parent: None,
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
            terminal_pump_gen: 0,
            pump_deliver_ime: false,
            pre_edit_pump_active: false,
            pre_edit_pump_gen: 0,
            change_flush_gen: 0,
            deliver_hook_gen: 0,
            aborted_undelivered: false,
            last_fault_epoch: scope_fault_epoch(mask_scope),
            wave_yields: 0,
            payload_resume_trigger: None,
            payload_resume_callbacks: VecDeque::new(),
        }
    }

    /// Creates validation tracking seeded with the initial editor epoch.
    pub fn from_state(
        state: &InputMaskState,
        mask_scope: ScopeId,
        shared_bridge: Option<SharedAtomBridge>,
    ) -> Self {
        let mut v = Self::new(state.validation(), mask_scope, shared_bridge);
        v.last_internal_epoch = state.write_epoch();
        v
    }

    /// Stable fingerprint for an evicted proposal.
    pub fn fingerprint(raw: &str) -> u64 {
        xxh64(raw.as_bytes(), 0)
    }

    /// Records a proposal, evicting the oldest entry when the queue is full.
    pub fn propose(&mut self, raw: String, formatted: String, pattern: MaskPattern) {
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
        self.pending_edits.push_back(PendingProposal {
            raw,
            formatted,
            pattern,
        });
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

    /// Ends the current edit-reconciliation window while preserving `in_change_flush`.
    pub fn finish_edit_flush_only(&mut self) {
        self.in_edit_flush = false;
        self.refused_parent = None;
        self.accepted_parent = None;
    }

    /// Ends the current change/edit flush round before post-mount delivery, bumping
    /// `change_flush_gen` so any earlier superseded `ChangeFlush` hook becomes a no-op.
    pub fn finish_change_flush(&mut self) {
        self.in_change_flush = false;
        self.change_flush_gen = self.change_flush_gen.wrapping_add(1);
        self.finish_edit_flush_only();
    }

    /// Checks whether an external `InputMaskHandle` write advanced `write_epoch` since our last
    /// recorded internal write, forgetting user ownership with zero allocation.
    pub fn detect_external_handle(&mut self, state: &InputMaskState) {
        let epoch = state.write_epoch();
        if epoch != self.last_internal_epoch {
            self.forget_user();
            self.last_reported = Some(state.validation());
            self.aborted_undelivered = false;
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
    /// classifying refusal from the pre-sanitized parent value and `active_kind`.
    #[allow(clippy::too_many_arguments)]
    pub fn on_edit_reconciled(
        &mut self,
        prev_val: MaskValidationState,
        res_raw: &str,
        res_formatted: &str,
        pattern: &MaskPattern,
        prev_parent: Option<&ParentValue>,
        next_parent: Option<&ParentValue>,
        parent_reasserted: bool,
        active_kind: BindingKind,
        current_dirty_count: u64,
    ) {
        if !self.in_edit_flush
            && self.pending_edits.is_empty()
            && !self.accepted
            && !self.aborted_undelivered
        {
            self.last_reported = Some(prev_val);
        }
        self.in_edit_flush = true;
        let parent_echoed = next_parent
            .is_some_and(|p| p.text == res_raw || (!p.is_raw && p.text == res_formatted));
        let parent_unchanged = prev_parent.is_some() && next_parent == prev_parent;
        if !parent_echoed && parent_unchanged {
            if parent_reasserted {
                self.clear_answers();
                self.replay = None;
                if self.accepted_parent.is_none()
                    && let Some(parent) = next_parent
                {
                    self.refused_parent =
                        Some((parent.clone(), current_dirty_count, active_kind, true));
                }
            } else {
                if self.accepted_parent.is_none()
                    && let Some(parent) = next_parent
                {
                    self.refused_parent =
                        Some((parent.clone(), current_dirty_count, active_kind, false));
                }
                self.propose(res_raw.to_owned(), res_formatted.to_owned(), pattern.clone());
            }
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
            !self.in_change_flush && !self.pre_edit_pump_active
        } else {
            if !self.user_owned {
                self.last_reported = Some(state.validation());
                self.aborted_undelivered = false;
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
    /// parent text and stored formatted proposals while rejecting literal-only prefixes.
    pub fn answer_matches(
        &mut self,
        pattern: &MaskPattern,
        raw: &str,
        parent: Option<&ParentValue>,
        current_dirty_count: u64,
        active_kind: BindingKind,
    ) -> Answer {
        if self.in_edit_flush {
            if let Some((ref refused, ref_dc, ref_kind, immediate)) = self.refused_parent
                && parent == Some(refused)
                && (immediate
                    || !same_parent_unchanged(ref_dc, ref_kind, current_dirty_count, active_kind))
            {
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
        let raw_allowed = |target: &PendingProposal| {
            !(is_value_parent
                && target.pattern != *pattern
                && parent_text.is_some_and(|t| {
                    target.pattern.extract_raw(t).is_empty() && !target.raw.starts_with(t)
                }))
        };
        let formatted_prefix_matches = |target: &PendingProposal, t: &str| {
            if target.raw.starts_with(t) {
                return true;
            }
            if !target.formatted.starts_with(t) {
                return false;
            }
            let extracted = target.pattern.extract_raw(t);
            !extracted.is_empty() && target.raw.starts_with(&extracted)
        };
        let index = self
            .pending_edits
            .iter()
            .position(|target| {
                if target.raw.is_empty() {
                    return raw.is_empty() && parent_text.is_none_or(str::is_empty);
                }
                let raw_ok = raw_allowed(target);
                (raw_ok && target.raw == raw)
                    || pre_str.is_some_and(|p| !p.is_empty() && target.raw == p)
                    || (is_value_parent
                        && parent_text.is_some_and(|t| {
                            !t.is_empty() && (target.formatted == t || target.raw == t)
                        }))
                    || (raw_ok
                        && !raw.is_empty()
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
                                    && raw_allowed(target)
                                    && (target.raw.starts_with(raw)
                                        || pattern.sanitize_raw(&target.raw).starts_with(raw)
                                        || projected(&target.raw)
                                            .is_some_and(|p| p.starts_with(raw))))
                                    || pre_str
                                        .is_some_and(|p| !p.is_empty() && target.raw.starts_with(p))
                                    || (allow_val
                                        && parent_text
                                            .is_some_and(|t| formatted_prefix_matches(target, t))))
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
            let empty_fp = (raw.is_empty() && parent_text.is_none_or(str::is_empty))
                .then(|| Self::fingerprint(""));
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
        current_dirty_count: u64,
        active_kind: BindingKind,
    ) -> (bool, bool) {
        if self.in_edit_flush
            && let Some((ref refused, ref_dc, ref_kind, immediate)) = self.refused_parent
            && parent == Some(refused)
            && !immediate
            && same_parent_unchanged(ref_dc, ref_kind, current_dirty_count, active_kind)
        {
            return (false, false);
        }
        let pre = self
            .pre_sanitized_raw(state.pattern(), parent)
            .map(Cow::into_owned);
        match self.answer_matches(
            state.pattern(),
            state.raw(),
            parent,
            current_dirty_count,
            active_kind,
        ) {
            Answer::Match => {
                self.accepted = true;
                self.user_owned = true;
                if state.raw().is_empty()
                    && self.pending_edits.is_empty()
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
                self.aborted_undelivered = false;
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
        self.aborted_undelivered = false;
        let current = state.validation();
        if self.last_reported != Some(current) {
            let prev_reported = self.last_reported;
            self.last_reported = Some(current);
            let text = (complete && current.is_complete()).then(|| state.formatted().to_owned());
            self.ready.push_back(ReadyTransition {
                prev_reported,
                status: current,
                complete: text,
                epoch: self.edit_epoch,
            });
        }
    }
}
