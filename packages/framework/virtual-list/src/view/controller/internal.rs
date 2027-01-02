//! Internal view-layer hooks for [`super::VirtualListController`].

use nativeview_view::PostDispatchHookId;

use crate::anchor::{ReconcileTrigger, RevealPhase, UserScrollState};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, InlineDirection, ItemCatalog, ScrollAlign};
use crate::px::{Px16, Px16Sum};
use crate::recycle::SlotId;
use crate::size_model::ItemLoadState;
use crate::sticky::StickySpec;
use crate::view::config::VirtualListControllerConfig;
use crate::view::controller::VirtualListController;
use crate::view::engine::types::{
    ControllerCallbacks, ControllerSignals, MountedItemInit, PendingMeasurement,
};
use crate::view::recycled::SlotSignals;
use crate::view::scroller::hear::RestTimer;

impl VirtualListController {
    pub(crate) fn config(self) -> VirtualListControllerConfig {
        self.engine.with(|eng| eng.config)
    }

    pub(crate) fn has_fixed_item_size(self) -> bool {
        self.engine.with(|eng| eng.fixed_item_size_px16.is_some())
    }

    pub(crate) fn signals(self) -> ControllerSignals {
        self.signals
    }

    pub(crate) fn set_callbacks(self, callbacks: ControllerCallbacks) {
        self.engine.with_mut(|eng| {
            let had_span = eng.callbacks.get_col_span.is_some();
            eng.callbacks = callbacks;
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            } else if had_span {
                eng.layout.clear_spans(&eng.sizes);
            }
        });
    }

    pub(crate) fn set_fixed_item_size(self, fixed: Option<f32>) {
        let deferred = self.engine.with_mut(|eng| {
            let prev = eng.fixed_item_size_px16;
            eng.set_fixed_item_size(fixed);
            if eng.fixed_item_size_px16 != prev {
                let now = eng.now_or_step(0);
                eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
            } else {
                Default::default()
            }
        });
        deferred.flush();
    }

    pub(crate) fn set_sticky_specs(self, specs: &[StickySpec]) {
        let deferred = self.engine.with_mut(|eng| {
            eng.set_sticky_specs(specs);
            let now = eng.now_or_step(0);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    pub(crate) fn on_viewport_layout(self, width: f32, height: f32, now_ms: u64) {
        let deferred = self.engine.with_mut(|eng| {
            eng.emitted_scroll.anchor_host_clock(now_ms);
            let (mut main_px, cross_px) = match eng.layout.axis() {
                Axis::Vertical => (height, width),
                Axis::Horizontal => (width, height),
            };
            if !main_px.is_finite() || main_px <= 0.0 {
                if eng.viewport_main_px16.raw() > 0 {
                    main_px = eng.viewport_main_px16.to_f32();
                } else if cross_px.is_finite() && cross_px > 0.0 {
                    let (_, cross_changed) = eng.update_viewport(0.0, cross_px);
                    if cross_changed {
                        let next_cross = eng.viewport_cross_px16.to_f32();
                        let next_cols = eng.layout.active_columns();
                        self.signals.viewport_cross.set(next_cross);
                        self.signals.active_columns.set(next_cols);
                    }
                    return Default::default();
                } else {
                    return Default::default();
                }
            }
            let (main_changed, cross_changed) = eng.update_viewport(main_px, cross_px);
            if !main_changed && !cross_changed {
                return Default::default();
            }
            let now = eng.now_or_step(now_ms);
            let trigger = if cross_changed {
                ReconcileTrigger::CrossAxisResize
            } else {
                ReconcileTrigger::Tick
            };
            eng.reconcile_and_sync(self.signals, trigger, now, false)
        });
        deferred.flush();
    }

    pub(crate) fn on_pointer_down(self) {
        self.engine.with_mut(|eng| {
            eng.drag_moved_since_down = false;
            eng.anchor.set_user_state(UserScrollState::Dragging);
        });
    }

    pub(crate) fn on_pointer_up_or_cancel(self) {
        let deferred = self.engine.with_mut(|eng| {
            if eng.anchor.session().user_state != UserScrollState::Dragging {
                return Default::default();
            }
            let moved = eng.drag_moved_since_down;
            eng.drag_moved_since_down = false;
            if moved {
                eng.anchor.set_user_state(UserScrollState::Flinging);
                eng.rest.start();
                Default::default()
            } else {
                let now = eng.now_or_step(0);
                eng.anchor.set_user_state(UserScrollState::Idle);
                eng.velocity.reset();
                eng.prepared_window.clear();
                eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
            }
        });
        deferred.flush();
    }

    pub(crate) fn on_host_scroll(self, visual_offset_px: f64, now_ms: u64) {
        let deferred = self.engine.with_mut(|eng| {
            eng.rest.start();
            let raw_px = if visual_offset_px.is_finite() {
                visual_offset_px
            } else {
                0.0
            };
            let signed_px = if eng.layout.axis() == Axis::Horizontal
                && eng.layout.direction() == InlineDirection::Rtl
            {
                -raw_px
            } else {
                raw_px
            };
            if matches!(
                eng.anchor.session().user_state,
                UserScrollState::Idle | UserScrollState::Scrubbing
            ) {
                if let Some(matched_target) = eng
                    .emitted_scroll
                    .check_host_scroll(signed_px, now_ms, eng.synthetic_ms)
                {
                    if now_ms > 0 {
                        eng.synthetic_ms = eng.synthetic_ms.max(now_ms);
                    }
                    if matched_target && eng.anchor.reveal_phase() == RevealPhase::Settling {
                        let now = eng.now_or_step(now_ms);
                        return eng.reconcile_and_sync(
                            self.signals,
                            ReconcileTrigger::Tick,
                            now,
                            false,
                        );
                    }
                    return Default::default();
                }
                // While a pointer-captured minimap scrub is active, suppress lagged/unrequested
                // host scroll snapshots so scrubbing never rewinds or fights the pointer.
                if eng.anchor.session().user_state == UserScrollState::Scrubbing {
                    return Default::default();
                }
            } else {
                eng.emitted_scroll.clear();
            }
            let now = eng.now_or_step(now_ms);
            eng.last_scroll_ms = now;
            eng.host_visual_scroll = Px16Sum::from_f64(signed_px.max(0.0));

            let logical_signed_px16 = if signed_px < 0.0 {
                -((Px16Sum::from_f64(-signed_px).raw()).min(i64::MAX as u64) as i64)
            } else {
                let logical = eng
                    .coord_mapper
                    .visual_to_logical(Px16Sum::from_f64(signed_px));
                logical.raw().min(i64::MAX as u64) as i64
            };
            let clamped_logical = if logical_signed_px16 <= 0 {
                Px16Sum::ZERO
            } else {
                Px16Sum(logical_signed_px16 as u64)
            };
            let _ = eng.velocity.record(clamped_logical, now);
            let prev_signed = eng.anchor.session().scroll_signed_px16;
            let moved = logical_signed_px16 != prev_signed;
            let cur_state = eng.anchor.session().user_state;
            if cur_state == UserScrollState::Dragging && moved {
                eng.drag_moved_since_down = true;
            }
            let next_state = if cur_state == UserScrollState::Idle && moved {
                UserScrollState::Flinging
            } else {
                cur_state
            };
            eng.anchor.on_user_scroll(next_state, logical_signed_px16);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    /// Expands speculative overscan to cover host-requested content rect `(x, y, width, height)`
    /// (`ScrollEvent::Prepare`) without mutating scroll offset, anchor, edge latch, or scroll commands.
    pub fn on_prepare_rect(self, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
        self.engine.with_mut(|eng| {
            let now = eng.now_or_step(now_ms);
            let next = crate::view::engine::types::extract_prepare_main_visual_range(
                eng.layout.axis(),
                eng.layout.direction(),
                x,
                y,
                width,
                height,
            )
            .and_then(|(vis_start, vis_end)| {
                if eng.coord_mapper.visual_extent().raw() == 0 && !eng.sizes.is_empty() {
                    let total = eng.layout.total_extent(&eng.sizes);
                    eng.coord_mapper.update_metrics(total, eng.viewport_main_px16);
                }
                let log_start = eng
                    .coord_mapper
                    .visual_pos_to_logical_readonly(Px16Sum::from_f64(vis_start));
                let log_end = eng
                    .coord_mapper
                    .visual_pos_to_logical_readonly(Px16Sum::from_f64(vis_end));
                (log_end > log_start).then_some((log_start, log_end))
            });
            // Even clearing an invalid rect must refresh the old fling's overscan.
            let settled = eng.settle_expired_fling(now);
            if eng.prepared_window.set(next, now, &eng.rest) || settled {
                eng.sync_for_prepared_window(self.signals);
            }
        });
    }

    pub(crate) fn rest_by(self, timer: RestTimer) {
        self.engine.with_mut(|eng| eng.rest = timer);
    }

    pub(crate) fn set_post_dispatch_hook(self, id: Option<PostDispatchHookId>) {
        let _ = self.engine.try_write(|eng| {
            eng.post_dispatch_hook = id;
        });
    }

    pub(crate) fn flush_pending_measurements(self) {
        let deferred = self.engine.with_mut(|eng| {
            let Some(pending) = eng.pending_measurement.take() else {
                return Default::default();
            };
            eng.pending_raw_now_ms = pending.raw_now_ms;
            eng.emitted_scroll.anchor_host_clock(pending.raw_now_ms);
            eng.reconcile_and_sync(self.signals, pending.trigger, pending.now_ms, false)
        });
        deferred.flush();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn on_item_layout(
        self,
        index: usize,
        key: ItemKey,
        item_type: ItemType,
        width: f32,
        height: f32,
        load_state: ItemLoadState,
        now_ms: u64,
        schedule_post_dispatch: impl FnOnce(PostDispatchHookId) -> bool,
    ) {
        let deferred = self.engine.with_mut(|eng| {
            if eng.fixed_item_size_px16.is_some() || eng.callbacks.get_item_size.is_some() {
                return Default::default();
            }
            if index >= eng.sizes.len() || eng.catalog().key(index) != key {
                return Default::default();
            }
            let measured_px = match eng.layout.axis() {
                Axis::Vertical => height,
                Axis::Horizontal => width,
            };
            if !measured_px.is_finite() || measured_px <= 0.0 {
                return Default::default();
            }
            let outcome = eng.sizes.record_measurement(
                index,
                key,
                item_type,
                Px16::from_f32_item(measured_px),
                load_state,
            );
            if !outcome.changed
                && eng.anchor.reveal_phase() == RevealPhase::Revealed
                && !eng.anchor.is_scroll_to_active()
                && !eng.anchor.is_web_lock_active()
            {
                return Default::default();
            }
            let now = eng.now_or_step(now_ms);
            let is_tail_grow = outcome.delta_px16 > 0 && index.saturating_add(1) == eng.sizes.len();
            let trigger = if is_tail_grow {
                ReconcileTrigger::TailGrow
            } else {
                ReconcileTrigger::Measurement
            };
            if let Some(hook_id) = eng.post_dispatch_hook
                && schedule_post_dispatch(hook_id)
            {
                if outcome.changed {
                    eng.layout.mark_item_measured(index, &eng.sizes);
                }
                match &mut eng.pending_measurement {
                    Some(pending) => {
                        if matches!(trigger, ReconcileTrigger::Measurement) {
                            pending.trigger = ReconcileTrigger::Measurement;
                        }
                        pending.now_ms = pending.now_ms.max(now);
                        pending.raw_now_ms = pending.raw_now_ms.max(now_ms);
                    }
                    None => {
                        eng.pending_measurement = Some(PendingMeasurement {
                            trigger,
                            now_ms: now,
                            raw_now_ms: now_ms,
                        });
                    }
                }
                return Default::default();
            }
            if outcome.changed {
                let budget = eng.chunk_budget();
                let _ = eng.layout.on_item_measured(index, &eng.sizes, budget);
            }
            eng.reconcile_and_sync(self.signals, trigger, now, false)
        });
        deferred.flush();
    }

    pub(crate) fn refresh_load_states(self) {
        let deferred = self.engine.with_mut(|eng| {
            let mut any_changed = false;
            for placed in &eng.visible_buf {
                let ls = eng.load_state_for(placed.index);
                if eng.sizes.load_state(placed.index) != ls {
                    eng.sizes.set_load_state(placed.index, ls);
                    any_changed = true;
                }
            }
            if !any_changed {
                return Default::default();
            }
            let now = eng.now_or_step(0);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    pub(crate) fn initial_for_slot(self, slot_id: SlotId) -> MountedItemInit {
        self.engine.with(|eng| eng.initial_for_slot(slot_id))
    }

    pub(crate) fn show_slot(self, slot: SlotSignals, key: ItemKey, waits: bool) {
        self.engine.with(|eng| eng.show_slot(slot, key, waits));
    }

    pub(crate) fn register_slot(self, slot: SlotSignals) {
        self.engine.with_mut(|eng| eng.slots.mounted(slot.slot_id, slot));
    }

    pub(crate) fn unregister_slot(self, slot_id: SlotId) {
        let _ = self.engine.try_write(|eng| eng.slots.unmounted(slot_id));
    }

    /// Computes the exact pinned-header-cleared scroll target in logical pixels for `index` and
    /// `align` without mutating scroll state (`None` if disposed or out of bounds).
    pub(crate) fn scroll_target_for_index_with_clearance(
        self,
        index: usize,
        align: ScrollAlign,
    ) -> Option<f64> {
        self.engine
            .try_write(|eng| {
                if eng.layout.is_dirty() {
                    let _ = eng.layout.recompute_chunk(&eng.sizes, 0);
                }
                let vp = eng.viewport_main_px16;
                let current = eng.anchor.session().scroll_clamped();
                let covered = eng
                    .sticky_engine
                    .covering(&eng.sticky_specs, &eng.sizes, index)
                    .min(vp);
                let target = eng.layout.scroll_target_for_index(
                    index,
                    align,
                    &eng.sizes,
                    vp.saturating_sub(covered),
                    current.saturating_add_px16(covered),
                )?;
                let total = eng.layout.total_extent(&eng.sizes);
                let max_scroll = total.saturating_sub_px16(vp);
                Some(target.saturating_sub_px16(covered).min(max_scroll).to_f64())
            })
            .ok()
            .flatten()
    }

    /// Returns the normalized `[0.0, 1.0]` start position of `index` within `total_extent`
    /// (`None` if disposed or out of bounds), flushing dirty layout chunks first.
    pub(crate) fn item_offset_fraction(self, index: usize) -> Option<f32> {
        self.engine
            .try_write(|eng| {
                if eng.layout.is_dirty() {
                    let _ = eng.layout.recompute_chunk(&eng.sizes, 0);
                }
                let len = eng.sizes.len();
                if index >= len || len == 0 {
                    return None;
                }
                let total = eng.layout.total_extent(&eng.sizes).to_f64();
                if total > 0.0 && total.is_finite() {
                    let catalog = eng.catalog();
                    if let Some(frame) =
                        eng.layout
                            .item_frame(index, &eng.sizes, &catalog, eng.viewport_cross_px16)
                    {
                        return Some(
                            (frame.main_offset_px16.to_f64() / total).clamp(0.0, 1.0) as f32,
                        );
                    }
                }
                Some(((index as f64) / (len as f64)).clamp(0.0, 1.0) as f32)
            })
            .ok()
            .flatten()
    }
}
