//! Ergonomic `Copy` reactive controller handle ([`VirtualListController`]) for
//! [`super::list::VirtualList`], [`super::grid::VirtualGrid`], and
//! [`super::masonry::VirtualMasonry`].

mod internal;
mod layout_ext;

use core::ops::Range;

use nativeview_reactive::{LocalSignal, ReadSignal, Signal, StoredValue, untrack};

use crate::anchor::{InitialAnchor, ReconcileTrigger, RevealPhase, UserScrollState};
use crate::estimator::ItemKey;
use crate::layout::{NavDirection, ScrollAlign, VirtualLayout};
use crate::px::Px16Sum;
use crate::recycle::AssignedSlot;
use crate::size_model::ItemLoadState;
use crate::view::hold::PlacedSpan;
use crate::view::config::VirtualListControllerConfig;
use crate::view::engine::ops::ControllerEngine;
use crate::view::engine::types::{
    ControllerSignals, PersistedAnchor, ScrollCommand, SpacerSnapshot, sanitize_nonneg_f64,
};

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
        let persisted_anchor = Signal::new(PersistedAnchor::NONE);
        let restored = persisted_anchor.peek().to_snapshot();
        if let Some(restored) = restored {
            config.anchor.initial_anchor = InitialAnchor::Snapshot(restored);
        }
        let initial_reveal = match config.anchor.initial_anchor {
            InitialAnchor::Start => RevealPhase::Revealed,
            _ => RevealPhase::Settling,
        };
        let initial_at_end = config.anchor.stick_to_end.enabled
            && matches!(config.anchor.initial_anchor, InitialAnchor::End);
        let holds = config.scroll_edge.holds();
        let engine_val = ControllerEngine::new(config, Box::new(layout));
        let init_total = engine_val.layout.total_extent(&engine_val.sizes).to_f64();
        let init_count = engine_val.sizes.len();
        let init_cols = engine_val.layout.active_columns();

        let signals = ControllerSignals {
            visible_range: LocalSignal::new(0..0),
            scroll_offset: LocalSignal::new(0.0),
            is_at_end: LocalSignal::new(initial_at_end),
            reveal_phase: LocalSignal::new(initial_reveal),
            total_extent: LocalSignal::new(init_total),
            viewport_main: LocalSignal::new(0.0),
            viewport_cross: LocalSignal::new(0.0),
            active_columns: LocalSignal::new(init_cols),
            item_count: LocalSignal::new(init_count),
            mutation_epoch: LocalSignal::new(0),
            spacers: LocalSignal::new(SpacerSnapshot {
                visual_total_px: init_total as f32,
                ..SpacerSnapshot::default()
            }),
            placed: holds.then(|| LocalSignal::new(PlacedSpan::default())),
            scroll_cmd: LocalSignal::new(ScrollCommand::default()),
            slot_order: LocalSignal::new(Vec::with_capacity(64)),
            sticky_placements: LocalSignal::new(Vec::with_capacity(8)),
            sticky_scroll_px16: LocalSignal::new(Px16Sum::ZERO),
            persisted_anchor,
        };
        let axis = config.axis;
        let ctrl = Self { engine: StoredValue::new(engine_val), signals };
        nativeview_view::ScrollMemory::bind(
            persisted_anchor.persistent_key(),
            restored.is_some(),
            move || {
                let (offset, room) = (ctrl.scroll_offset().get(), f64::from(ctrl.viewport_main().get()));
                let is_there = room > 0.0 && ctrl.item_count().get() > 0;
                let max = (ctrl.total_extent().get() - room).max(0.0);
                (is_there && ctrl.reveal_phase().get() == RevealPhase::Revealed).then_some(match axis {
                    crate::layout::Axis::Vertical => ((0.0, offset), (0.0, max)),
                    crate::layout::Axis::Horizontal => ((offset, 0.0), (max, 0.0)),
                })
            },
            move |x, y| match axis {
                crate::layout::Axis::Vertical => ctrl.scroll_to_offset(y),
                crate::layout::Axis::Horizontal => ctrl.scroll_to_offset(x),
            },
        );
        ctrl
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

    /// Monotonic structural-mutation epoch bumped whenever items are inserted, removed, resized in
    /// count, or replaced via [`Self::replace_items`].
    #[inline]
    pub fn mutation_epoch(self) -> ReadSignal<u64> {
        self.signals.mutation_epoch.read_only()
    }

    #[inline]
    fn bump_mutation_epoch(self) {
        if let Ok(cur) = self.signals.mutation_epoch.try_with_untracked(|&v| v) {
            let _ = self.signals.mutation_epoch.try_set(cur.wrapping_add(1));
        }
    }

    fn jump_to_scroll_with_state(
        self,
        user_state: UserScrollState,
        target_from_max: impl FnOnce(Px16Sum) -> Px16Sum,
    ) {
        let Ok(deferred) = self.engine.try_write(|eng| {
            let now = eng.now_or_step(0);
            if eng.layout.is_dirty() {
                let _ = eng.layout.recompute_chunk(&eng.sizes, 0);
            }
            let total = eng.layout.total_extent(&eng.sizes);
            let max_scroll = total.saturating_sub_px16(eng.viewport_main_px16);
            let target = target_from_max(max_scroll).min(max_scroll);
            eng.anchor.cancel_scroll_to_index();
            eng.velocity.reset();
            eng.velocity.seed_offset(target);
            eng.prepared_window.clear();
            eng.pending_prev_visual = Some(eng.host_visual_scroll);
            eng.anchor.on_user_scroll(
                user_state,
                target.raw().min(i64::MAX as u64) as i64,
            );
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, true)
        }) else {
            return;
        };
        deferred.flush();
    }

    /// Jumps to logical scroll offset `px` while keeping [`UserScrollState::Scrubbing`] active so
    /// variable-height measurements refining under a minimap drag never yank the viewport.
    pub(crate) fn scrub_to_offset(self, px: f64) {
        let clamped_px = sanitize_nonneg_f64(px);
        self.jump_to_scroll_with_state(UserScrollState::Scrubbing, |_| Px16Sum::from_f64(clamped_px));
    }

    /// Programmatically scrolls `index` into view according to `align`, converging cleanly as
    /// variable-height items measure. Pinned sticky headers do not cover it.
    pub fn scroll_to_index(self, index: usize, align: ScrollAlign) {
        let Ok(deferred) = self.engine.try_write(|eng| {
            let now = eng.now_or_step(0);
            if eng.layout.is_dirty() {
                let _ = eng.layout.recompute_chunk(&eng.sizes, 0);
            }
            eng.anchor.set_user_state(UserScrollState::Idle);
            eng.velocity.reset();
            eng.prepared_window.clear();
            eng.pending_prev_visual = Some(eng.host_visual_scroll);
            eng.anchor.request_scroll_to_index(index, align);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
        }) else {
            return;
        };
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
        self.jump_to_scroll_with_state(UserScrollState::Idle, |_| Px16Sum::from_f64(clamped_px));
    }

    /// Scrolls to the start of the list (`offset = 0.0`).
    pub fn scroll_to_start(self) {
        self.scroll_to_offset(0.0);
    }

    /// Scrolls to the end of the list (`offset = max_scroll`) and re-engages `stick_to_end` when
    /// enabled.
    pub fn scroll_to_end(self) {
        self.jump_to_scroll_with_state(UserScrollState::Idle, |max_scroll| max_scroll);
    }

    /// Prepends `count` items at index `0`, shifting existing measurements and compensating scroll
    /// offset atomically via MVCP so visible content does not jump.
    pub fn prepend(self, count: usize) {
        if count == 0 {
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.prepared_window.clear();
            eng.sizes.prepend(count);
            eng.layout.on_prepend(count, &eng.sizes);
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            }
            eng.edge_latch.on_dataset_changed(eng.sizes.len());
            eng.reconcile_and_sync(
                self.signals,
                ReconcileTrigger::Prepend { count },
                now,
                false,
            )
        });
        deferred.flush();
        self.bump_mutation_epoch();
    }

    /// Appends `count` items at the end of the list (triggering `stick_to_end` when engaged).
    pub fn append(self, count: usize) {
        if count == 0 {
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.prepared_window.clear();
            eng.sizes.append(count);
            eng.layout.sync_sizes(&eng.sizes);
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            }
            eng.edge_latch.on_dataset_changed(eng.sizes.len());
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Append { count }, now, false)
        });
        deferred.flush();
        self.bump_mutation_epoch();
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
            eng.prepared_window.clear();
            let at_end = index >= eng.sizes.len();
            eng.sizes.insert_at(index, count);
            eng.layout.on_insert_at(index, count, &eng.sizes);
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            }
            eng.edge_latch.on_dataset_changed(eng.sizes.len());
            let trigger = if at_end {
                ReconcileTrigger::Append { count }
            } else {
                ReconcileTrigger::Mutation
            };
            eng.reconcile_and_sync(self.signals, trigger, now, false)
        });
        deferred.flush();
        self.bump_mutation_epoch();
    }

    /// Removes `count` items starting at `index`, preserving visible content via key-based MVCP.
    pub fn remove_at(self, index: usize, count: usize) {
        if count == 0 {
            return;
        }
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            eng.prepared_window.clear();
            eng.sizes.remove_at(index, count);
            eng.layout.on_remove_at(index, count, &eng.sizes);
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            }
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
        self.bump_mutation_epoch();
    }

    /// Updates total logical item count to `new_count` incrementally.
    pub fn set_count(self, new_count: usize) {
        let (changed, deferred) = self.engine.with_mut(|eng| {
            let old_count = eng.sizes.len();
            if new_count == old_count {
                return (false, Default::default());
            }
            let now = eng.now_or_step(0);
            eng.prepared_window.clear();
            let trigger = if new_count > old_count {
                let delta = new_count - old_count;
                eng.sizes.append(delta);
                eng.edge_latch.on_dataset_changed(new_count);
                ReconcileTrigger::Append { count: delta }
            } else {
                eng.sizes.truncate(new_count);
                ReconcileTrigger::Mutation
            };
            eng.layout.sync_sizes(&eng.sizes);
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            }
            (true, eng.reconcile_and_sync(self.signals, trigger, now, false))
        });
        deferred.flush();
        if changed {
            self.bump_mutation_epoch();
        }
    }

    /// Takes in that the items are others than before: some came, went, or moved.
    ///
    /// What is on the screen stays where it is, found by its [`ItemKey`]. Sizes that were measured are kept by key.
    /// Costs as much as there are items. If you know that items were only added at an end, use [`Self::append`] or
    /// [`Self::prepend`].
    pub fn replace_items(self, count: usize) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            if count != eng.sizes.len() {
                eng.edge_latch.on_dataset_changed(count);
            }
            eng.sizes.reset(count);
            eng.prepared_window.clear();
            eng.layout.sync_sizes(&eng.sizes);
            if eng.callbacks.get_col_span.is_some() {
                eng.apply_col_spans();
            }
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
        self.bump_mutation_epoch();
    }

    /// Clears all measured sizes and cached entries so visible items re-measure cleanly.
    pub fn invalidate_sizes(self) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            let len = eng.sizes.len();
            eng.sizes.cache_mut().clear();
            eng.sizes.reset(len);
            eng.prepared_window.clear();
            eng.layout.sync_sizes(&eng.sizes);
            eng.reconcile_and_sync(self.signals, ReconcileTrigger::Mutation, now, false)
        });
        deferred.flush();
    }

    /// Invalidates the cached measurement for a single item identified by `key`.
    pub fn invalidate_item(self, key: ItemKey) {
        let deferred = self.engine.with_mut(|eng| {
            let now = eng.now_or_step(0);
            if let Some(idx) = eng.resolve_key(key, 0, 0) {
                let _ = eng.sizes.clear_measurement(idx, key);
                let budget = eng.chunk_budget();
                let _ = eng.layout.on_item_measured(idx, &eng.sizes, budget);
            } else {
                let _ = eng.sizes.cache_mut().remove(key);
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
        let Ok(deferred) = self.engine.try_write(|eng| {
            let prev = eng.anchor.session().user_state;
            eng.anchor.set_user_state(state);
            if state == UserScrollState::Idle
                && (prev != UserScrollState::Idle || eng.prepared_window.is_some())
            {
                let now = eng.now_or_step(0);
                eng.velocity.reset();
                eng.prepared_window.clear();
                eng.reconcile_and_sync(self.signals, ReconcileTrigger::Tick, now, false)
            } else {
                Default::default()
            }
        }) else {
            return;
        };
        deferred.flush();
    }

    /// Returns the current [`UserScrollState`] (or [`UserScrollState::Idle`] if disposed).
    pub fn user_scroll_state(self) -> UserScrollState {
        self.engine
            .try_with(|eng| eng.anchor.session().user_state)
            .unwrap_or(UserScrollState::Idle)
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
        self.flush_pending_measurements();
        self.engine.with_mut(|eng| {
            if eng.layout.is_dirty() {
                let _ = eng.layout.recompute_chunk(&eng.sizes, 0);
            }
            eng.navigate(current, dir)
        })
    }

    /// Total number of `reconcile_and_sync` passes executed by this controller.
    #[inline]
    pub fn reconcile_count(self) -> u64 {
        self.engine.with(|eng| eng.reconcile_count)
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
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.coord_mapper.is_compressed())
    }

    /// Current visual scroll container extent in logical pixels.
    pub fn visual_extent(self) -> f64 {
        self.flush_pending_measurements();
        self.engine
            .with(|eng| eng.coord_mapper.visual_extent().to_f64())
    }

    /// Keeps the slot of an item while it is scrolled away: it is hidden, but no other item gets it, so what
    /// `render_recycled_item` leaves in it stays mounted and has the pointer or the focus that it had. That is for something
    /// people hold on to, as a card that they drag. `None` lets go of it.
    pub fn keep(self, key: Option<ItemKey>) {
        let _is_there = self.engine.try_write(|eng| eng.slots.keep(key));
    }

    /// Current monotonic `Scroll::requested_scroll_seq` value.
    pub fn requested_scroll_seq(self) -> u32 {
        untrack(|| self.signals.scroll_cmd.get().seq)
    }

    /// Number of mounted slots that hold an item.
    pub fn active_slot_count(self) -> usize {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.assigned_slot_count())
    }

    /// Returns a snapshot of currently active [`AssignedSlot`] entries.
    pub fn active_slots(self) -> Vec<AssignedSlot> {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.active_slots_snapshot().to_vec())
    }
}
