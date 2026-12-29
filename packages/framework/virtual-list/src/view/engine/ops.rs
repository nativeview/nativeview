//! Core [`ControllerEngine`] reconciliation and zero-allocation signal synchronization.

use core::ops::Range;

use nativeview_reactive::untrack;
use nativeview_view::PostDispatchHookId;

use crate::anchor::{AnchorAction, AnchorEngine, ReconcileTrigger, RevealPhase, UserScrollState};
use crate::estimator::{ItemKey, LayoutSignature};
use crate::layout::{
    Axis, InlineDirection, ItemCatalog, LinearLayout, LinearLayoutConfig, NavDirection, PlacedItem,
    ViewportGeometry, VirtualLayout, VisibleWindow,
};
use crate::px::{Px16, Px16Sum};
use crate::recycle::AssignedSlot;
use crate::scroll_helpers::{
    CoordMapper, EdgeLatch, VelocityTracker, ViewabilityEvent, ViewabilityTracker,
};
use crate::size_model::{ItemLoadState, SizeModel, SizeModelConfig};
use crate::sticky::{StickyHeaderEngine, StickyHeaderPlacement, StickySpec};
use crate::view::config::VirtualListControllerConfig;
use crate::view::engine::types::{
    CallbackCatalog, CallbackSpanProvider, ControllerCallbacks, ControllerSignals,
    DeferredCallbacks, EmittedScrollGuard, PendingMeasurement, PreparedWindow, ScrollCommand,
    advance_scroll_seq, resolve_key_index, step_clock,
};
use crate::view::recycled::SlotSignals;
use crate::view::slot::SlotSet;

/// Duration (ms) without scroll events before an active `Flinging` gesture settles back to `Idle`.
const FLING_SETTLE_MS: u64 = 150;

/// Core mutable state of a [`super::controller::VirtualListController`].
pub(crate) struct ControllerEngine {
    pub config: VirtualListControllerConfig,
    pub layout: Box<dyn VirtualLayout>,
    pub sizes: SizeModel,
    pub anchor: AnchorEngine,
    pub velocity: VelocityTracker,
    pub coord_mapper: CoordMapper,
    pub edge_latch: EdgeLatch,
    pub viewability: ViewabilityTracker,
    pub sticky_engine: StickyHeaderEngine,
    pub sticky_specs: Vec<StickySpec>,
    pub sticky_flat: Vec<usize>,
    pub sticky_has_levels: bool,
    pub viewport_main_px16: Px16,
    pub viewport_cross_px16: Px16,
    pub fixed_item_size_px16: Option<Px16>,
    pub text_scale_q: u16,
    pub last_scroll_ms: u64,
    pub synthetic_ms: u64,
    pub pending_raw_now_ms: u64,
    pub drag_moved_since_down: bool,
    pub emitted_scroll: EmittedScrollGuard,
    pub pending_prev_visual: Option<Px16Sum>,
    pub host_visual_scroll: Px16Sum,
    pub last_emitted_prefetch: Range<usize>,
    pub req_seq: u32,
    pub callbacks: ControllerCallbacks,
    pub visible_buf: Vec<PlacedItem>,
    pub sticky_buf: Vec<StickyHeaderPlacement>,
    pub viewability_events_buf: Vec<ViewabilityEvent>,
    pub slots: SlotSet<ItemKey, SlotSignals>,
    /// Items were inserted, removed, or reordered since the slots were last moved.
    pub reindexed: bool,
    pub last_window: VisibleWindow,
    pub pending_measurement: Option<PendingMeasurement>,
    pub post_dispatch_hook: Option<PostDispatchHookId>,
    pub prepared_window: PreparedWindow,
    pub reconcile_count: u64,
}

