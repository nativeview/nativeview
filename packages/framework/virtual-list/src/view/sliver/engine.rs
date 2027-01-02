//! Internal engine state and signal synchronization for [`super::SliverController`].

use core::ops::Range;

use nativeview_reactive::{LocalSignal, Signal, batch, untrack};
use nativeview_view::PostDispatchHookId;

use crate::anchor::UserScrollState;
use crate::estimator::{ItemKey, ItemType, LayoutSignature};
use crate::layout::{Axis, InlineDirection, ItemCatalog, ViewportGeometry};
use crate::px::{Px16, Px16Sum};
use crate::recycle::{SlotId, SlotRequest};
use crate::sliver::{
    SliverAnchorSnapshot, SliverCatalogProvider, SliverCoordinator, SliverCoordinatorConfig,
    SliverKind, SliverSlice, SliverSliceBuffers, SliverStickyPlacement,
};
use crate::view::engine::types::{
    CallbackCatalog, CallbackSpanProvider, EmittedScrollGuard, PreparedWindow, ScrollCommand,
    advance_scroll_seq, resolve_key_index, sanitize_nonneg_f64, step_clock,
};
use crate::view::scroller::hear::RestTimer;
use crate::view::sliver::controller::SliverControllerConfig;
use crate::view::sliver::descriptors::SliverRenderSpec;
use crate::view::slot::{Slot, SlotBinding, SlotSet, set_if_changed};
use crate::view::hold::PlacedSpan;
use crate::view::sync_signal_vec;

/// Composite stable identity key for a mounted child item inside a sliver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SliverItemKey {
    pub sliver_key: ItemKey,
    pub item_key: ItemKey,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BoxSliverSignals {
    pub main_offset: LocalSignal<f32>,
    pub fixed_extent: LocalSignal<Option<f32>>,
    pub is_pinned: LocalSignal<bool>,
}

/// Signals of one mounted item slot. Place and size belong to the assigned item, the indices to
/// the shown one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SliverItemSignals {
    pub slot_id: SlotId,
    pub binding: SlotBinding<SliverItemKey>,
    pub sliver_index: LocalSignal<usize>,
    pub item_index: LocalSignal<usize>,
    pub item_type: ItemType,
    pub main_offset: LocalSignal<f32>,
    pub cross_offset: LocalSignal<f32>,
    pub cross_size: LocalSignal<f32>,
    pub fixed_main_size: LocalSignal<Option<f32>>,
    /// Main size the slot is held at while it shows another item's content.
    pub held_main_size: LocalSignal<Option<f32>>,
}

