//! Reactive [`SliverController`] and [`SliverControllerConfig`] for [`super::SliverScrollView`].

use core::ops::Range;

use nativeview_reactive::{Callback, LocalSignal, ReadSignal, Signal, StoredValue, untrack};
use nativeview_view::{AnyView, IntoAnyView, Node, PostDispatchHookId, ScrollMemory};

use crate::anchor::UserScrollState;
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, InlineDirection, ScrollAlign};
use crate::px::{Px16, Px16Sum};
use crate::recycle::SlotId;
use crate::size_model::ItemLoadState;
use crate::sliver::{
    ActiveSliver, SliverCoordinator, SliverKind, SliverPlacedItem, SliverStickyPlacement,
};
use crate::sticky::StickyMode;
use crate::view::hold::PlacedSpan;
use crate::view::engine::types::{ScrollCommand, sanitize_nonneg_f64};
use crate::view::rendering::{RowContent, ScrollEdge};
use crate::view::scroller::place::SliverPlace;
use crate::view::sliver::descriptors::{Sliver, SliverRenderSpec};
use crate::view::sliver::engine::{
    BoxSliverSignals, SliverEngine, SliverItemKey, SliverItemSignals, SliverSignals,
};

/// Configuration for [`SliverController::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliverControllerConfig {
    /// Unified scroll axis (`Vertical` default or `Horizontal`).
    pub axis: Axis,
    /// Inline layout direction (`Ltr` default or `Rtl`).
    pub direction: InlineDirection,
    /// Main-axis gap inserted between consecutive slivers in logical pixels.
    pub sliver_gap: f32,
    /// Leading content padding before sliver `0` in logical pixels.
    pub padding_start: f32,
    /// Trailing content padding after the final sliver in logical pixels.
    pub padding_end: f32,
    /// Default sticky header collision/stacking mode (`Push` default).
    pub sticky_mode: StickyMode,
    /// Symmetric overscan margin before and after the viewport in logical pixels (default `240.0`).
    pub overscan_px: f32,
    /// Preserves visible scroll anchor via MVCP when slivers above the viewport resize (default `true`).
    pub mvcp_enabled: bool,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    pub row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows.
    pub scroll_edge: ScrollEdge,
}

impl Default for SliverControllerConfig {
    fn default() -> Self {
        Self {
            axis: Axis::Vertical,
            direction: InlineDirection::Ltr,
            sliver_gap: 0.0,
            padding_start: 0.0,
            padding_end: 0.0,
            sticky_mode: StickyMode::Push,
            overscan_px: 240.0,
            mvcp_enabled: true,
            row_content: RowContent::default(),
            scroll_edge: ScrollEdge::default(),
        }
    }
}

type ItemRenderer = Callback<usize, AnyView>;

/// `Copy` reactive controller handle driving a [`super::SliverScrollView`].
#[derive(Clone, Copy)]
pub struct SliverController {
    engine: StoredValue<SliverEngine>,
    signals: SliverSignals,
}

impl crate::view::PrepareRectEngine<SliverSignals> for SliverEngine {
    #[inline]
    fn prepare_rect(&mut self, signals: SliverSignals, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
        self.on_prepare_rect(signals, x, y, width, height, now_ms);
    }
}