impl ControllerEngine {
    pub(crate) fn new(
        config: VirtualListControllerConfig,
        mut layout: Box<dyn VirtualLayout>,
    ) -> Self {
        let fixed_px16 = config.fixed_item_size.map(Px16::from_f32_item);
        let initial_est =
            fixed_px16.unwrap_or_else(|| Px16::from_f32_item(config.item_size_estimate));
        let sizes = SizeModel::with_config(
            config.item_count,
            SizeModelConfig {
                initial_estimate: initial_est,
                ..SizeModelConfig::default()
            },
        );
        layout.sync_sizes(&sizes);
        let anchor = AnchorEngine::new(config.anchor, Px16::ZERO);
        let coord_mapper = if config.enable_web_coord_compression {
            CoordMapper::with_limit(
                Px16Sum::from_px_u64(config.web_max_safe_scroll_px),
                Px16Sum::from_px_u64(config.web_page_span_px),
            )
        } else {
            CoordMapper::native()
        };
        let mut velocity = VelocityTracker::new();
        velocity.seed_offset(Px16Sum::ZERO);

        Self {
            edge_latch: EdgeLatch::new(config.edge_latch),
            viewability: ViewabilityTracker::with_capacity(config.viewability, 64),
            sticky_engine: StickyHeaderEngine::new(config.sticky_mode),
            config,
            layout,
            sizes,
            anchor,
            velocity,
            coord_mapper,
            sticky_specs: Vec::new(),
            sticky_flat: Vec::new(),
            sticky_has_levels: false,
            viewport_main_px16: Px16::ZERO,
            viewport_cross_px16: Px16::ZERO,
            fixed_item_size_px16: fixed_px16,
            text_scale_q: 100,
            last_scroll_ms: 0,
            synthetic_ms: 0,
            pending_raw_now_ms: 0,
            drag_moved_since_down: false,
            emitted_scroll: EmittedScrollGuard::default(),
            pending_prev_visual: None,
            host_visual_scroll: Px16Sum::ZERO,
            last_emitted_prefetch: 0..0,
            req_seq: 0,
            callbacks: ControllerCallbacks::default(),
            visible_buf: Vec::with_capacity(64),
            sticky_buf: Vec::with_capacity(8),
            viewability_events_buf: Vec::with_capacity(64),
            slots: SlotSet::new(64),
            reindexed: false,
            last_window: VisibleWindow::default(),
            pending_measurement: None,
            post_dispatch_hook: None,
            prepared_window: PreparedWindow::default(),
            reconcile_count: 0,
        }
    }

    pub(crate) fn default_linear_layout(config: &VirtualListControllerConfig) -> LinearLayout {
        LinearLayout::new(LinearLayoutConfig {
            axis: config.axis,
            direction: config.direction,
            positioning: config.positioning,
            gap_px16: Px16::from_f32(config.gap),
            padding_start_px16: Px16::from_f32(config.padding_start),
            padding_end_px16: Px16::from_f32(config.padding_end),
        })
    }

    #[inline]
    pub(crate) fn catalog(&self) -> CallbackCatalog {
        CallbackCatalog {
            len: self.sizes.len(),
            get_key: self.callbacks.get_key,
            get_item_type: self.callbacks.get_item_type,
        }
    }

    #[inline]
    pub(crate) fn now_or_step(&mut self, now_ms: u64) -> u64 {
        self.pending_raw_now_ms = now_ms;
        self.emitted_scroll.anchor_host_clock(now_ms);
        step_clock(&mut self.synthetic_ms, now_ms)
    }

    #[inline]
    pub(crate) fn chunk_budget(&self) -> usize {
        self.config.recompute_chunk_size
    }

    pub(crate) fn apply_col_spans(&mut self) {
        if let Some(cb) = self.callbacks.get_col_span {
            let provider = CallbackSpanProvider { cb };
            self.layout.set_spans_from_provider(&provider, &self.sizes);
        }
    }

    pub(crate) fn set_fixed_item_size(&mut self, fixed: Option<f32>) {
        let next = fixed.map(Px16::from_f32_item);
        if self.fixed_item_size_px16 == next {
            return;
        }
        self.config.fixed_item_size = fixed;
        self.fixed_item_size_px16 = next;
        if let Some(px) = next {
            let len = self.sizes.len();
            self.sizes = SizeModel::with_config(
                len,
                SizeModelConfig {
                    initial_estimate: px,
                    ..SizeModelConfig::default()
                },
            );
            self.layout.sync_sizes(&self.sizes);
            if self.callbacks.get_col_span.is_some() {
                self.apply_col_spans();
            }
        }
    }

