//! Ergonomic `Copy` reactive controller handle ([`VirtualListController`]) for
//! [`super::list::VirtualList`].

use core::ops::Range;

use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, untrack};

use crate::anchor::{InitialAnchor, ReconcileTrigger, RevealPhase, UserScrollState};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, ItemCatalog, NavDirection, ScrollAlign, VirtualLayout};
use crate::px::{Px16, Px16Sum};
use crate::recycle::{AssignedSlot, SlotId};
use crate::size_model::ItemLoadState;
use crate::sticky::StickySpec;
use crate::view::config::VirtualListControllerConfig;
use crate::view::engine_ops::ControllerEngine;
use crate::view::engine_types::{
    ControllerCallbacks, ControllerSignals, MountedItemInit, ScrollCommand, SpacerSnapshot,
    sanitize_nonneg_f64,
};
use crate::view::lifecycle::{KeyedRowSignals, RecycledSlotSignals};

/// `Copy` reactive controller handle driving a [`super::list::VirtualList`].
///
/// Allocates its internal state and reactive signals in the current `nativeview-reactive` scope
/// and can be copied freely into event handlers, effects, and child components.
#[derive(Clone, Copy)]
pub struct VirtualListController {
    engine: StoredValue<ControllerEngine>,
    signals: ControllerSignals,
}

impl VirtualListController {
    /// Creates a [`VirtualListController`] using the default [`crate::LinearLayout`] derived from
    /// `config`.
    pub fn new(config: VirtualListControllerConfig) -> Self {
        let layout = ControllerEngine::default_linear_layout(&config);
        Self::with_layout(config, layout)
    }

    /// Shorthand creating a vertical controller with `item_count` items and default configuration.
    pub fn with_count(item_count: usize) -> Self {
        Self::new(VirtualListControllerConfig {
            item_count,
            ..VirtualListControllerConfig::default()
        })
    }