impl Slot<SliverItemKey> for SliverItemSignals {
    fn binding(&self) -> SlotBinding<SliverItemKey> {
        self.binding
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SliverSignals {
    pub scroll_offset: LocalSignal<f64>,
    pub total_extent: LocalSignal<f64>,
    /// What the hold layer covers, for a view that has one.
    pub placed: Option<LocalSignal<PlacedSpan>>,
    pub viewport_main: LocalSignal<f32>,
    pub viewport_cross: LocalSignal<f32>,
    pub sliver_count: LocalSignal<usize>,
    pub visible_sliver_range: LocalSignal<Range<usize>>,
    pub scroll_cmd: LocalSignal<ScrollCommand>,
    pub box_keys: LocalSignal<Vec<ItemKey>>,
    /// Mounted item slots in node order.
    pub item_slots: LocalSignal<Vec<SlotId>>,
    pub sticky_placements: LocalSignal<Vec<SliverStickyPlacement>>,
    pub persisted_scroll: Signal<f64>,
}

struct SliverCatalogs {
    scratch: Vec<Option<CallbackCatalog>>,
}

impl SliverCatalogs {
    fn build(specs: &[SliverRenderSpec], lens: &[usize]) -> Self {
        let mut scratch = Vec::with_capacity(specs.len());
        for (i, spec) in specs.iter().enumerate() {
            let entry = match spec {
                SliverRenderSpec::Items {
                    get_key,
                    get_item_type,
                    ..
                } if get_key.is_some() || get_item_type.is_some() => Some(CallbackCatalog {
                    len: lens.get(i).copied().unwrap_or(0),
                    get_key: *get_key,
                    get_item_type: *get_item_type,
                }),
                _ => None,
            };
            scratch.push(entry);
        }
        Self { scratch }
    }
}

impl SliverCatalogProvider for SliverCatalogs {
    #[inline]
    fn catalog_for(&self, sliver_index: usize) -> Option<&dyn ItemCatalog> {
        self.scratch
            .get(sliver_index)
            .and_then(|o| o.as_ref().map(|c| c as &dyn ItemCatalog))
    }
}

pub(crate) struct SliverEngine {
    pub config: SliverControllerConfig,
    pub coordinator: SliverCoordinator,
    pub specs: Vec<SliverRenderSpec>,
    sliver_lens_scratch: Vec<usize>,
    pub buffers: SliverSliceBuffers,
    pub last_slice: SliverSlice,
    pub viewport_main_px16: Px16,
    pub viewport_cross_px16: Px16,
    pub scroll_px16: Px16Sum,
    pub user_state: UserScrollState,
    pub emitted_scroll: EmittedScrollGuard,
    pub pending_prev_scroll: Option<Px16Sum>,
    pub(crate) req_seq: u32,
    pub(crate) next_box_keys: Vec<ItemKey>,
    pub mounted_boxes: Vec<(ItemKey, BoxSliverSignals)>,
    pub items: SlotSet<SliverItemKey, SliverItemSignals>,
    /// A host scroll is running (cleared when it settles).
    pub scrolling: bool,
    pub pending_measurement: bool,
    pub pending_mvcp_snap: Option<Option<SliverAnchorSnapshot>>,
    pub post_dispatch_hook: Option<PostDispatchHookId>,
    /// Runs while there is a prepared window or a scroll.
    pub rest: RestTimer,
    pub prepared_window: PreparedWindow,
    pub synthetic_ms: u64,
    pub pending_raw_now_ms: u64,
    pub sync_count: u64,
}

impl SliverEngine {
    pub(crate) fn new(config: SliverControllerConfig) -> Self {
        let coord_cfg = SliverCoordinatorConfig {
            axis: config.axis,
            direction: config.direction,
            sliver_gap_px16: Px16::from_f32(config.sliver_gap),
            padding_start_px16: Px16::from_f32(config.padding_start),
            padding_end_px16: Px16::from_f32(config.padding_end),
            sticky_mode: config.sticky_mode,
        };
        Self {
            config,
            coordinator: SliverCoordinator::new(coord_cfg),
            specs: Vec::new(),
            sliver_lens_scratch: Vec::new(),
            buffers: SliverSliceBuffers::with_capacity(16, 128, 8),
            last_slice: SliverSlice::default(),
            viewport_main_px16: Px16::ZERO,
            viewport_cross_px16: Px16::ZERO,
            scroll_px16: Px16Sum::ZERO,
            user_state: UserScrollState::Idle,
            emitted_scroll: EmittedScrollGuard::default(),
            pending_prev_scroll: None,
            req_seq: 0,
            next_box_keys: Vec::with_capacity(16),
            mounted_boxes: Vec::with_capacity(16),
            items: SlotSet::new(128),
            scrolling: false,
            pending_measurement: false,
            pending_mvcp_snap: None,
            post_dispatch_hook: None,
            rest: RestTimer::default(),
            prepared_window: PreparedWindow::default(),
            synthetic_ms: 0,
            pending_raw_now_ms: 0,
            sync_count: 0,
        }
    }

    pub(crate) fn sliver_index_by_key(&self, key: ItemKey) -> Option<usize> {
        (0..self.coordinator.sliver_count()).find(|&i| self.coordinator.sliver_key(i) == Some(key))
    }

    fn resolve_item_key_in_sliver(
        &self,
        sliver_idx: usize,
        item_key: ItemKey,
        hint: usize,
    ) -> Option<usize> {
        let len = self.coordinator.sliver(sliver_idx)?.item_len();
        match self.specs.get(sliver_idx)? {
            SliverRenderSpec::Items {
                get_key,
                get_item_type,
                ..
            } => {
                let cat = CallbackCatalog {
                    len,
                    get_key: *get_key,
                    get_item_type: *get_item_type,
                };
                resolve_key_index(&cat, item_key, hint, 0)
            }
            _ => None,
        }
    }

    pub(crate) fn visual_offset(&self, logical_start: Px16Sum, size: Px16, total: Px16Sum) -> f32 {
        match (self.config.axis, self.config.direction) {
            (Axis::Horizontal, InlineDirection::Rtl) => total
                .saturating_sub(logical_start)
                .saturating_sub_px16(size)
                .to_f32(),
            _ => logical_start.to_f32(),
        }
    }

    pub(crate) fn capture_mvcp_if_eligible(&self) -> Option<SliverAnchorSnapshot> {
        if self.config.mvcp_enabled
            && self.user_state == UserScrollState::Idle
            && self.scroll_px16.raw() > 0
        {
            self.coordinator
                .capture_anchor(self.scroll_px16, &self.buffers, false)
        } else {
            None
        }
    }

    pub(crate) fn restore_mvcp(&mut self, snap: Option<SliverAnchorSnapshot>) -> bool {
        let Some(anchor) = snap else {
            return false;
        };
        let restored =
            self.coordinator
                .restore_anchor(anchor, self.viewport_main_px16, |s_idx, k, hint| {
                    self.resolve_item_key_in_sliver(s_idx, k, hint)
                });
        if let Some(target) = restored
            && target.abs_diff(self.scroll_px16).raw() > u64::from(Px16::HYSTERESIS.raw())
        {
            self.scroll_px16 = target;
            return true;
        }
        false
    }

    pub(crate) fn resize_slivers_for_cross_axis(&mut self, new_cross: Px16) {
        let count = self.coordinator.sliver_count();
        let axis_u8 = self.config.axis.as_u8();
        let vp_main = self.viewport_main_px16;
        for i in 0..count {
            let (span_cb, is_auto_measured) = match self.specs.get(i) {
                Some(SliverRenderSpec::Items {
                    get_col_span,
                    fixed_item_size,
                    ..
                }) => (*get_col_span, fixed_item_size.is_none()),
                _ => (None, false),
            };
            let mut extent_dirty = false;
            if let Some(kind) = self.coordinator.sliver_mut(i) {
                match kind {
                    SliverKind::Linear { layout, sizes } => {
                        if is_auto_measured {
                            let sig = LayoutSignature::compute(
                                new_cross,
                                100,
                                1,
                                layout.config().gap_px16,
                                axis_u8,
                            );
                            if sizes.set_layout_signature(sig) {
                                extent_dirty = true;
                            }
                        }
                    }
                    SliverKind::Grid { layout, sizes } => {
                        let cols_changed = layout.set_columns_for_width(new_cross, sizes);
                        let sig_changed = if is_auto_measured {
                            let cols_u16 = layout.active_columns().min(u16::MAX as usize) as u16;
                            let sig = LayoutSignature::compute(
                                new_cross,
                                100,
                                cols_u16,
                                layout.config().main_gap_px16,
                                axis_u8,
                            );
                            sizes.set_layout_signature(sig)
                        } else {
                            false
                        };
                        if cols_changed && let Some(cb) = span_cb {
                            let p = CallbackSpanProvider { cb };
                            layout.set_spans_from_provider(&p, sizes);
                        } else if sig_changed {
                            layout.sync(sizes);
                        }
                        extent_dirty = cols_changed || sig_changed;
                    }
                    SliverKind::Masonry { layout, sizes } => {
                        let cols_changed = layout.set_columns_for_width(new_cross, sizes);
                        let sig_changed = if is_auto_measured {
                            let cols_u16 = layout.active_columns().min(u16::MAX as usize) as u16;
                            let sig = LayoutSignature::compute(
                                new_cross,
                                100,
                                cols_u16,
                                layout.config().main_gap_px16,
                                axis_u8,
                            );
                            sizes.set_layout_signature(sig)
                        } else {
                            false
                        };
                        if cols_changed && let Some(cb) = span_cb {
                            let p = CallbackSpanProvider { cb };
                            layout.set_spans_from_provider(&p, sizes);
                        } else if sig_changed {
                            layout.sync(sizes);
                        }
                        extent_dirty = cols_changed || sig_changed;
                    }
                    SliverKind::Custom { layout, sizes } => {
                        let (cols_changed, _) =
                            layout.on_cross_axis_resize(new_cross, sizes, None, 0, vp_main);
                        let sig_changed = if is_auto_measured {
                            let cols_u16 = layout.active_columns().min(u16::MAX as usize) as u16;
                            let sig = LayoutSignature::compute(
                                new_cross,
                                100,
                                cols_u16,
                                Px16::ZERO,
                                axis_u8,
                            );
                            sizes.set_layout_signature(sig)
                        } else {
                            false
                        };
                        if sig_changed {
                            layout.sync_sizes(sizes);
                        }
                        extent_dirty = cols_changed || sig_changed;
                    }
                    SliverKind::Box { .. } | SliverKind::StickyHeader { .. } => {}
                }
            }
            if extent_dirty {
                let _ = self.coordinator.sync_sliver_extent(i);
            }
        }
    }

    pub(crate) fn jump_to_scroll(&mut self, signals: SliverSignals, target: Px16Sum) {
        let _ = step_clock(&mut self.synthetic_ms, 0);
        self.user_state = UserScrollState::Idle;
        self.scrolling = false;
        self.pending_prev_scroll = Some(self.scroll_px16);
        self.scroll_px16 = target;
        self.prepared_window.clear();
        self.sync(signals, true, true);
    }

    pub(crate) fn on_viewport_layout(
        &mut self,
        signals: SliverSignals,
        width: f32,
        height: f32,
        now_ms: u64,
    ) {
        self.emitted_scroll.anchor_host_clock(now_ms);
        let (main_px, cross_px) = match self.config.axis {
            Axis::Vertical => (height, width),
            Axis::Horizontal => (width, height),
        };
        let has_main = main_px.is_finite() && main_px > 0.0;
        let has_cross = cross_px.is_finite() && cross_px > 0.0;
        let new_main = if has_main { Px16::from_f32(main_px) } else { self.viewport_main_px16 };
        let new_cross = if has_cross { Px16::from_f32(cross_px) } else { self.viewport_cross_px16 };
        let main_changed = has_main && new_main != self.viewport_main_px16;
        let cross_changed = has_cross && new_cross != self.viewport_cross_px16;
        if !main_changed && !cross_changed {
            return;
        }
        self.pending_raw_now_ms = now_ms;
        let _ = step_clock(&mut self.synthetic_ms, now_ms);
        let pending_snap = self.pending_mvcp_snap.take().flatten();
        let snap = if pending_snap.is_some() { pending_snap } else if cross_changed { self.capture_mvcp_if_eligible() } else { None };
        self.viewport_main_px16 = new_main;
        self.viewport_cross_px16 = new_cross;
        self.coordinator.flush_dirty_slivers();
        if cross_changed {
            self.resize_slivers_for_cross_axis(new_cross);
        }
        self.pending_prev_scroll = Some(self.scroll_px16);
        let emit = self.restore_mvcp(snap);
        self.sync(signals, emit, true);
    }

    pub(crate) fn set_box_extent(
        &mut self,
        signals: SliverSignals,
        sliver_index: usize,
        extent_px: f32,
    ) -> bool {
        let pending_snap = self.pending_mvcp_snap.take();
        let snap = match pending_snap {
            Some(existing) => existing,
            None => self.capture_mvcp_if_eligible(),
        };
        if !self
            .coordinator
            .set_box_extent(sliver_index, Px16::from_f32_item(extent_px))
        {
            self.pending_mvcp_snap = pending_snap;
            return false;
        }
        self.coordinator.flush_dirty_slivers();
        self.prepared_window.clear();
        self.pending_prev_scroll = Some(self.scroll_px16);
        let emit = self.restore_mvcp(snap);
        self.sync(signals, emit, true);
        true
    }

    pub(crate) fn on_host_scroll(&mut self, signals: SliverSignals, offset_px: f64, now_ms: u64) {
        self.rest.start();
        // `sliver/mod.rs` already negates horizontal RTL host `ev.x()` into positive logical space.
        let signed = if offset_px.is_finite() { offset_px } else { 0.0 };
        if self.user_state == UserScrollState::Idle {
            if self.emitted_scroll.check_host_scroll(signed, now_ms, self.synthetic_ms).is_some() {
                let now = if now_ms > 0 { step_clock(&mut self.synthetic_ms, now_ms) } else { self.synthetic_ms };
                if self.prepared_window.expire_if_idle(true, now) && self.viewport_main_px16.raw() > 0 {
                    self.sync(signals, false, false);
                }
                return;
            }
        } else {
            self.emitted_scroll.clear();
        }
        let now = step_clock(&mut self.synthetic_ms, now_ms);
        let expired = self.prepared_window.expire_if_idle(self.user_state == UserScrollState::Idle, now);
        let next = Px16Sum::from_f64(sanitize_nonneg_f64(signed));
        if next == self.scroll_px16 && !expired { return; }
        self.scroll_px16 = next;
        self.scrolling = true;
        self.sync(signals, false, false);
    }

    pub(crate) fn tick(&mut self, signals: SliverSignals, now_ms: u64) {
        self.emitted_scroll.anchor_host_clock(now_ms);
        let now = step_clock(&mut self.synthetic_ms, now_ms);
        if self.prepared_window.expire_if_idle(self.user_state == UserScrollState::Idle, now)
            && self.viewport_main_px16.raw() > 0
        {
            self.sync(signals, false, false);
        }
    }

    pub(crate) fn on_prepare_rect(&mut self, signals: SliverSignals, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
        self.emitted_scroll.anchor_host_clock(now_ms);
        let now = step_clock(&mut self.synthetic_ms, now_ms);
        let next = crate::view::engine::types::extract_prepare_main_visual_range(
            self.config.axis, self.config.direction, x, y, width, height,
        )
        .map(|(s, e)| (Px16Sum::from_f64(s), Px16Sum::from_f64(e)));
        if self.prepared_window.set(next, now, &self.rest) && self.viewport_main_px16.raw() > 0 {
            self.sync(signals, false, false);
        }
    }

    pub(crate) fn sync(
        &mut self,
        signals: SliverSignals,
        emit_scroll_cmd: bool,
        allow_clamp_emit: bool,
    ) {
        let raw_now_ms = core::mem::take(&mut self.pending_raw_now_ms);
        self.coordinator.flush_dirty_slivers();
        self.pending_measurement = false;
        self.pending_mvcp_snap = None;
        self.sync_count = self.sync_count.wrapping_add(1);
        let total = self.coordinator.total_extent();
        let max_scroll = total.saturating_sub_px16(self.viewport_main_px16);
        let prev_scroll = self.pending_prev_scroll.take().unwrap_or(self.scroll_px16);
        let pre_clamp = self.scroll_px16;
        self.scroll_px16 = self.scroll_px16.min(max_scroll);
        let clamped = allow_clamp_emit
            && self.viewport_main_px16.raw() > 0
            && self.scroll_px16 != pre_clamp;

        self.sliver_lens_scratch.clear();
        for i in 0..self.coordinator.sliver_count() {
            let len = self.coordinator.sliver(i).map_or(0, SliverKind::item_len);
            self.sliver_lens_scratch.push(len);
        }
        let catalogs = SliverCatalogs::build(&self.specs, &self.sliver_lens_scratch);
        let ov = Px16::from_f32(self.config.overscan_px);
        let (ov_before, ov_after, keep_prepared) =
            crate::view::engine::types::expand_overscan_with_prepared_window(
                self.scroll_px16,
                self.viewport_main_px16,
                ov,
                ov,
                self.prepared_window.range,
                self.config.row_content,
            );
        if !keep_prepared {
            self.prepared_window.clear();
        }
        let vp = ViewportGeometry::new(
            self.scroll_px16,
            self.viewport_main_px16,
            self.viewport_cross_px16,
            ov_before,
            ov_after,
        );
        self.last_slice = self
            .coordinator
            .compute_slice(&vp, &catalogs, &mut self.buffers);

        self.next_box_keys.clear();
        for active in &self.buffers.active_slivers {
            if matches!(
                self.coordinator.sliver(active.sliver_index),
                Some(SliverKind::Box { .. } | SliverKind::StickyHeader { .. })
            ) {
                self.next_box_keys.push(active.sliver_key);
            }
        }
        self.items.assign(
            self.buffers.items.iter().enumerate().map(|(index, placed)| SlotRequest {
                index,
                key: SliverItemKey {
                    sliver_key: placed.sliver_key,
                    item_key: placed.local.key,
                },
                item_type: placed.local.item_type,
            }),
            |last, next| u8::from(last.sliver_key == next.sliver_key),
            self.scrolling,
        );

        let next_cmd = if emit_scroll_cmd || clamped {
            self.req_seq = advance_scroll_seq(self.req_seq);
            self.emitted_scroll.record(prev_scroll, self.scroll_px16, raw_now_ms, self.synthetic_ms);
            let target = self.scroll_px16.to_f32();
            match self.config.axis {
                Axis::Vertical => ScrollCommand { req_x: None, req_y: Some(target), seq: self.req_seq },
                Axis::Horizontal => ScrollCommand {
                    req_x: Some(match self.config.direction {
                        InlineDirection::Ltr => target,
                        InlineDirection::Rtl => if target > 0.0 { -target } else { 0.0 },
                    }),
                    req_y: None,
                    seq: self.req_seq,
                },
            }
        } else {
            untrack(|| signals.scroll_cmd.get())
        };

        let scroll_f64 = self.scroll_px16.to_f64();
        let total_f64 = self.last_slice.total_extent_px16.to_f64();
        let vp_m = self.viewport_main_px16.to_f32();
        let vp_c = self.viewport_cross_px16.to_f32();
        let s_cnt = self.coordinator.sliver_count();
        let s_range = self.last_slice.first_sliver..self.last_slice.end_sliver;

        batch(|| {
            if (untrack(|| signals.scroll_offset.get()) - scroll_f64).abs() > 1e-6 {
                signals.scroll_offset.set(scroll_f64);
            }
            // At the end of what is there while a list has no item yet, the place farther down is still the right one.
            let is_cut_off = signals.persisted_scroll.peek() > scroll_f64
                && self.scroll_px16 == max_scroll
                && self.coordinator.has_empty_list();
            if signals.persisted_scroll.peek() != scroll_f64 && !is_cut_off {
                signals.persisted_scroll.set(scroll_f64);
            }
            if (untrack(|| signals.total_extent.get()) - total_f64).abs() > 1e-6 {
                signals.total_extent.set(total_f64);
            }
            if (untrack(|| signals.viewport_main.get()) - vp_m).abs() > 1e-4 {
                signals.viewport_main.set(vp_m);
            }
            if (untrack(|| signals.viewport_cross.get()) - vp_c).abs() > 1e-4 {
                signals.viewport_cross.set(vp_c);
            }
            if untrack(|| signals.sliver_count.get()) != s_cnt {
                signals.sliver_count.set(s_cnt);
            }
            if untrack(|| signals.visible_sliver_range.get()) != s_range {
                signals.visible_sliver_range.set(s_range);
            }
            if untrack(|| signals.scroll_cmd.get()) != next_cmd {
                signals.scroll_cmd.set(next_cmd);
            }

            for &(skey, sigs) in &self.mounted_boxes {
                if let Some(active) = self
                    .buffers
                    .active_slivers
                    .iter()
                    .find(|a| a.sliver_key == skey)
                {
                    let off = self.visual_offset(
                        active.global_offset_px16,
                        active.extent_px16.saturating_to_px16(),
                        self.last_slice.total_extent_px16,
                    );
                    if (untrack(|| sigs.main_offset.get()) - off).abs() > 1e-4 {
                        sigs.main_offset.set(off);
                    }
                    let next_fixed = match self.specs.get(active.sliver_index) {
                        Some(SliverRenderSpec::Box { fixed_extent: true, .. })
                        | Some(SliverRenderSpec::StickyHeader { fixed_extent: true, .. }) => {
                            Some(active.extent_px16.to_f32())
                        }
                        _ => None,
                    };
                    if untrack(|| sigs.fixed_extent.get()) != next_fixed { sigs.fixed_extent.set(next_fixed); }
                    let pinned = self.buffers.sticky_headers.iter().any(|st| st.sliver_key == skey && st.is_pinned);
                    if untrack(|| sigs.is_pinned.get()) != pinned { sigs.is_pinned.set(pinned); }
                }
            }

            self.sync_items();
            if let Some(placed) = signals.placed {
                set_if_changed(placed, self.placed_span());
            }
            sync_signal_vec(signals.item_slots, self.items.order());
            sync_signal_vec(signals.box_keys, &self.next_box_keys);
            sync_signal_vec(signals.sticky_placements, &self.buffers.sticky_headers);
        });
    }
}
