//! Zero-allocation shortcut resolution, chord progression, live introspection, and packed
//! host `preventDefault()` rule collection for [`super::ShortcutRegistry`].

use nativeview_abi::NodeId;

use crate::bindings::MAX_SHORTCUT_BINDINGS;
use crate::keys::PlatformKeyStyle;

use super::chord::{ActiveShortcutInfo, ChordCandidate, ChordState, ShortcutResolution};
use super::{
    PackedShortcutRule, ShortcutId, ShortcutInput, ShortcutRegistry, ShortcutScopeId, ShortcutSpec,
};

impl ShortcutRegistry {
    /// Resolves the highest-priority active single-key shortcut matching `input` with **zero
    /// allocations** (evaluates `capture: true` bindings before regular bindings; ignores
    /// `within`-scoped bindings — use [`Self::resolve_ex`] for `within` guards and chords).
    #[inline]
    pub fn resolve(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> Option<ShortcutId> {
        if input.is_ime_composition() {
            return None;
        }
        for want_capture in [true, false] {
            for scope in &self.scopes {
                if !scope.active {
                    continue;
                }
                for binding in self.bindings.iter().rev() {
                    if binding.scope == scope.id
                        && binding.capture == want_capture
                        && binding.within.is_none()
                        && binding.matches_single(input, platform).is_some()
                    {
                        return Some(binding.id);
                    }
                }
                if scope.blocks_lower_scopes {
                    break;
                }
            }
        }
        None
    }

    /// Stateful **zero-allocation** (once warm) resolution supporting `capture` ordering, `within`
    /// subtree guards, `alternatives`, and multi-key chord sequences (`g` then `p`) with
    /// per-candidate timeouts, exact per-rule `preventDefault`, standalone-modifier & repeat
    /// tolerance, `Escape` cancellation, and unbounded prefix candidates.
    pub fn resolve_ex(
        &mut self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
        now_ms: u64,
        is_within: impl Fn(NodeId) -> bool,
    ) -> ShortcutResolution {
        if input.is_ime_composition() {
            return ShortcutResolution::None;
        }
        self.chord_state.prune_expired(now_ms);
        // Prune candidates invalidated by scope barriers or focus leaving their `within` subtree
        // BEFORE checking Escape so an ineligible chord never swallows a modal's Escape key.
        if self.chord_state.is_pending() {
            let scopes = &self.scopes;
            let scope_ok = |scope_id: ShortcutScopeId| -> bool {
                for scope in scopes {
                    if !scope.active {
                        continue;
                    }
                    if scope.id == scope_id {
                        return true;
                    }
                    if scope.blocks_lower_scopes {
                        break;
                    }
                }
                false
            };
            self.chord_state
                .candidates
                .retain(|c| scope_ok(c.scope) && c.within.is_none_or(&is_within));
            if self.chord_state.candidates.is_empty() {
                self.chord_state.step_len = 0;
            }
        }
        if self.chord_state.is_pending() {
            if nativeview_abi::key_names::is_modifier_key(input.key)
                || self.chord_state.is_ignored_repeat(input, platform)
            {
                return ShortcutResolution::None;
            }
            if ChordState::is_cancel_key(input) {
                self.chord_state.clear();
                return ShortcutResolution::CancelledChord;
            }
            // 1. Advance ONLY active candidates started by the matching prefix & subtree.
            let step_idx = self.chord_state.step_len as usize;
            self.chord_scratch.clear();
            let mut last_rule = PackedShortcutRule::default();
            for want_capture in [true, false] {
                for scope in &self.scopes {
                    if !scope.active {
                        continue;
                    }
                    for binding in self.bindings.iter().rev() {
                        if binding.scope != scope.id || binding.capture != want_capture {
                            continue;
                        }
                        if let Some(root) = binding.within
                            && !is_within(root)
                        {
                            continue;
                        }
                        for &cand in self.chord_state.active_candidates() {
                            if cand.binding_id != binding.id || cand.within != binding.within {
                                continue;
                            }
                            let Some(chord) = binding.chord_at(cand.alt_index) else {
                                continue;
                            };
                            if step_idx >= chord.len() {
                                continue;
                            }
                            let rule = chord.rules[step_idx];
                            if !rule.matches_non_ime(input, platform) {
                                continue;
                            }
                            if step_idx + 1 == chord.len() {
                                self.chord_state.clear();
                                return ShortcutResolution::Matched {
                                    id: binding.id,
                                    prevent_default: rule.prevent_default(),
                                };
                            }
                            if self.chord_scratch.is_empty() {
                                last_rule = rule;
                            }
                            self.chord_scratch.push(ChordCandidate {
                                binding_id: binding.id,
                                scope: binding.scope,
                                alt_index: cand.alt_index,
                                within: binding.within,
                                deadline_ms: now_ms.saturating_add(u64::from(chord.timeout_ms.raw())),
                            });
                        }
                    }
                    if scope.blocks_lower_scopes {
                        break;
                    }
                }
            }
            if !self.chord_scratch.is_empty() {
                self.chord_state
                    .swap_candidates((step_idx + 1) as u8, last_rule, &mut self.chord_scratch);
                return ShortcutResolution::PendingChord {
                    prevent_default: last_rule.prevent_default(),
                };
            }
            // Mismatch resets the pending chord and falls through so normal shortcuts still fire.
            self.chord_state.clear();
        }

        // 2. Match capture pass first, then regular pass; single-key or chord start (step 0).
        self.chord_scratch.clear();
        let mut started_rule = PackedShortcutRule::default();
        for want_capture in [true, false] {
            for scope in &self.scopes {
                if !scope.active {
                    continue;
                }
                for binding in self.bindings.iter().rev() {
                    if binding.scope != scope.id || binding.capture != want_capture {
                        continue;
                    }
                    if let Some(root) = binding.within
                        && !is_within(root)
                    {
                        continue;
                    }
                    if let Some(matched_rule) = binding.matches_single(input, platform) {
                        return ShortcutResolution::Matched {
                            id: binding.id,
                            prevent_default: matched_rule.prevent_default(),
                        };
                    }
                    let total_chords = 1 + binding.alternatives.len();
                    for alt_idx in 0..total_chords {
                        let Ok(alt_u32) = u32::try_from(alt_idx) else {
                            break;
                        };
                        let Some(chord) = binding.chord_at(alt_u32) else {
                            continue;
                        };
                        if chord.is_single() {
                            continue;
                        }
                        let step0 = chord.first();
                        if step0.matches_non_ime(input, platform) {
                            if self.chord_scratch.is_empty() {
                                started_rule = step0;
                            }
                            self.chord_scratch.push(ChordCandidate {
                                binding_id: binding.id,
                                scope: binding.scope,
                                alt_index: alt_u32,
                                within: binding.within,
                                deadline_ms: now_ms.saturating_add(u64::from(chord.timeout_ms.raw())),
                            });
                        }
                    }
                }
                if scope.blocks_lower_scopes {
                    break;
                }
            }
        }
        if !self.chord_scratch.is_empty() {
            self.chord_state
                .swap_candidates(1, started_rule, &mut self.chord_scratch);
            return ShortcutResolution::PendingChord {
                prevent_default: started_rule.prevent_default(),
            };
        }
        ShortcutResolution::None
    }

    /// Collects live introspection records for all currently reachable active shortcuts (stopping
    /// at the first active blocking scope) into `out`.
    pub fn active_shortcuts_into(&self, out: &mut Vec<ActiveShortcutInfo>) {
        out.clear();
        for scope in &self.scopes {
            if !scope.active {
                continue;
            }
            for binding in self.bindings.iter().rev() {
                if binding.scope == scope.id
                    && let Some(primary) = binding.primary.unpack()
                {
                    let alternatives = binding
                        .alternatives
                        .iter()
                        .filter_map(|c| c.unpack())
                        .collect();
                    out.push(ActiveShortcutInfo {
                        id: binding.id,
                        scope: binding.scope,
                        priority: scope.priority,
                        primary,
                        alternatives,
                        group: binding.group.clone(),
                        label: binding.label.clone(),
                        capture: binding.capture,
                        within: binding.within,
                    });
                }
            }
            if scope.blocks_lower_scopes {
                break;
            }
        }
    }

    /// Returns a live snapshot of all currently reachable active shortcuts for help overlays and
    /// command palettes.
    pub fn active_shortcuts(&self) -> Vec<ActiveShortcutInfo> {
        let mut out = Vec::new();
        self.active_shortcuts_into(&mut out);
        out
    }

    #[inline]
    fn is_scope_reachable(&self, scope_id: ShortcutScopeId) -> bool {
        for scope in &self.scopes {
            if !scope.active {
                continue;
            }
            if scope.id == scope_id {
                return true;
            }
            if scope.blocks_lower_scopes {
                break;
            }
        }
        false
    }

    /// Prunes expired pending chord candidates at `now_ms`. Returns `true` if any were removed.
    pub fn prune_expired_chords(&mut self, now_ms: u64) -> bool {
        let before = self.chord_state.candidates.len();
        self.chord_state.prune_expired(now_ms);
        self.chord_state.candidates.len() != before
    }

    /// Returns the earliest expiration timestamp among currently reachable global pending chord
    /// candidates (for scheduling a one-shot cleanup wakeup).
    pub fn next_chord_deadline_ms(&self) -> Option<u64> {
        self.chord_state
            .active_candidates()
            .iter()
            .filter(|c| c.within.is_none() && self.is_scope_reachable(c.scope))
            .map(|c| c.deadline_ms)
            .min()
    }

    /// Collects all currently reachable global [`PackedShortcutRule`]s (see
    /// [`Self::collect_active_packed_at`]).
    #[inline]
    pub fn collect_active_packed(&self, out: &mut Vec<PackedShortcutRule>) {
        let mut ignored = Vec::new();
        self.collect_active_packed_with_deadlines(0, out, &mut ignored);
    }

    /// Collects all currently reachable global [`PackedShortcutRule`]s at timestamp `now_ms`.
    #[inline]
    pub fn collect_active_packed_at(&self, now_ms: u64, out: &mut Vec<PackedShortcutRule>) {
        let mut ignored = Vec::new();
        self.collect_active_packed_with_deadlines(now_ms, out, &mut ignored);
    }

    /// Like [`Self::collect_active_packed_at`], additionally writing each leading pending-chord
    /// rule's exact expiration timestamp (`ms`) into `deadlines_out` so
    /// [`crate::ShortcutBindings::with_pending_deadlines`] preserves independent per-continuation
    /// deadlines in Web and runtime interceptors.
    pub fn collect_active_packed_with_deadlines(
        &self,
        now_ms: u64,
        out: &mut Vec<PackedShortcutRule>,
        deadlines_out: &mut Vec<u64>,
    ) {
        out.clear();
        deadlines_out.clear();
        if self.chord_state.is_pending() {
            let step_idx = self.chord_state.step_len as usize;
            let mut max_pending_deadline = 0u64;
            for &cand in self.chord_state.active_candidates() {
                if cand.within.is_some()
                    || (now_ms > 0 && now_ms > cand.deadline_ms)
                    || !self.is_scope_reachable(cand.scope)
                {
                    continue;
                }
                if let Some(binding) = self.bindings.iter().find(|b| b.id == cand.binding_id)
                    && let Some(chord) = binding.chord_at(cand.alt_index)
                    && step_idx < chord.len()
                {
                    let rule = chord.rules[step_idx];
                    if !rule.is_valid() {
                        continue;
                    }
                    if out.len() >= MAX_SHORTCUT_BINDINGS {
                        return;
                    }
                    out.push(rule);
                    deadlines_out.push(cand.deadline_ms);
                    max_pending_deadline = max_pending_deadline.max(cand.deadline_ms);
                }
            }
            if !deadlines_out.is_empty() {
                let esc_cancel =
                    ShortcutSpec::named(crate::ModFlags::EMPTY, crate::NamedShortcutKey::Escape)
                        .allow_in_text_input()
                        .pack();
                if push_packed(out, esc_cancel) {
                    deadlines_out.push(max_pending_deadline);
                } else {
                    return;
                }
            }
        }
        for want_capture in [true, false] {
            for scope in &self.scopes {
                if !scope.active {
                    continue;
                }
                for binding in self.bindings.iter().rev() {
                    if binding.scope == scope.id
                        && binding.capture == want_capture
                        && binding.within.is_none()
                    {
                        if !push_packed(out, binding.first_rule()) {
                            return;
                        }
                        for alt in &binding.alternatives {
                            if !push_packed(out, alt.first()) {
                                return;
                            }
                        }
                    }
                }
                if scope.blocks_lower_scopes {
                    break;
                }
            }
        }
    }
}

#[inline]
fn push_packed(out: &mut Vec<PackedShortcutRule>, r: PackedShortcutRule) -> bool {
    if !r.is_valid() {
        return true;
    }
    if out.len() >= MAX_SHORTCUT_BINDINGS {
        return false;
    }
    out.push(r);
    true
}