impl SliverController {
    /// Creates a [`SliverController`] from `config`.
    pub fn new(config: SliverControllerConfig) -> Self {
        let persisted_scroll = Signal::new(0.0f64);
        let restored = persisted_scroll.peek();
        let mut eng = SliverEngine::new(config);
        if restored.is_finite() && restored > 0.0 {
            eng.scroll_px16 = Px16Sum::from_f64(restored);
        }
        let signals = SliverSignals {
            scroll_offset: LocalSignal::new(if restored.is_finite() && restored > 0.0 {
                restored
            } else {
                0.0
            }),
            total_extent: LocalSignal::new(eng.coordinator.total_extent().to_f64()),
            placed: config.scroll_edge.holds().then(|| LocalSignal::new(PlacedSpan::default())),
            viewport_main: LocalSignal::new(0.0),
            viewport_cross: LocalSignal::new(0.0),
            sliver_count: LocalSignal::new(0),
            visible_sliver_range: LocalSignal::new(0..0),
            scroll_cmd: LocalSignal::new(if restored.is_finite() && restored > 0.0 {
                let target = restored as f32;
                let (req_x, req_y) = match config.axis {
                    Axis::Vertical => (None, Some(target)),
                    Axis::Horizontal => {
                        let signed_x = if config.direction == InlineDirection::Rtl { -target } else { target };
                        (Some(signed_x), None)
                    }
                };
                eng.req_seq = 1;
                ScrollCommand { req_x, req_y, seq: 1 }
            } else {
                ScrollCommand::default()
            }),
            box_keys: LocalSignal::new(Vec::with_capacity(16)),
            item_slots: LocalSignal::new(Vec::with_capacity(128)),
            sticky_placements: LocalSignal::new(Vec::with_capacity(8)),
            persisted_scroll,
        };
        let axis = config.axis;
        let ctrl = Self { engine: StoredValue::new(eng), signals };
        let kept = (restored.is_finite() && restored > 0.0)
            .then_some(if axis == Axis::Horizontal { (restored, 0.0) } else { (0.0, restored) });
        ScrollMemory::bind(persisted_scroll.persistent_key(), kept, SliverPlace { list: ctrl, axis });
        ctrl
    }

    /// Whether one of its lists has no item, for example because its items still load.
    pub(crate) fn has_empty_list(self) -> bool {
        self.engine.try_with(|eng| eng.coordinator.has_empty_list()).unwrap_or(false)
    }

    /// Shorthand creating a controller along `axis` with default settings.
    pub fn with_axis(axis: Axis) -> Self {
        Self::new(SliverControllerConfig {
            axis,
            ..SliverControllerConfig::default()
        })
    }

    /// Current logical scroll offset along the primary axis in pixels.
    #[inline]
    pub fn scroll_offset(self) -> ReadSignal<f64> {
        self.signals.scroll_offset.read_only()
    }

    /// Total unified scroll extent across all slivers in pixels.
    #[inline]
    pub fn total_extent(self) -> ReadSignal<f64> {
        self.signals.total_extent.read_only()
    }

    /// Measured (or overridden) main-axis viewport length in pixels.
    #[inline]
    pub fn viewport_main(self) -> ReadSignal<f32> {
        self.signals.viewport_main.read_only()
    }

    /// Measured (or overridden) cross-axis viewport length in pixels.
    #[inline]
    pub fn viewport_cross(self) -> ReadSignal<f32> {
        self.signals.viewport_cross.read_only()
    }

    /// Total number of mounted slivers in the timeline.
    #[inline]
    pub fn sliver_count(self) -> ReadSignal<usize> {
        self.signals.sliver_count.read_only()
    }

    /// Index range of slivers currently intersecting the overscanned viewport.
    #[inline]
    pub fn visible_sliver_range(self) -> ReadSignal<Range<usize>> {
        self.signals.visible_sliver_range.read_only()
    }

    /// Currently active pinned sticky header placements.
    #[inline]
    pub fn sticky_headers(self) -> ReadSignal<Vec<SliverStickyPlacement>> {
        self.signals.sticky_placements.read_only()
    }

    fn scroll_to_target(
        self,
        resolve: impl FnOnce(&SliverCoordinator, Px16, Px16Sum) -> Option<Px16Sum>,
    ) {
        self.engine.with_mut(|eng| {
            eng.coordinator.flush_dirty_slivers();
            let Some(target) = resolve(&eng.coordinator, eng.viewport_main_px16, eng.scroll_px16)
            else {
                return;
            };
            eng.jump_to_scroll(self.signals, target);
        });
    }

    /// Programmatically scrolls `sliver_index` into view according to `align`.
    pub fn scroll_to_sliver(self, sliver_index: usize, align: ScrollAlign) {
        self.scroll_to_target(|c, vp, scroll| c.scroll_to_sliver(sliver_index, align, vp, scroll));
    }

