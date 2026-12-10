//! UX-first scroll anchoring, gesture-aware MVCP, Web anchor lock, un-inverted chat, and
//! multi-step `scroll_to_index` convergence.
//!
//! Core UX rule: while [`UserScrollState`] is anything other than [`UserScrollState::Idle`],
//! routine measurement updates never emit scroll-offset yanks. Sizes are recorded silently and
//! anchor reconciliation waits for idle (or explicit structural prepend when configured).

pub mod types;

pub use types::{
    AdjustmentReason, AnchorAction, AnchorConfig, AnchorSnapshot, InitialAnchor, MvcpConfig,
    ReconcileTrigger, RevealPhase, ScrollSession, StickToEndConfig, UserScrollState,
    WebAnchorLockConfig,
};

use crate::estimator::ItemKey;
use crate::layout::{IndexCatalog, PlacedItem, ScrollAlign, VirtualLayout};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

#[derive(Clone, Copy, Debug)]
struct WebLockState {
    anchor: AnchorSnapshot,
    started_ms: u64,
    quiet_passes: u8,
}

#[derive(Clone, Copy, Debug)]
struct ScrollToState {
    index: usize,
    align: ScrollAlign,
    max_steps: u8,
    steps_taken: u8,
    tolerance_px16: Px16,
}

/// Pure sans-IO UX-first scroll anchoring state machine.
#[derive(Clone, Debug)]
pub struct AnchorEngine {
    config: AnchorConfig,
    session: ScrollSession,
    reveal_phase: RevealPhase,
    initial_quiet_passes: u8,
    initial_steps: u8,
    anchor: Option<AnchorSnapshot>,
    web_lock: Option<WebLockState>,
    stuck_to_end: bool,
    scroll_to: Option<ScrollToState>,
    pending_after_bounce: bool,
}

impl AnchorEngine {
    /// Creates an [`AnchorEngine`] with the given configuration and initial viewport size.
    pub fn new(config: AnchorConfig, viewport_main_px16: Px16) -> Self {
        let reveal_phase = match config.initial_anchor {
            InitialAnchor::Start => RevealPhase::Revealed,
            InitialAnchor::End | InitialAnchor::Index(_, _) => RevealPhase::Settling,
        };
        let stuck_to_end =
            config.stick_to_end.enabled && matches!(config.initial_anchor, InitialAnchor::End);
        Self {
            config,
            session: ScrollSession {
                user_state: UserScrollState::Idle,
                scroll_signed_px16: 0,
                viewport_main_px16,
                total_extent_px16: Px16Sum::ZERO,
            },
            reveal_phase,
            initial_quiet_passes: 0,
            initial_steps: 0,
            anchor: None,
            web_lock: None,
            stuck_to_end,
            scroll_to: None,
            pending_after_bounce: false,
        }
    }

    /// Active anchor configuration.
    #[inline(always)]
    pub const fn config(&self) -> AnchorConfig {
        self.config
    }

    /// Updates configuration in place.
    #[inline(always)]
    pub fn set_config(&mut self, config: AnchorConfig) {
        self.config = config;
        if !config.stick_to_end.enabled {
            self.stuck_to_end = false;
        }
        if !config.web_lock.enabled {
            self.web_lock = None;
        }
    }

    /// Current live [`ScrollSession`].
    #[inline(always)]
    pub const fn session(&self) -> ScrollSession {
        self.session
    }

    /// Current [`RevealPhase`].
    #[inline(always)]
    pub const fn reveal_phase(&self) -> RevealPhase {
        self.reveal_phase
    }

    /// Returns `true` if un-inverted chat stick-to-end is currently engaged.
    #[inline(always)]
    pub const fn is_stuck_to_end(&self) -> bool {
        self.stuck_to_end
    }

    /// Returns `true` if a Web multi-frame anchor lock is currently active.
    #[inline(always)]
    pub const fn is_web_lock_active(&self) -> bool {
        self.web_lock.is_some()
    }

    /// Returns `true` if a programmatic `scroll_to_index` convergence is in flight.
    #[inline(always)]
    pub const fn is_scroll_to_active(&self) -> bool {
        self.scroll_to.is_some()
    }