    pub(crate) fn set_sticky_specs(&mut self, specs: &[StickySpec]) {
        self.sticky_specs.clear();
        self.sticky_specs.extend_from_slice(specs);
        self.sticky_flat.clear();
        self.sticky_has_levels = false;
        for s in specs {
            self.sticky_flat.push(s.index);
            if s.level > 0 {
                self.sticky_has_levels = true;
            }
        }
    }

    pub(crate) fn update_viewport(&mut self, main_px: f32, cross_px: f32) -> (bool, bool) {
        let new_main = Px16::from_f32(main_px);
        let has_cross = cross_px.is_finite() && cross_px > 0.0;
        let new_cross = if has_cross { Px16::from_f32(cross_px) } else { self.viewport_cross_px16 };
        let main_changed = new_main != self.viewport_main_px16;
        let cross_changed = has_cross && new_cross != self.viewport_cross_px16;
        if main_changed {
            self.viewport_main_px16 = new_main;
            self.anchor.set_viewport_main(new_main);
        }
        if cross_changed {
            let anchor_info = self.anchor.current_anchor().and_then(|snap| {
                let idx = self.resolve_key(snap.key, snap.last_index, 0)?;
                Some((idx, snap.edge_offset_px16))
            });
            self.viewport_cross_px16 = new_cross;
            let (anchor_idx, anchor_edge) = match anchor_info {
                Some((idx, edge)) => (Some(idx), edge),
                None => (None, 0),
            };
            let (cols_changed, _) = self.layout.on_cross_axis_resize(
                new_cross,
                &self.sizes,
                anchor_idx,
                anchor_edge,
                self.viewport_main_px16,
            );
            let cols_u16 = self.layout.active_columns().min(u16::MAX as usize) as u16;
            let mut sig_changed = false;
            if self.fixed_item_size_px16.is_none() && self.callbacks.get_item_size.is_none() {
                let sig = LayoutSignature::compute(
                    new_cross,
                    self.text_scale_q,
                    cols_u16,
                    Px16::from_f32(self.config.gap),
                    self.layout.axis().as_u8(),
                );
                sig_changed = self.sizes.set_layout_signature(sig);
            }
            if cols_changed && self.callbacks.get_col_span.is_some() {
                self.apply_col_spans();
            } else if sig_changed {
                self.layout.sync_sizes(&self.sizes);
            }
        }
        (main_changed, cross_changed)
    }

    pub(crate) fn hydrate_range(&mut self, start: usize, end: usize) {
        let len = self.sizes.len();
        let hi = end.min(len);
        let catalog = self.catalog();
        for idx in start.min(hi)..hi {
            let key = catalog.key(idx);
            let item_type = catalog.item_type(idx);
            let load_state = self.load_state_for(idx);
            self.sizes.set_load_state(idx, load_state);
            if let Some(get_size) = self.callbacks.get_item_size {
                if !self.sizes.is_measured(idx)
                    && let Some(sz) = untrack(|| get_size.try_call(idx))
                {
                    let _ = self.sizes.record_measurement(
                        idx,
                        key,
                        item_type,
                        Px16::from_f32_item(sz),
                        load_state,
                    );
                }
            } else if self.fixed_item_size_px16.is_none() && !self.sizes.is_measured(idx) {
                let _ = self.sizes.hydrate_item(idx, key, item_type);
            }
        }
    }

    #[inline]
    pub(crate) fn load_state_for(&self, index: usize) -> ItemLoadState {
        match self.callbacks.get_load_state {
            Some(cb) => untrack(|| cb.try_call(index)).unwrap_or(ItemLoadState::Ready),
            None => self.sizes.load_state(index),
        }
    }

    #[inline]
    pub(crate) fn fixed_main_for_index(&self, index: usize) -> Option<f32> {
        if let Some(fixed) = self.fixed_item_size_px16 {
            return Some(fixed.to_f32());
        }
        if let Some(cb) = self.callbacks.get_item_size {
            return untrack(|| cb.try_call(index)).filter(|v| v.is_finite() && *v > 0.0);
        }
        None
    }