    /// Resolves `key` to its sliver index and calls [`Self::scroll_to_sliver`].
    pub fn scroll_to_sliver_by_key(self, key: ItemKey, align: ScrollAlign) -> bool {
        let idx = self.engine.with(|eng| eng.sliver_index_by_key(key));
        if let Some(i) = idx {
            self.scroll_to_sliver(i, align);
            true
        } else {
            false
        }
    }

    /// Programmatically scrolls `item_index` inside `sliver_index` into view according to `align`.
    pub fn scroll_to_sliver_item(self, sliver_index: usize, item_index: usize, align: ScrollAlign) {
        self.scroll_to_target(|c, vp, scroll| {
            c.scroll_to_sliver_item(sliver_index, item_index, align, vp, scroll)
        });
    }

    /// Programmatically jumps to logical scroll offset `px`, clamped to `0..=max_scroll`.
    pub fn scroll_to_offset(self, px: f64) {
        let clamped = sanitize_nonneg_f64(px);
        self.scroll_to_target(|c, vp, _| {
            let max = c.total_extent().saturating_sub_px16(vp);
            Some(Px16Sum::from_f64(clamped).min(max))
        });
    }

    /// Updates a `Box` sliver's extent in logical pixels with MVCP anchor preservation.
    pub fn set_box_extent(self, sliver_index: usize, extent_px: f32) -> bool {
        if !extent_px.is_finite() || extent_px <= 0.0 {
            return false;
        }
        self.engine
            .with_mut(|eng| eng.set_box_extent(self.signals, sliver_index, extent_px))
    }