    /// Returns the currently captured [`AnchorSnapshot`], if any.
    #[inline(always)]
    pub const fn current_anchor(&self) -> Option<AnchorSnapshot> {
        self.anchor
    }

    /// Updates viewport main-axis size.
    #[inline(always)]
    pub fn set_viewport_main(&mut self, viewport_main_px16: Px16) {
        self.session.viewport_main_px16 = viewport_main_px16;
    }

    /// Top/leading spacer required to push short content to the end when
    /// `config.align_items_at_end == true` and `total_extent < viewport_main`.
    #[inline(always)]
    pub const fn align_items_at_end_spacer(&self, content_extent_px16: Px16Sum) -> Px16Sum {
        if !self.config.align_items_at_end {
            return Px16Sum::ZERO;
        }
        Px16Sum::from_px16(self.session.viewport_main_px16).saturating_sub(content_extent_px16)
    }

    /// Records a user scroll gesture or offset change.
    ///
    /// Immediately cancels Web anchor lock, programmatic `scroll_to_index`, and pre-reveal
    /// settling; any upward scroll (`delta < 0`) immediately disengages stick-to-end.
    pub fn on_user_scroll(&mut self, user_state: UserScrollState, new_scroll_signed_px16: i64) {
        let prev = self.session.scroll_signed_px16;
        let delta = new_scroll_signed_px16.saturating_sub(prev);
        self.session.user_state = user_state;
        self.session.scroll_signed_px16 = new_scroll_signed_px16;

        let user_moved = user_state != UserScrollState::Idle || delta != 0;
        if user_moved {
            self.web_lock = None;
            self.scroll_to = None;
            self.reveal_phase = RevealPhase::Revealed;
        }

        if delta < 0 {
            self.stuck_to_end = false;
        } else if self.config.stick_to_end.enabled && !self.session.is_bouncing() {
            let dist = self.session.distance_from_end();
            if dist <= Px16Sum::from_px16(self.config.stick_to_end.threshold_px16) {
                self.stuck_to_end = true;
            }
        }
    }

    /// Sets [`UserScrollState`] without changing scroll offset (e.g. fling ended -> `Idle`).
    pub fn set_user_state(&mut self, user_state: UserScrollState) {
        self.session.user_state = user_state;
        if user_state != UserScrollState::Idle {
            self.web_lock = None;
            self.scroll_to = None;
            self.reveal_phase = RevealPhase::Revealed;
        }
    }

    /// Captures a key-based MVCP [`AnchorSnapshot`] from the currently visible placed items.
    pub fn capture_anchor(&mut self, visible: &[PlacedItem]) -> Option<AnchorSnapshot> {
        if visible.is_empty() {
            self.anchor = None;
            return None;
        }
        let scroll = self.session.scroll_clamped();
        let chosen = if self.config.mvcp.anchor_end_edge {
            visible
                .iter()
                .rev()
                .find(|it| it.index >= self.config.mvcp.min_index_for_visible)
                .or_else(|| visible.last())?
        } else {
            visible
                .iter()
                .find(|it| {
                    it.index >= self.config.mvcp.min_index_for_visible
                        && it.main_end_px16() > scroll
                })
                .or_else(|| {
                    visible
                        .iter()
                        .find(|it| it.index >= self.config.mvcp.min_index_for_visible)
                })
                .or_else(|| visible.first())?
        };

        let edge = if self.config.mvcp.anchor_end_edge {
            chosen.main_end_px16()
        } else {
            chosen.main_offset_px16
        };
        let snap = AnchorSnapshot {
            key: chosen.key,
            last_index: chosen.index,
            edge_offset_px16: edge.signed_diff(scroll),
            anchor_end_edge: self.config.mvcp.anchor_end_edge,
        };
        self.anchor = Some(snap);
        Some(snap)
    }

    /// Explicitly engages the Web multi-frame anchor lock using the current anchor snapshot.
    pub fn engage_web_lock(&mut self, now_ms: u64) {
        if self.config.web_lock.enabled
            && self.session.user_state == UserScrollState::Idle
            && let Some(anchor) = self.anchor
        {
            self.web_lock = Some(WebLockState {
                anchor,
                started_ms: now_ms,
                quiet_passes: 0,
            });
        }
    }