    pub(crate) fn resolve_key(
        &self,
        key: ItemKey,
        hint: usize,
        prepend_shift: usize,
    ) -> Option<usize> {
        let catalog = self.catalog();
        resolve_key_index(&catalog, key, hint, prepend_shift)
    }

    pub(crate) fn reconcile_and_sync(
        &mut self,
        signals: ControllerSignals,
        trigger: ReconcileTrigger,
        now_ms: u64,
        force_scroll_cmd: bool,
    ) -> DeferredCallbacks {
        let pending = self.pending_measurement.take();
        let raw_now_ms = core::mem::take(&mut self.pending_raw_now_ms).max(pending.map_or(0, |p| p.raw_now_ms));
        let trigger = match (trigger, pending) {
            (ReconcileTrigger::Tick, Some(p)) => p.trigger,
            _ => trigger,
        };
        self.reconcile_count = self.reconcile_count.wrapping_add(1);
        // Item indices may have moved, and a slot only knows the index its item had when shown.
        self.reindexed |= matches!(
            trigger,
            ReconcileTrigger::Prepend { .. } | ReconcileTrigger::Mutation
        );
        let prepend_shift = match trigger {
            ReconcileTrigger::Prepend { count } => count,
            _ => 0,
        };

        if self.anchor.session().user_state == UserScrollState::Flinging
            && now_ms.saturating_sub(self.last_scroll_ms) >= FLING_SETTLE_MS
        {
            self.anchor.set_user_state(UserScrollState::Idle);
            self.velocity.reset();
            self.velocity.seed_offset(self.anchor.session().scroll_clamped());
            self.prepared_window.clear();
        }
        self.prepared_window.expire_if_idle(
            self.anchor.session().user_state == UserScrollState::Idle,
            now_ms,
        );

        if matches!(
            trigger,
            ReconcileTrigger::Tick | ReconcileTrigger::Measurement | ReconcileTrigger::TailGrow
        ) && self.layout.is_dirty()
        {
            let budget = self.chunk_budget();
            let _ = self.layout.recompute_chunk(&self.sizes, budget);
        }

        if self.callbacks.get_item_size.is_some()
            && !self.sizes.is_empty()
            && self.sizes.len() <= 1024
        {
            let before = self.sizes.total_extent();
            self.hydrate_range(0, self.sizes.len());
            if self.sizes.total_extent() != before {
                self.layout.sync_sizes(&self.sizes);
            }
        }

        let prev_visual_scroll = self.pending_prev_visual.take().unwrap_or_else(|| {
            self.coord_mapper.logical_to_visual(self.anchor.session().scroll_clamped())
        });
        let catalog = self.catalog();
        if let Some(index) = self.anchor.scroll_to_target() {
            let covered = self.sticky_engine.covering(&self.sticky_specs, self.sticky_has_levels, &self.sizes, index);
            self.anchor.set_scroll_to_covered(covered);
        }
        let mut action = if self.viewport_main_px16.raw() > 0 {
            self.anchor.reconcile(
                self.layout.as_ref(),
                &self.sizes,
                trigger,
                now_ms,
                |k, hint| resolve_key_index(&catalog, k, hint, prepend_shift),
            )
        } else {
            AnchorAction::None
        };

        let known_sizes =
            self.fixed_item_size_px16.is_some() || self.callbacks.get_item_size.is_some();
        let all_sizes_exact = self.fixed_item_size_px16.is_some()
            || (self.callbacks.get_item_size.is_some() && self.sizes.len() <= 1024);
        if all_sizes_exact
            && self.viewport_main_px16.raw() > 0
            && self.anchor.is_scroll_to_active()
        {
            // All item sizes were exact before `reconcile`, so a single step already landed
            // at the final offset; clear `scroll_to` so subsequent mutations/resizes do not
            // re-snap to a stale raw index.
            self.anchor.cancel_scroll_to_index();
        }
        if known_sizes
            && self.anchor.reveal_phase() == RevealPhase::Settling
            && self.viewport_main_px16.raw() > 0
            && !self.sizes.is_empty()
        {
            for _ in 0..6 {
                if self.callbacks.get_item_size.is_some() && self.sizes.len() > 1024 {
                    let probe_scroll = self.anchor.session().scroll_clamped();
                    let probe_vp = ViewportGeometry::new(
                        probe_scroll,
                        self.viewport_main_px16,
                        self.viewport_cross_px16,
                        Px16::ZERO,
                        Px16::ZERO,
                    );
                    let probe_win = self.layout.compute_visible(
                        &self.sizes,
                        &catalog,
                        &probe_vp,
                        &mut self.visible_buf,
                    );
                    self.hydrate_range(probe_win.start_index, probe_win.end_index);
                }
                let step_action = self.anchor.reconcile(
                    self.layout.as_ref(),
                    &self.sizes,
                    ReconcileTrigger::Tick,
                    now_ms,
                    |k, hint| resolve_key_index(&catalog, k, hint, 0),
                );
                if matches!(step_action, AnchorAction::Adjust { .. }) {
                    action = step_action;
                }
                if self.anchor.reveal_phase() == RevealPhase::Revealed {
                    break;
                }
            }
        }

        let total_logical = self.layout.total_extent(&self.sizes);
        self.coord_mapper.update_metrics(total_logical, self.viewport_main_px16);
        let max_vis = self.coord_mapper.visual_extent().saturating_sub_px16(self.viewport_main_px16);
        self.host_visual_scroll = self.host_visual_scroll.min(max_vis);
        let logical_scroll = self.anchor.session().scroll_clamped();
        let mut visual_scroll = self.coord_mapper.logical_to_visual(logical_scroll);

        let (base_before, base_after) = self.velocity.overscan_px16(&self.config.overscan);
        let (ov_before, ov_after, keep_prepared) =
            crate::view::engine::types::expand_overscan_with_prepared_window(
                logical_scroll,
                self.viewport_main_px16,
                base_before,
                base_after,
                self.prepared_window.range,
                self.config.row_content,
            );
        if !keep_prepared {
            self.prepared_window.clear();
        }
        let vp_geom = ViewportGeometry::new(
            logical_scroll, self.viewport_main_px16, self.viewport_cross_px16, ov_before, ov_after,
        );
        let mut window = self.layout.compute_visible(&self.sizes, &catalog, &vp_geom, &mut self.visible_buf);

        if self.visible_buf.is_empty() && !self.sizes.is_empty() && self.layout.is_dirty() {
            let _ = self.layout.recompute_chunk(&self.sizes, 0);
            let updated_total = self.layout.total_extent(&self.sizes);
            self.coord_mapper
                .update_metrics(updated_total, self.viewport_main_px16);
            window =
                self.layout
                    .compute_visible(&self.sizes, &catalog, &vp_geom, &mut self.visible_buf);
        }

        if !self.visible_buf.is_empty() {
            let before_total = self.sizes.total_extent();
            self.hydrate_range(window.start_index, window.end_index);
            if self.sizes.total_extent() != before_total {
                self.layout.sync_sizes(&self.sizes);
                let updated_total = self.layout.total_extent(&self.sizes);
                self.coord_mapper
                    .update_metrics(updated_total, self.viewport_main_px16);
                visual_scroll = self.coord_mapper.logical_to_visual(logical_scroll);
                window = self.layout.compute_visible(
                    &self.sizes,
                    &catalog,
                    &vp_geom,
                    &mut self.visible_buf,
                );
            }
        }

        let emit_cmd = force_scroll_cmd || matches!(action, AnchorAction::Adjust { .. });
        let next_scroll_cmd = if emit_cmd {
            self.req_seq = advance_scroll_seq(self.req_seq);
            self.emitted_scroll.record(prev_visual_scroll, visual_scroll, raw_now_ms, now_ms);
            self.host_visual_scroll = visual_scroll;
            let target_f32 = visual_scroll.to_f32();
            match self.layout.axis() {
                Axis::Vertical => ScrollCommand { req_x: None, req_y: Some(target_f32), seq: self.req_seq },
                Axis::Horizontal => {
                    let signed_x = if self.layout.direction() == InlineDirection::Rtl && target_f32 > 0.0 {
                        -target_f32
                    } else {
                        target_f32
                    };
                    ScrollCommand { req_x: Some(signed_x), req_y: None, seq: self.req_seq }
                }
            }
        } else {
            untrack(|| signals.scroll_cmd.get())
        };

        if !self.visible_buf.is_empty() {
            self.anchor.capture_anchor(&self.visible_buf);
        }
        self.last_window = window;

        let align_end_px16 = self
            .anchor
            .align_items_at_end_spacer(window.total_extent_px16);
        let spacer_snap = self.compute_spacer_snapshot(&window, align_end_px16);

        self.assign_slots();
        self.compute_sticky_headers(&catalog, logical_scroll);
        let reindexed = core::mem::take(&mut self.reindexed);

        let deferred = self.collect_deferred_callbacks(logical_scroll, &window, now_ms);
        self.commit_signals(
            signals,
            &window,
            logical_scroll,
            align_end_px16,
            spacer_snap,
            next_scroll_cmd,
            reindexed,
        );
        deferred
    }