    /// Snapshot of currently active [`ActiveSliver`] sections intersecting the overscanned viewport.
    pub fn visible_slivers(self) -> Vec<ActiveSliver> {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.buffers.active_slivers.clone())
    }

    /// Snapshot of currently visible [`SliverPlacedItem`] child placements across all active slivers.
    pub fn visible_items(self) -> Vec<SliverPlacedItem> {
        self.flush_pending_measurements();
        self.engine.with(|eng| eng.buffers.items.clone())
    }

    /// Global main-axis start offset of `sliver_index` in logical pixels.
    pub fn sliver_offset(self, sliver_index: usize) -> f64 {
        self.engine.with_mut(|eng| {
            eng.coordinator.flush_dirty_slivers();
            eng.coordinator.sliver_offset(sliver_index).to_f64()
        })
    }

    /// Main-axis extent of `sliver_index` in logical pixels.
    pub fn sliver_extent(self, sliver_index: usize) -> f64 {
        self.engine.with_mut(|eng| {
            eng.coordinator.flush_dirty_slivers();
            eng.coordinator.sliver_extent(sliver_index).to_f64()
        })
    }

    /// Current monotonic `Scroll::requested_scroll_seq` value.
    pub fn requested_scroll_seq(self) -> u32 {
        untrack(|| self.signals.scroll_cmd.get().seq)
    }

    /// Sets the active [`UserScrollState`]; returning to `Idle` clears speculative prepare overscan.
    pub fn set_user_scroll_state(self, state: UserScrollState) {
        self.engine.with_mut(|eng| {
            eng.user_state = state;
            if state == UserScrollState::Idle
                && (eng.prepared_window.clear() | core::mem::take(&mut eng.scrolling))
                && eng.viewport_main_px16.raw() > 0
            {
                eng.sync(self.signals, false, false);
            }
        });
    }

    /// Advances idle TTL expiration for speculative `ScrollEvent::Prepare` windows.
    pub fn tick(self, now_ms: u64) {
        self.engine.with_mut(|eng| eng.tick(self.signals, now_ms));
    }

    /// Returns the active [`UserScrollState`].
    pub fn user_scroll_state(self) -> UserScrollState {
        self.engine.try_with(|eng| eng.user_state).unwrap_or(UserScrollState::Idle)
    }

    /// Whether people scroll right now, with a finger or without.
    pub(crate) fn is_scrolling(self) -> bool {
        self.engine.try_with(|eng| eng.scrolling || eng.user_state != UserScrollState::Idle).unwrap_or(false)
    }

    pub(crate) fn config(self) -> SliverControllerConfig {
        self.engine.with(|eng| eng.config)
    }

    pub(crate) fn signals(self) -> SliverSignals {
        self.signals
    }

    pub(crate) fn install_slivers(self, slivers: Vec<Sliver>) {
        self.engine.with_mut(|eng| {
            let axis = eng.config.axis;
            let direction = eng.config.direction;
            let cross = eng.viewport_cross_px16;
            let coord_cfg = eng.coordinator.config();
            eng.coordinator = SliverCoordinator::new(coord_cfg);
            eng.specs.clear();
            eng.prepared_window.clear();
            for s in slivers {
                let (key, kind, section_cnt, render) = s.into_kind_and_meta(axis, direction, cross);
                let idx = eng.coordinator.push_sliver(key, kind);
                if section_cnt.is_some() {
                    eng.coordinator.set_sticky_section_span(idx, section_cnt);
                }
                eng.specs.push(render);
            }
            // The view is another one now, and starts at 0.
            let is_somewhere = eng.scroll_px16.raw() > 0 || eng.req_seq != 0;
            let is_shown_again = is_somewhere && eng.viewport_main_px16.raw() > 0;
            eng.sync(self.signals, is_shown_again, false);
        });
    }

    pub(crate) fn on_viewport_layout(self, width: f32, height: f32, now_ms: u64) {
        self.engine
            .with_mut(|eng| eng.on_viewport_layout(self.signals, width, height, now_ms));
    }

    pub(crate) fn on_host_scroll(self, offset_px: f64, now_ms: u64) {
        self.engine
            .with_mut(|eng| eng.on_host_scroll(self.signals, offset_px, now_ms));
    }

    /// Expands speculative overscan for `ScrollEvent::Prepare` without mutating scroll offset.
    pub fn on_prepare_rect(self, x: f32, y: f32, width: f32, height: f32, now_ms: u64) {
        crate::view::dispatch_prepare_rect(self.engine, self.signals, [x, y, width, height], now_ms);
    }

    pub(crate) fn set_post_dispatch_hook(self, id: Option<PostDispatchHookId>) {
        let _ = self.engine.try_write(|eng| {
            eng.post_dispatch_hook = id;
        });
    }

    pub(crate) fn flush_pending_measurements(self) {
        self.engine.with_mut(|eng| {
            if !eng.pending_measurement {
                return;
            }
            eng.pending_measurement = false;
            eng.coordinator.flush_dirty_slivers();
            let snap = eng.pending_mvcp_snap.take().flatten();
            let emit = eng.restore_mvcp(snap);
            eng.sync(self.signals, emit, true);
        });
    }

    /// Total number of `sync` passes executed by this sliver controller.
    #[inline]
    pub fn sync_count(self) -> u64 {
        self.engine.with(|eng| eng.sync_count)
    }

    pub(crate) fn on_box_layout(
        self,
        sliver_key: ItemKey,
        width: f32,
        height: f32,
        schedule_post_dispatch: impl FnOnce(PostDispatchHookId) -> bool,
    ) {
        self.engine.with_mut(|eng| {
            let measured = match eng.config.axis {
                Axis::Vertical => height,
                Axis::Horizontal => width,
            };
            if !measured.is_finite() || measured <= 0.0 {
                return;
            }
            let Some(idx) = eng.sliver_index_by_key(sliver_key) else {
                return;
            };
            let is_fixed = match eng.specs.get(idx) {
                Some(
                    SliverRenderSpec::Box { fixed_extent, .. }
                    | SliverRenderSpec::StickyHeader { fixed_extent, .. },
                ) => *fixed_extent,
                _ => true,
            };
            if is_fixed {
                return;
            }
            let m_px16 = Px16::from_f32_item(measured);
            let cur_px16 = eng.coordinator.sliver_extent(idx).saturating_to_px16();
            if m_px16.abs_diff(cur_px16).raw() <= Px16::HYSTERESIS.raw() {
                return;
            }
            let first_snap = if eng.pending_mvcp_snap.is_none() {
                Some(eng.capture_mvcp_if_eligible())
            } else {
                None
            };
            let updated = match eng.coordinator.sliver(idx) {
                Some(SliverKind::Box { .. }) => eng.coordinator.set_box_extent(idx, m_px16),
                Some(SliverKind::StickyHeader { .. }) => {
                    eng.coordinator.set_sticky_extent(idx, m_px16)
                }
                _ => false,
            };
            if !updated {
                return;
            }
            if let Some(snap) = first_snap {
                eng.pending_mvcp_snap = Some(snap);
            }
            if let Some(hook_id) = eng.post_dispatch_hook
                && schedule_post_dispatch(hook_id)
            {
                eng.pending_measurement = true;
                return;
            }
            let snap = eng.pending_mvcp_snap.take().flatten();
            let emit = eng.restore_mvcp(snap);
            eng.sync(self.signals, emit, true);
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn on_item_layout(
        self,
        sliver_index: usize,
        item_index: usize,
        item_key: ItemKey,
        item_type: ItemType,
        width: f32,
        height: f32,
        schedule_post_dispatch: impl FnOnce(PostDispatchHookId) -> bool,
    ) {
        self.engine.with_mut(|eng| {
            let measured = match eng.config.axis {
                Axis::Vertical => height,
                Axis::Horizontal => width,
            };
            if !measured.is_finite() || measured <= 0.0 {
                return;
            }
            if let Some(SliverRenderSpec::Items {
                fixed_item_size: Some(_),
                ..
            }) = eng.specs.get(sliver_index)
            {
                return;
            }
            let first_snap = if eng.pending_mvcp_snap.is_none() {
                Some(eng.capture_mvcp_if_eligible())
            } else {
                None
            };
            let outcome = eng.coordinator.record_item_measurement_deferred(
                sliver_index,
                item_index,
                item_key,
                item_type,
                Px16::from_f32_item(measured),
                ItemLoadState::Ready,
            );
            if !outcome.changed {
                return;
            }
            if let Some(snap) = first_snap {
                eng.pending_mvcp_snap = Some(snap);
            }
            if let Some(hook_id) = eng.post_dispatch_hook
                && schedule_post_dispatch(hook_id)
            {
                eng.pending_measurement = true;
                return;
            }
            eng.coordinator.flush_dirty_slivers();
            let snap = eng.pending_mvcp_snap.take().flatten();
            let emit = eng.restore_mvcp(snap);
            eng.sync(self.signals, emit, true);
        });
    }

    pub(crate) fn is_sticky_fixed_extent(self, sliver_key: ItemKey) -> bool {
        self.engine.with(|eng| {
            let Some(idx) = eng.sliver_index_by_key(sliver_key) else {
                return false;
            };
            matches!(
                eng.specs.get(idx),
                Some(SliverRenderSpec::StickyHeader {
                    fixed_extent: true,
                    ..
                })
            )
        })
    }

    pub(crate) fn initial_box_info(self, sliver_key: ItemKey) -> (f32, Option<f32>, bool, bool) {
        self.engine.with(|eng| {
            let active = eng
                .buffers
                .active_slivers
                .iter()
                .find(|a| a.sliver_key == sliver_key)
                .copied();
            let idx = active
                .map(|a| a.sliver_index)
                .or_else(|| eng.sliver_index_by_key(sliver_key));
            let (fixed, auto_measure) = match idx.and_then(|i| eng.specs.get(i)) {
                Some(
                    SliverRenderSpec::Box { fixed_extent, .. }
                    | SliverRenderSpec::StickyHeader { fixed_extent, .. },
                ) => {
                    let ext = idx.map(|i| eng.coordinator.sliver_extent(i).to_f32());
                    (if *fixed_extent { ext } else { None }, !*fixed_extent)
                }
                _ => (None, false),
            };
            let off = active.map_or(0.0, |a| {
                eng.visual_offset(
                    a.global_offset_px16,
                    a.extent_px16.saturating_to_px16(),
                    eng.last_slice.total_extent_px16,
                )
            });
            let pinned = eng
                .buffers
                .sticky_headers
                .iter()
                .any(|s| s.sliver_key == sliver_key && s.is_pinned);
            (off, fixed, pinned, auto_measure)
        })
    }

    pub(crate) fn render_box_view(self, sliver_key: ItemKey) -> AnyView {
        let cb = self.engine.with(|eng| {
            let idx = eng.sliver_index_by_key(sliver_key)?;
            match eng.specs.get(idx)? {
                SliverRenderSpec::Box { render, .. }
                | SliverRenderSpec::StickyHeader { render, .. } => Some(*render),
                SliverRenderSpec::Items { .. } => None,
            }
        });
        match cb {
            Some(f) => f.render(()),
            None => Node::new().into_any_view(),
        }
    }

    pub(crate) fn render_sticky_overlay_view(self, placement: SliverStickyPlacement) -> AnyView {
        let spec = self.engine.with(|eng| {
            let idx = eng.sliver_index_by_key(placement.sliver_key)?;
            match eng.specs.get(idx)? {
                SliverRenderSpec::StickyHeader {
                    render,
                    render_pinned,
                    ..
                } => Some((*render, *render_pinned)),
                _ => None,
            }
        });
        match spec {
            Some((_, Some(pinned_cb))) => pinned_cb.render(placement),
            Some((render_cb, None)) => render_cb.render(()),
            None => Node::new().into_any_view(),
        }
    }

    pub(crate) fn initial_item(self, slot_id: SlotId) -> SliverItemSignals {
        self.engine.with(|eng| eng.initial_item(slot_id))
    }

    pub(crate) fn show_item(self, slot: SliverItemSignals, key: SliverItemKey, waits: bool) {
        self.engine.with(|eng| eng.show_item(slot, key, waits));
    }

    pub(crate) fn render_item_view(self, sliver_index: usize, item_index: usize) -> AnyView {
        self.render_item_with(sliver_index, item_index, |render_item, _| render_item)
    }

    pub(crate) fn render_placeholder_view(self, sliver_index: usize, item_index: usize) -> AnyView {
        self.render_item_with(sliver_index, item_index, |_, render_placeholder| render_placeholder)
    }

    pub(crate) fn has_placeholder(self, key: SliverItemKey) -> bool {
        self.engine.with(|eng| {
            let spec = eng.sliver_index_by_key(key.sliver_key).and_then(|i| eng.specs.get(i));
            matches!(spec, Some(SliverRenderSpec::Items { render_placeholder: Some(_), .. }))
        })
    }

    fn render_item_with(
        self,
        sliver_index: usize,
        item_index: usize,
        pick: impl Fn(Option<ItemRenderer>, Option<ItemRenderer>) -> Option<ItemRenderer>,
    ) -> AnyView {
        let render = self.engine.with(|eng| match eng.specs.get(sliver_index) {
            Some(SliverRenderSpec::Items { render_item, render_placeholder, .. }) => {
                pick(*render_item, *render_placeholder)
            }
            _ => None,
        });
        match render {
            Some(render) => render.render(item_index),
            None => Node::new().into_any_view(),
        }
    }

    pub(crate) fn register_box(self, key: ItemKey, sigs: BoxSliverSignals) {
        self.engine.with_mut(|eng| {
            if let Some(existing) = eng.mounted_boxes.iter_mut().find(|(k, _)| *k == key) {
                existing.1 = sigs;
            } else {
                eng.mounted_boxes.push((key, sigs));
            }
        });
    }

    pub(crate) fn unregister_box(self, key: ItemKey) {
        let _ = self.engine.try_write(|eng| {
            if let Some(pos) = eng.mounted_boxes.iter().position(|(k, _)| *k == key) {
                eng.mounted_boxes.swap_remove(pos);
            }
        });
    }

    pub(crate) fn register_item(self, slot: SliverItemSignals) {
        self.engine.with_mut(|eng| eng.items.mounted(slot.slot_id, slot));
    }

    pub(crate) fn unregister_item(self, slot_id: SlotId) {
        let _ = self.engine.try_write(|eng| eng.items.unmounted(slot_id));
    }
}