    /// Starts multi-step programmatic `scroll_to_index` convergence (cancelled on user scroll).
    pub fn request_scroll_to_index(&mut self, index: usize, align: ScrollAlign) {
        self.request_scroll_to_index_with(index, align, 6, Px16::MIN_ITEM);
    }

    /// Starts multi-step `scroll_to_index` with explicit `max_steps` and convergence `tolerance`.
    pub fn request_scroll_to_index_with(
        &mut self,
        index: usize,
        align: ScrollAlign,
        max_steps: u8,
        tolerance_px16: Px16,
    ) {
        self.web_lock = None;
        self.stuck_to_end = false;
        self.scroll_to = Some(ScrollToState {
            index,
            align,
            max_steps: max_steps.max(1),
            steps_taken: 0,
            tolerance_px16,
        });
    }

    /// Cancels any active programmatic `scroll_to_index`.
    #[inline(always)]
    pub fn cancel_scroll_to_index(&mut self) {
        self.scroll_to = None;
    }

    /// Reconciles scroll position after a layout, measurement, structural mutation, or tick.
    ///
    /// Performs **zero heap allocations**; `resolve_key(key, last_index_hint)` resolves an
    /// anchored [`ItemKey`] to its current index in `0..sizes.len()`.
    pub fn reconcile<L, F>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        trigger: ReconcileTrigger,
        now_ms: u64,
        resolve_key: F,
    ) -> AnchorAction
    where
        L: VirtualLayout + ?Sized,
        F: Fn(ItemKey, usize) -> Option<usize>,
    {
        let prev_scroll_signed = self.session.scroll_signed_px16;
        let prev_total = self.session.total_extent_px16;
        let prev_max_scroll = self.session.max_scroll();
        let new_total = layout.total_extent(sizes);
        self.session.total_extent_px16 = new_total;
        let max_scroll = self.session.max_scroll();

        // 1. Overscroll / rubber-band bounce guard: never fight native bounce physics.
        //    Distinguish true bottom bounce (already past previous max_scroll) from content shrink.
        let is_bouncing = prev_scroll_signed < 0
            || (prev_total.raw() > 0
                && (prev_scroll_signed as u64) > prev_max_scroll.raw()
                && (prev_scroll_signed as u64) > max_scroll.raw());
        if is_bouncing {
            if !matches!(trigger, ReconcileTrigger::Tick) {
                self.pending_after_bounce = true;
            }
            return AnchorAction::DeferredBounce;
        }
        let current_scroll = self.session.scroll_clamped();
        let had_pending_bounce = self.pending_after_bounce;
        self.pending_after_bounce = false;

        // 2. Pre-reveal InitialAnchor convergence.
        if self.reveal_phase == RevealPhase::Settling {
            return self.step_initial_anchor(layout, sizes, current_scroll, max_scroll);
        }

        // 3. Programmatic multi-step scroll_to_index (only when Idle).
        if self.session.user_state == UserScrollState::Idle
            && let Some(action) = self.step_scroll_to(layout, sizes, current_scroll, max_scroll)
        {
            return action;
        }

        // 4. Non-negotiable active-gesture guard.
        if self.session.user_state != UserScrollState::Idle {
            let allow_prepend_fling = matches!(trigger, ReconcileTrigger::Prepend { .. })
                && self.session.user_state == UserScrollState::Flinging
                && self.config.mvcp.enabled
                && self.config.mvcp.compensate_prepend_while_flinging;
            if !allow_prepend_fling {
                return AnchorAction::SuppressedActiveGesture;
            }
            return self.apply_mvcp(
                layout,
                sizes,
                current_scroll,
                prev_scroll_signed,
                max_scroll,
                &resolve_key,
                AdjustmentReason::Mvcp,
            );
        }

        // 5. Un-inverted chat StickToEnd (appends & streaming tail growth).
        if self.config.stick_to_end.enabled && self.stuck_to_end {
            let should_follow = match trigger {
                ReconcileTrigger::Append { .. } => self.config.stick_to_end.on_append,
                ReconcileTrigger::TailGrow | ReconcileTrigger::Measurement => {
                    self.config.stick_to_end.on_tail_grow
                }
                _ => false,
            };
            if should_follow && max_scroll != current_scroll {
                return self.emit_adjust(
                    max_scroll,
                    prev_scroll_signed,
                    max_scroll,
                    AdjustmentReason::StickToEnd,
                );
            }
        }

        // 6. Web multi-frame anchor lock.
        if let Some(lock) = self.web_lock {
            let elapsed = now_ms.saturating_sub(lock.started_ms);
            if elapsed >= u64::from(self.config.web_lock.ttl_ms) {
                self.web_lock = None;
            } else {
                let target = self.compute_anchor_target(layout, sizes, lock.anchor, &resolve_key);
                if let Some((new_idx, desired)) = target {
                    let clamped_target = desired.min(max_scroll);
                    if clamped_target != current_scroll {
                        self.web_lock = Some(WebLockState {
                            anchor: AnchorSnapshot {
                                last_index: new_idx,
                                ..lock.anchor
                            },
                            started_ms: lock.started_ms,
                            quiet_passes: 0,
                        });
                        return self.emit_adjust(
                            clamped_target,
                            prev_scroll_signed,
                            max_scroll,
                            AdjustmentReason::WebAnchorLock,
                        );
                    }
                    let next_quiet = lock.quiet_passes.saturating_add(1);
                    if next_quiet >= self.config.web_lock.quiet_passes_required {
                        self.web_lock = None;
                    } else {
                        self.web_lock = Some(WebLockState {
                            quiet_passes: next_quiet,
                            ..lock
                        });
                    }
                    return AnchorAction::None;
                }
                self.web_lock = None;
            }
        }

        // 7. MVCP key-based reconciliation on structural changes, measurements, or post-bounce.
        let should_mvcp = self.config.mvcp.enabled
            && (had_pending_bounce
                || matches!(
                    trigger,
                    ReconcileTrigger::Prepend { .. }
                        | ReconcileTrigger::Mutation
                        | ReconcileTrigger::Measurement
                        | ReconcileTrigger::CrossAxisResize
                ));
        if should_mvcp {
            let action = self.apply_mvcp(
                layout,
                sizes,
                current_scroll,
                prev_scroll_signed,
                max_scroll,
                &resolve_key,
                AdjustmentReason::Mvcp,
            );
            if !matches!(action, AnchorAction::None) {
                if self.config.web_lock.enabled
                    && matches!(
                        trigger,
                        ReconcileTrigger::Prepend { .. }
                            | ReconcileTrigger::Mutation
                            | ReconcileTrigger::CrossAxisResize
                    )
                {
                    self.engage_web_lock(now_ms);
                }
                return action;
            }
        }

        // 8. Predicted native clamp compensation when content shrinks past current scroll.
        if prev_scroll_signed > 0 && (prev_scroll_signed as u64) > max_scroll.raw() {
            return self.emit_adjust(
                max_scroll,
                prev_scroll_signed,
                max_scroll,
                AdjustmentReason::NativeClampShrink,
            );
        }

        AnchorAction::None
    }

    fn step_initial_anchor<L: VirtualLayout + ?Sized>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        current_scroll: Px16Sum,
        max_scroll: Px16Sum,
    ) -> AnchorAction {
        let target = match self.config.initial_anchor {
            InitialAnchor::Start => {
                self.reveal_phase = RevealPhase::Revealed;
                return AnchorAction::None;
            }
            InitialAnchor::End => max_scroll,
            InitialAnchor::Index(idx, align) => layout
                .scroll_target_for_index(
                    idx,
                    align,
                    sizes,
                    self.session.viewport_main_px16,
                    current_scroll,
                )
                .unwrap_or(Px16Sum::ZERO),
        };

        if target.abs_diff(current_scroll) > Px16Sum::from_px16(Px16::MIN_ITEM)
            && self.initial_steps < 6
        {
            self.initial_steps += 1;
            self.initial_quiet_passes = 0;
            return self.emit_adjust(
                target,
                self.session.scroll_signed_px16,
                max_scroll,
                AdjustmentReason::InitialAnchor,
            );
        }

        self.initial_quiet_passes += 1;
        if self.initial_quiet_passes >= 1 || self.initial_steps >= 6 {
            self.reveal_phase = RevealPhase::Revealed;
            if matches!(self.config.initial_anchor, InitialAnchor::End)
                && self.config.stick_to_end.enabled
            {
                self.stuck_to_end = true;
            }
        }
        AnchorAction::None
    }

    fn step_scroll_to<L: VirtualLayout + ?Sized>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        current_scroll: Px16Sum,
        max_scroll: Px16Sum,
    ) -> Option<AnchorAction> {
        let mut st = self.scroll_to?;
        let Some(target) = layout.scroll_target_for_index(
            st.index,
            st.align,
            sizes,
            self.session.viewport_main_px16,
            current_scroll,
        ) else {
            self.scroll_to = None;
            return None;
        };

        let within_tol = target.abs_diff(current_scroll) <= Px16Sum::from_px16(st.tolerance_px16);
        if (within_tol && sizes.is_measured(st.index)) || st.steps_taken >= st.max_steps {
            self.scroll_to = None;
            return None;
        }

        st.steps_taken += 1;
        self.scroll_to = Some(st);
        if target == current_scroll {
            return Some(AnchorAction::None);
        }
        Some(self.emit_adjust(
            target,
            self.session.scroll_signed_px16,
            max_scroll,
            AdjustmentReason::ScrollToIndex,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_mvcp<L, F>(
        &mut self,
        layout: &L,
        sizes: &SizeModel,
        current_scroll: Px16Sum,
        prev_scroll_signed: i64,
        max_scroll: Px16Sum,
        resolve_key: &F,
        reason: AdjustmentReason,
    ) -> AnchorAction
    where
        L: VirtualLayout + ?Sized,
        F: Fn(ItemKey, usize) -> Option<usize>,
    {
        let Some(anchor) = self.anchor else {
            return AnchorAction::None;
        };
        let Some((new_idx, desired)) =
            self.compute_anchor_target(layout, sizes, anchor, resolve_key)
        else {
            return AnchorAction::None;
        };
        let clamped_target = desired.min(max_scroll);
        if let Some(a) = &mut self.anchor {
            a.last_index = new_idx;
        }
        if clamped_target == current_scroll {
            return AnchorAction::None;
        }
        self.emit_adjust(clamped_target, prev_scroll_signed, max_scroll, reason)
    }

    fn compute_anchor_target<L, F>(
        &self,
        layout: &L,
        sizes: &SizeModel,
        anchor: AnchorSnapshot,
        resolve_key: &F,
    ) -> Option<(usize, Px16Sum)>
    where
        L: VirtualLayout + ?Sized,
        F: Fn(ItemKey, usize) -> Option<usize>,
    {
        let new_idx = resolve_key(anchor.key, anchor.last_index)?;
        let catalog = IndexCatalog::new(sizes.len());
        let frame = layout.item_frame(new_idx, sizes, &catalog, Px16::ZERO)?;
        let edge = if anchor.anchor_end_edge {
            frame.main_end_px16()
        } else {
            frame.main_offset_px16
        };
        let desired = edge.apply_signed_delta(anchor.edge_offset_px16.saturating_neg());
        Some((new_idx, desired))
    }

    fn emit_adjust(
        &mut self,
        target: Px16Sum,
        prev_scroll_signed: i64,
        max_scroll: Px16Sum,
        reason: AdjustmentReason,
    ) -> AnchorAction {
        let target_signed = target.raw().min(i64::MAX as u64) as i64;
        let delta = target_signed.saturating_sub(prev_scroll_signed);
        let native_clamped = if prev_scroll_signed <= 0 {
            0i64
        } else {
            (prev_scroll_signed as u64)
                .min(max_scroll.raw())
                .min(i64::MAX as u64) as i64
        };
        let clamped_delta = target_signed.saturating_sub(native_clamped);
        self.session.scroll_signed_px16 = target_signed;
        AnchorAction::Adjust {
            target_scroll_px16: target,
            delta_px16: delta,
            clamped_delta_px16: clamped_delta,
            reason,
        }
    }
}