    /// Creates a [`VirtualListController`] backed by a custom [`VirtualLayout`] implementation.
    pub fn with_layout<L: VirtualLayout + 'static>(
        mut config: VirtualListControllerConfig,
        layout: L,
    ) -> Self {
        config.axis = layout.axis();
        config.direction = layout.direction();
        config.positioning = layout.positioning();
        let initial_reveal = match config.anchor.initial_anchor {
            InitialAnchor::Start => RevealPhase::Revealed,
            _ => RevealPhase::Settling,
        };
        let initial_at_end = config.anchor.stick_to_end.enabled
            && matches!(config.anchor.initial_anchor, InitialAnchor::End);
        let engine_val = ControllerEngine::new(config, Box::new(layout));
        let init_total = engine_val.layout.total_extent(&engine_val.sizes).to_f64();
        let init_count = engine_val.sizes.len();

        let signals = ControllerSignals {
            visible_range: LocalSignal::new(0..0),
            scroll_offset: LocalSignal::new(0.0),
            is_at_end: LocalSignal::new(initial_at_end),
            reveal_phase: LocalSignal::new(initial_reveal),
            total_extent: LocalSignal::new(init_total),
            viewport_main: LocalSignal::new(0.0),
            item_count: LocalSignal::new(init_count),
            spacers: LocalSignal::new(SpacerSnapshot {
                visual_total_px: init_total as f32,
                ..SpacerSnapshot::default()
            }),
            scroll_cmd: LocalSignal::new(ScrollCommand::default()),
            visible_keys: LocalSignal::new(Vec::with_capacity(64)),
            slot_order: LocalSignal::new(Vec::with_capacity(64)),
            sticky_placements: LocalSignal::new(Vec::with_capacity(8)),
            sticky_scroll_px: LocalSignal::new(0.0),
        };
        Self {
            engine: StoredValue::new(engine_val),
            signals,
        }
    }

    /// Currently mounted visible item index range (including overscan).
    #[inline]
    pub fn visible_range(self) -> ReadSignal<Range<usize>> {
        self.signals.visible_range.read_only()
    }

    /// Current logical scroll offset along the primary axis in logical pixels.
    #[inline]
    pub fn scroll_offset(self) -> ReadSignal<f64> {
        self.signals.scroll_offset.read_only()
    }

    /// `true` when the list is within `stick_to_end.threshold_px16` of the end (or stuck to end).
    #[inline]
    pub fn is_at_end(self) -> ReadSignal<bool> {
        self.signals.is_at_end.read_only()
    }

    /// Current pre-reveal settling phase (`Settling` vs `Revealed`).
    #[inline]
    pub fn reveal_phase(self) -> ReadSignal<RevealPhase> {
        self.signals.reveal_phase.read_only()
    }

    /// Total logical scrollable content extent in logical pixels.
    #[inline]
    pub fn total_extent(self) -> ReadSignal<f64> {
        self.signals.total_extent.read_only()
    }

    /// Measured (or overridden) main-axis viewport length in logical pixels.
    #[inline]
    pub fn viewport_main(self) -> ReadSignal<f32> {
        self.signals.viewport_main.read_only()
    }

    /// Current logical item count.
    #[inline]
    pub fn item_count(self) -> ReadSignal<usize> {
        self.signals.item_count.read_only()
    }

    /// Programmatically scrolls `index` into view according to `align`, converging cleanly as
    /// variable-height items measure.
    pub fn scroll_to_index(self, index: usize, align: ScrollAlign) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.anchor.set_user_state(UserScrollState::Idle);
            eng.velocity.reset();
            eng.anchor.request_scroll_to_index(index, align);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    /// Resolves `key` to its current logical index and calls [`Self::scroll_to_index`].
    pub fn scroll_to_key(self, key: ItemKey, align: ScrollAlign) -> bool {
        let found = self.engine.with(|eng| eng.resolve_key(key, 0, 0));
        if let Some(idx) = found {
            self.scroll_to_index(idx, align);
            true
        } else {
            false
        }
    }

    /// Programmatically jumps to logical scroll offset `px`, clamped to `0..=max_scroll`.
    pub fn scroll_to_offset(self, px: f64) {
        let clamped_px = sanitize_nonneg_f64(px);
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            let total = eng.layout.total_extent(&eng.sizes);
            let max_scroll = total.saturating_sub_px16(eng.viewport_main_px16);
            let target = Px16Sum::from_f64(clamped_px).min(max_scroll);
            eng.anchor.cancel_scroll_to_index();
            eng.velocity.reset();
            eng.anchor
                .on_user_scroll(UserScrollState::Idle, target.raw().min(i64::MAX as u64) as i64);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, true)
        });
        deferred.flush();
    }

    /// Scrolls to the start of the list (`offset = 0.0`).
    pub fn scroll_to_start(self) {
        self.scroll_to_offset(0.0);
    }

    /// Scrolls to the end of the list (`offset = max_scroll`) and re-engages `stick_to_end` when
    /// enabled.
    pub fn scroll_to_end(self) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            let total = eng.layout.total_extent(&eng.sizes);
            let max_scroll = total.saturating_sub_px16(eng.viewport_main_px16);
            eng.anchor.cancel_scroll_to_index();
            eng.velocity.reset();
            eng.anchor.on_user_scroll(
                UserScrollState::Idle,
                max_scroll.raw().min(i64::MAX as u64) as i64,
            );
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, true)
        });
        deferred.flush();
    }

    /// Prepends `count` items at index `0`, shifting existing measurements and compensating scroll
    /// offset atomically via MVCP so visible content does not jump.
    pub fn prepend(self, count: usize) {
        if count == 0 {
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.sizes.prepend(count);
            eng.edge_latch.on_dataset_changed(eng.sizes.len());
            eng.reconcile_and_sync(
                self.signals,
                ReconcileTrigger::Prepend { count },
                now,
                false,
            )
        });
        deferred.flush();
    }

    /// Appends `count` items at the end of the list (triggering `stick_to_end` when engaged).
    pub fn append(self, count: usize) {
        if count == 0 {
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.sizes.append(count);
            eng.edge_latch.on_dataset_changed(eng.sizes.len());
            eng.reconcile_and_sync(
                self.signals,
                ReconcileTrigger::Append { count },
                now,
                false,
            )
        });
        deferred.flush();
    }

    /// Inserts `count` items at `index`, preserving visible content via key-based MVCP.
    pub fn insert_at(self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        if index == 0 {
            self.prepend(count);
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            let at_end = index >= eng.sizes.len();
            eng.sizes.insert_at(index, count);
            eng.edge_latch.on_dataset_changed(eng.sizes.len());
            let trigger = if at_end {
                ReconcileTrigger::Append { count }
            } else {
                ReconcileTrigger::Mutation
            };
            eng.reconcile_and_sync(self.signals, trigger, now, false)
        });
        deferred.flush();
    }

    /// Removes `count` items starting at `index`, preserving visible content via key-based MVCP.
    pub fn remove_at(self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.sizes.remove_at(index, count);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
    }

    /// Updates total logical item count to `new_count` incrementally.
    pub fn set_count(self, new_count: usize) {
        let deferred = self.engine.with_mut(|eng| {
            let old_count = eng.sizes.len();
            if new_count == old_count {
                return Default::default();
            }
            let now = eng.now_or_step(0);
            let trigger = if new_count > old_count {
                let delta = new_count - old_count;
                eng.sizes.append(delta);
                eng.edge_latch.on_dataset_changed(new_count);
                ReconcileTrigger::Append { count: delta }
            } else {
                eng.sizes.truncate(new_count);
                ReconcileTrigger::Mutation
            };
            eng.reconcile_and_sync(self.signals, trigger, now, false)
        });
        deferred.flush();
    }

    /// Clears all measured sizes and cached entries so visible items re-measure cleanly.
    pub fn invalidate_sizes(self) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            let len = eng.sizes.len();
            eng.sizes.cache_mut().clear();
            eng.sizes.reset(len);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
    }

    /// Invalidates the cached measurement for a single item identified by `key`.
    pub fn invalidate_item(self, key: ItemKey) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            let _ = eng.sizes.cache_mut().remove(key);
            if let Some(idx) = eng.resolve_key(key, 0, 0) {
                let est = eng.sizes.default_estimate();
                let item_type = eng.catalog().item_type(idx);
                let _ = eng.sizes.record_measurement(
                    idx,
                    key,
                    item_type,
                    est,
                    ItemLoadState::Loading,
                );
                eng.sizes.set_load_state(idx, ItemLoadState::Ready);
            }
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Measurement, now, false)
        });
        deferred.flush();
    }

    /// Sets the [`ItemLoadState`] of `index` and refreshes mounted rows.
    pub fn set_item_load_state(self, index: usize, state: ItemLoadState) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.sizes.set_load_state(index, state);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    /// Sets the active [`UserScrollState`]. Transitioning back to `Idle` reconciles deferred work.
    pub fn set_user_scroll_state(self, state: UserScrollState) {
        let deferred = self.engine.with_mut(|eng| {
            let prev = eng.anchor.session().user_state;
            eng.anchor.set_user_state(state);
            if state == UserScrollState::Idle && prev != UserScrollState::Idle {
                let now = eng.now_or_step(0);
                eng.velocity.reset();
                eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
            } else {
                Default::default()
            }
        });
        deferred.flush();
    }

    /// Returns the current [`UserScrollState`].
    pub fn user_scroll_state(self) -> UserScrollState {
        self.engine.with(|eng| eng.anchor.session().user_state)
    }

    /// Advances settling, Web anchor lock TTL, fling idle timeout, and viewability dwell timers.
    pub fn tick(self, now_ms: u64) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(now_ms);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        });
        deferred.flush();
    }

    /// Resolves keyboard navigation from `current` in `dir`.
    pub fn navigate(self, current: usize, dir: NavDirection) -> Option<usize> {
        self.engine.with(|eng| eng.navigate(current, dir))
    }

    /// Returns the current effective size (measured or estimated) of `index` in logical pixels.
    pub fn item_size(self, index: usize) -> f32 {
        self.engine.with(|eng| eng.sizes.size_of(index).to_f32())
    }

    /// Returns `true` if `index` currently has a recorded measurement.
    pub fn is_item_measured(self, index: usize) -> bool {
        self.engine.with(|eng| eng.sizes.is_measured(index))
    }

    /// Returns `true` when page-based Web coordinate compression is currently active.
    pub fn is_web_compressed(self) -> bool {
        self.engine.with(|eng| eng.coord_mapper.is_compressed())
    }

    /// Current visual scroll container extent in logical pixels.
    pub fn visual_extent(self) -> f64 {
        self.engine.with(|eng| eng.coord_mapper.visual_extent().to_f64())
    }

    /// Current monotonic `Scroll::requested_scroll_seq` value.
    pub fn requested_scroll_seq(self) -> u32 {
        untrack(|| self.signals.scroll_cmd.get().seq)
    }

    /// Number of active recycled slots currently bound in [`super::LifecycleMode::Recycled`].
    pub fn active_slot_count(self) -> usize {
        self.engine.with(|eng| eng.assigned_slot_count())
    }

    /// Returns a snapshot of currently active [`AssignedSlot`] entries.
    pub fn active_slots(self) -> Vec<AssignedSlot> {
        self.engine
            .with(|eng| eng.active_slots_snapshot().to_vec())
    }

    pub(crate) fn config(self) -> VirtualListControllerConfig {
        self.engine.with(|eng| eng.config)
    }

    pub(crate) fn signals(self) -> ControllerSignals {
        self.signals
    }

    pub(crate) fn set_callbacks(self, callbacks: ControllerCallbacks) {
        self.engine.with_mut(|eng| eng.callbacks = callbacks);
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
            let (main_px, cross_px) = match eng.layout.axis() {
                Axis::Vertical => (height, width),
                Axis::Horizontal => (width, height),
            };
            if !main_px.is_finite() || main_px <= 0.0 {
                return Default::default();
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

    pub(crate) fn on_host_scroll(self, visual_offset_px: f64, now_ms: u64) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(now_ms);
            let signed_px = if visual_offset_px.is_finite() {
                visual_offset_px
            } else {
                0.0
            };
            if eng.anchor.session().user_state == UserScrollState::Idle
                && let Some(emitted) = eng.last_emitted_visual_scroll
            {
                let cur_vis = Px16Sum::from_f64(signed_px.max(0.0));
                if cur_vis.abs_diff(emitted).raw() <= Px16::HYSTERESIS.raw() as u64 {
                    eng.last_emitted_visual_scroll = None;
                    return Default::default();
                }
            }
            eng.last_emitted_visual_scroll = None;
            eng.last_scroll_ms = now;

            let logical_signed_px16 = if signed_px < 0.0 {
                -((Px16Sum::from_f64(-signed_px).raw()).min(i64::MAX as u64) as i64)
            } else {
                let logical = eng.coord_mapper.visual_to_logical(Px16Sum::from_f64(signed_px));
                logical.raw().min(i64::MAX as u64) as i64
            };
            let clamped_logical = if logical_signed_px16 <= 0 {
                Px16Sum::ZERO
            } else {
                Px16Sum(logical_signed_px16 as u64)
            };
            let _ = eng.velocity.record(clamped_logical, now);
            let user_state = eng.anchor.session().user_state;
            eng.anchor.on_user_scroll(user_state, logical_signed_px16);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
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
    ) {
        let deferred = self.engine.with_mut(|eng| {
            if eng.fixed_item_size_px16.is_some() || eng.callbacks.get_item_size.is_some() {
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
            if !outcome.changed && eng.anchor.reveal_phase() == RevealPhase::Revealed {
                return Default::default();
            }
            let now = eng.now_or_step(now_ms);
            let is_tail_grow =
                outcome.delta_px16 > 0 && index.saturating_add(1) == eng.sizes.len();
            let trigger = if is_tail_grow {
                ReconcileTrigger::TailGrow
            } else {
                ReconcileTrigger::Measurement
            };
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

    pub(crate) fn initial_for_key(self, key: ItemKey) -> Option<MountedItemInit> {
        self.engine.with(|eng| eng.initial_for_key(key))
    }

    pub(crate) fn initial_for_slot(self, slot_id: SlotId) -> MountedItemInit {
        self.engine.with(|eng| eng.initial_for_slot(slot_id))
    }

    pub(crate) fn register_keyed_row(self, key: ItemKey, row: KeyedRowSignals) {
        self.engine.with_mut(|eng| {
            if let Some(existing) = eng.keyed_rows.iter_mut().find(|(k, _)| *k == key) {
                existing.1 = row;
            } else {
                eng.keyed_rows.push((key, row));
            }
        });
    }

    pub(crate) fn unregister_keyed_row(self, key: ItemKey) {
        let _ = self.engine.try_write(|eng| {
            if let Some(pos) = eng.keyed_rows.iter().position(|(k, _)| *k == key) {
                eng.keyed_rows.swap_remove(pos);
            }
        });
    }

    pub(crate) fn register_recycled_slot(self, slot: RecycledSlotSignals) {
        self.engine.with_mut(|eng| {
            if let Some(existing) = eng
                .recycled_slots
                .iter_mut()
                .find(|s| s.slot_id == slot.slot_id)
            {
                *existing = slot;
            } else {
                eng.recycled_slots.push(slot);
            }
        });
    }

    pub(crate) fn unregister_recycled_slot(self, slot_id: SlotId) {
        let _ = self.engine.try_write(|eng| {
            if let Some(pos) = eng.recycled_slots.iter().position(|s| s.slot_id == slot_id) {
                eng.recycled_slots.swap_remove(pos);
            }
        });
    }
}