    fn compute_sticky_headers(&mut self, catalog: &CallbackCatalog, logical_scroll: Px16Sum) {
        if self.sticky_specs.is_empty() {
            self.sticky_buf.clear();
            return;
        }
        let gap_px16 = Px16::from_f32(self.config.gap);
        let pad_start_px16 = Px16::from_f32(self.config.padding_start);
        if self.sticky_has_levels {
            self.sticky_engine.compute_leveled(
                &self.sticky_specs,
                &self.sizes,
                catalog,
                gap_px16,
                pad_start_px16,
                logical_scroll,
                &mut self.sticky_buf,
            );
        } else {
            self.sticky_engine.compute(
                &self.sticky_flat,
                &self.sizes,
                catalog,
                gap_px16,
                pad_start_px16,
                logical_scroll,
                &mut self.sticky_buf,
            );
        }
    }

    fn collect_deferred_callbacks(
        &mut self,
        logical_scroll: Px16Sum,
        window: &VisibleWindow,
        now_ms: u64,
    ) -> DeferredCallbacks {
        let mut deferred = DeferredCallbacks {
            on_range_needed: self.callbacks.on_range_needed,
            on_start_reached: self.callbacks.on_start_reached,
            on_end_reached: self.callbacks.on_end_reached,
            on_viewable_items_changed: self.callbacks.on_viewable_items_changed,
            ..DeferredCallbacks::default()
        };
        if self.viewport_main_px16.raw() == 0 {
            return deferred;
        }

        deferred.edge_events = self.edge_latch.update(
            logical_scroll,
            self.viewport_main_px16,
            window.total_extent_px16,
            self.sizes.len(),
        );

        if self.callbacks.on_range_needed.is_some() {
            let next_prefetch = self.velocity.prefetch_range(
                window.start_index,
                window.end_index,
                self.sizes.len(),
                &self.config.prefetch,
            );
            if next_prefetch != self.last_emitted_prefetch && !next_prefetch.is_empty() {
                self.last_emitted_prefetch = next_prefetch.clone();
                deferred.range_needed = Some(next_prefetch);
            }
        }

        if self.callbacks.on_viewable_items_changed.is_some() {
            let vp_end = logical_scroll.saturating_add_px16(self.viewport_main_px16);
            self.viewability.update(
                &self.visible_buf,
                logical_scroll,
                vp_end,
                now_ms,
                &mut self.viewability_events_buf,
            );
            if !self.viewability_events_buf.is_empty() {
                deferred.viewable_events = Some(self.viewability_events_buf.clone());
            }
        }
        deferred
    }

    pub(crate) fn assigned_slot_count(&self) -> usize {
        self.slots.active().len()
    }

    pub(crate) fn navigate(&self, current: usize, dir: NavDirection) -> Option<usize> {
        self.layout
            .navigate(current, dir, &self.sizes, self.viewport_main_px16)
    }

    pub(crate) fn active_slots_snapshot(&self) -> &[AssignedSlot] {
        self.slots.active()
    }
}
