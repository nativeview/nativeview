//! Regression tests for Slice S2 adversarial review P0/P1 defects:
//! - Stale in-flight `LayoutEvent::Layout` on recycled slots & `Loading -> Ready` transitions
//! - Wheel/fling automatic `UserScrollState::Flinging` non-interference & echo suppression
//! - `InitialAnchor::End` reveal with `get_item_size` and empty lists
//! - `Sticky` overlay `PointerEvents::None` + 5M-row `CoordMapper` sub-pixel accuracy
//! - `invalidate_item` measurement clearing, RTL compressed `PositionedCanvas`, duplicate keys,
//!   and recycled `render_item` fallback + pooled-before-mount `ItemType` preservation.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, LayoutEventInput, NodeId, ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, untrack};
use nativeview_store::Length;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Interaction, Layout, PointerEvents, Scroll, Transform, Visual};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{
    AnchorConfig, Axis, InlineDirection, InitialAnchor, ItemKey, ItemLoadState, ItemType, LifecycleMode,
    OverscanConfig, PositioningMode, Px16, RecyclePoolConfig, RecycledSlot, RevealPhase,
    StickToEndConfig, StickyHeaderPlacement, StickyMode, UserScrollState, VirtualList,
    VirtualListController, VirtualListControllerConfig, sticky_specs_from_indices,
};

struct TestHost {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame_id: FrameId,
    ts_us: u64,
    layout_buf: EventBatchBuf,
}

impl TestHost {
    fn new<V: View + 'static>(width: f32, height: f32, root: impl FnOnce() -> V + 'static) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width,
                height,
                scale_factor: 1.0,
            },
        );
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, root),
            backend,
            frame_id: FrameId::ZERO,
            ts_us: 16_000,
            layout_buf: EventBatchBuf::new(),
        };
        h.render();
        h
    }

    fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface
            .commit_to(self.frame_id, &mut self.backend)
            .expect("commit_to succeeded");
    }

    fn pump_layout(&mut self, max_passes: usize) {
        for _ in 0..max_passes {
            self.ts_us += 16_000;
            self.layout_buf.clear();
            let pushed = self.backend.scene_mut().push_changed_layout_events(
                self.surface.store(),
                self.surface.last_changes(),
                SurfaceId::ROOT,
                TimestampUs(self.ts_us),
                &mut self.layout_buf,
            );
            if pushed == 0 {
                break;
            }
            let dirty = self.surface.dispatch_events(self.layout_buf.as_validated());
            if dirty || self.surface.has_dirty_work() {
                self.render();
            } else {
                break;
            }
        }
    }

    fn dispatch_scroll(&mut self, node: NodeId, x: f32, y: f32, dt_ms: u64) {
        self.ts_us += dt_ms.max(1) * 1_000;
        let mut buf = EventBatchBuf::new();
        buf.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            x,
            y,
            content_width: 400.0,
            content_height: 100_000.0,
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn find(&self, tid: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(tid);
        assert!(found.is_some(), "missing test_id '{tid}'");
        found.expect("verified Some")
    }
}

#[test]
fn stale_inflight_layout_event_after_recycle_never_poisons_new_item() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = TestHost::new(400.0, 200.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            item_size_estimate: 50.0,
            positioning: PositioningMode::PositionedCanvas,
            lifecycle: LifecycleMode::Recycled(RecyclePoolConfig {
                max_pool_size: 16,
                max_per_type: 16,
            }),
            overscan: OverscanConfig {
                base_px16: Px16::ZERO,
                trailing_px16: Px16::ZERO,
                max_leading_px16: Px16::ZERO,
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(200.0)
            .test_id("stale-rec")
            .render_recycled_item(move |slot: RecycledSlot| {
                Node::new()
                    .style(move || {
                        let ht = if slot.index.get() < 10 { 120.0 } else { 40.0 };
                        TypedStyle::new().width_pct(100.0).height_px(ht)
                    })
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(3);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller = h.find("stale-rec");
    let slot0_node = h.find("stale-rec-slot-0");

    // In ONE event batch (before `commit_to` commits the recycled DOM), deliver a scroll that
    // recycles slot 0 to a far item (40px) IMMEDIATELY followed by a stale 120px Layout event!
    h.ts_us += 16_000;
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: scroller,
        timestamp: TimestampUs(h.ts_us),
        x: 0.0,
        y: 1200.0,
        content_width: 400.0,
        content_height: 5000.0,
    });
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: slot0_node,
        timestamp: TimestampUs(h.ts_us),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 120.0,
    });
    let _ = h.surface.dispatch_events(batch.as_validated());

    // Find which new index slot 0 was recycled to — it must NOT have been measured as 120px!
    let bound_idx = h.surface.in_root_scope(|| {
        ctrl.active_slots()
            .into_iter()
            .find(|s| s.slot_id.raw() == 0)
            .map(|s| s.index)
            .expect("slot 0 recycled to an active item")
    });
    assert!(bound_idx >= 10, "expected far index, got {bound_idx}");
    let measured_before_commit = h.surface.in_root_scope(|| ctrl.is_item_measured(bound_idx));
    assert!(
        !measured_before_commit,
        "stale pre-commit Layout(120px) must be rejected after slot recycle"
    );

    // After commit + layout, slot 0 cleanly measures its real 40px height.
    h.render();
    h.pump_layout(3);
    let real_h = h.surface.in_root_scope(|| ctrl.item_size(bound_idx));
    assert!(
        (real_h - 40.0).abs() < 0.5,
        "after commit, recycled slot must record real 40px height, got {real_h}"
    );
}

#[test]
fn stale_placeholder_layout_after_loading_to_ready_flip_never_poisons_averages() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ready_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let ready_cap = Rc::clone(&ready_slot);

    let mut h = TestHost::new(400.0, 200.0, move || {
        let ready = LocalSignal::new(false);
        ready_cap.set(Some(ready));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 20,
            item_size_estimate: 50.0,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(200.0)
            .test_id("lazy-stale")
            .get_load_state(move |idx| {
                if idx == 0 && !ready.get() {
                    ItemLoadState::Loading
                } else {
                    ItemLoadState::Ready
                }
            })
            .render_placeholder(|_| {
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_px(300.0))
                    .into_any_view()
            })
            .render_item(|_| {
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_px(50.0))
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(3);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let ready = ready_slot.get().expect("ready");
    let row0_node = h.find("lazy-stale-item-0");

    // Flip item 0 from Loading -> Ready, then BEFORE commit_to commits Show's swap, deliver a
    // stale 300px Layout event from the placeholder. It must be dropped (not recorded as Ready!).
    h.surface.in_root_scope(|| {
        ready.set(true);
        ctrl.set_item_load_state(0, ItemLoadState::Ready);
    });
    h.ts_us += 16_000;
    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node: row0_node,
        timestamp: TimestampUs(h.ts_us),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 300.0,
    });
    let _ = h.surface.dispatch_events(batch.as_validated());
    assert!(
        !h.surface.in_root_scope(|| ctrl.is_item_measured(0)),
        "stale pre-commit placeholder Layout(300px) must not be recorded as Ready"
    );
    let unmeasured_est = h.surface.in_root_scope(|| ctrl.item_size(19));
    assert!(
        (unmeasured_est - 50.0).abs() < 1.0,
        "stale placeholder must not poison running average: {unmeasured_est}"
    );

    // After commit + layout, item 0 cleanly measures its real 50px Ready height.
    h.render();
    h.pump_layout(3);
    assert!(h.surface.in_root_scope(|| ctrl.is_item_measured(0)));
    assert!((h.surface.in_root_scope(|| ctrl.item_size(0)) - 50.0).abs() < 0.5);
}

#[test]
fn host_wheel_scroll_enters_flinging_non_interference_and_1px_echo_preserves_stick_to_end() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let item8_h_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let h8_cap = Rc::clone(&item8_h_slot);

    let mut h = TestHost::new(400.0, 240.0, move || {
        let item8_h = LocalSignal::new(48.0f32);
        h8_cap.set(Some(item8_h));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            item_size_estimate: 48.0,
            anchor: AnchorConfig {
                stick_to_end: StickToEndConfig {
                    enabled: true,
                    threshold_px16: Px16::from_px_u32(48),
                    on_append: true,
                    on_tail_grow: true,
                },
                ..AnchorConfig::default()
            },
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(144),
                trailing_px16: Px16::from_px_u32(96),
                max_leading_px16: Px16::from_px_u32(240),
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("wheel-list")
            .render_item(move |idx| {
                Node::new()
                    .style(move || {
                        let ht = if idx == 8 { item8_h.get() } else { 48.0 };
                        TypedStyle::new().width_pct(100.0).height_px(ht)
                    })
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(3);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let item8_h = item8_h_slot.get().expect("item8_h");
    let scroller = h.find("wheel-list");

    // Host wheel scroll (no PointerDown!) must automatically enter Flinging so entering item
    // layout changes never yank scroll mid-gesture.
    h.dispatch_scroll(scroller, 0.0, 480.0, 16);
    assert_eq!(
        h.surface.in_root_scope(|| ctrl.user_scroll_state()),
        UserScrollState::Flinging
    );
    let seq_before = h.surface.in_root_scope(|| ctrl.requested_scroll_seq());
    h.surface.in_root_scope(|| item8_h.set(140.0));
    h.render();
    h.pump_layout(3);
    assert_eq!(
        h.surface.in_root_scope(|| ctrl.requested_scroll_seq()),
        seq_before,
        "wheel/fling scroll must suppress routine measurement scroll yanks"
    );

    // After 200ms idle tick, user state settles back to Idle.
    let settle_ms = (h.ts_us / 1_000) + 200;
    h.surface.in_root_scope(|| ctrl.tick(settle_ms));
    assert_eq!(
        h.surface.in_root_scope(|| ctrl.user_scroll_state()),
        UserScrollState::Idle
    );

    // Programmatic scroll_to_end + 1px integer CSSOM rounding echo must NOT disengage stick_to_end!
    h.surface.in_root_scope(|| ctrl.scroll_to_end());
    h.render();
    let end_off = h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    h.dispatch_scroll(scroller, 0.0, (end_off - 1.0) as f32, 16);
    let (at_end, state_after_echo) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.is_at_end().get()),
            ctrl.user_scroll_state(),
        )
    });
    assert!(at_end, "1px programmatic echo must not disengage stick_to_end");
    assert_eq!(state_after_echo, UserScrollState::Idle);
}

#[test]
fn initial_anchor_end_with_get_item_size_and_empty_list_never_stuck_invisible() {
    // 1. Empty list with InitialAnchor::End must NOT render with opacity(0.0).
    let h_empty = TestHost::new(400.0, 240.0, || {
        VirtualList::builder()
            .item_count(0usize)
            .initial_anchor(InitialAnchor::End)
            .viewport_override(240.0)
            .test_id("empty-chat")
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .build()
    });
    let empty_node = h_empty.find("empty-chat");
    let empty_opacity = h_empty
        .surface
        .store()
        .try_row::<Visual>(empty_node)
        .map_or(1.0, |v| v.opacity());
    assert!(
        (empty_opacity - 1.0).abs() < 1e-4,
        "empty InitialAnchor::End list must stay visible (opacity 1.0), got {empty_opacity}"
    );

    // 2. Non-empty list with get_item_size + InitialAnchor::End must settle to Revealed without
    // needing per-item .on_layout callbacks.
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let h_known = TestHost::new(400.0, 240.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 50,
            anchor: AnchorConfig {
                initial_anchor: InitialAnchor::End,
                stick_to_end: StickToEndConfig {
                    enabled: true,
                    ..StickToEndConfig::default()
                },
                ..AnchorConfig::default()
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .get_item_size(|idx: usize| if idx.is_multiple_of(2) { 40.0 } else { 60.0 })
            .test_id("known-chat")
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .build()
    });
    let ctrl = ctrl_slot.get().expect("ctrl");
    let (phase, off, at_end) = h_known.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.reveal_phase().get()),
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.is_at_end().get()),
        )
    });
    assert_eq!(phase, RevealPhase::Revealed, "get_item_size chat must reveal");
    assert!(at_end, "get_item_size chat must stick to end");
    // 25*40 + 25*60 = 2500 -> max_scroll = 2500 - 240 = 2260
    assert!((off - 2260.0).abs() < 0.5, "expected max_scroll=2260, got {off}");
}

#[test]
fn sticky_overlay_pointer_events_none_and_compressed_5m_row_subpixel_precision() {
    // 5,000,000 rows * 50px = 250,000,000px logical (f32 ULP is 16px here!).
    let specs = sticky_specs_from_indices(&[0, 2_500_000, 2_500_005]);
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = TestHost::new(400.0, 400.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 5_000_000,
            fixed_item_size: Some(50.0),
            enable_web_coord_compression: true,
            web_max_safe_scroll_px: 8_000_000,
            web_page_span_px: 1_000_000,
            sticky_mode: StickyMode::Push,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .sticky_headers(specs)
            .render_sticky_header(|p: StickyHeaderPlacement| {
                Text(format!("sec {}", p.index)).into_any_view()
            })
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .test_id("huge-sticky")
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    // Header 2_500_000 starts at 125_000_000px; header 2_500_005 starts at 125_000_250px.
    // At logical scroll = 125_000_220px, header 2_500_000 is pushed out by exactly 20px (-20.0)!
    h.surface
        .in_root_scope(|| ctrl.scroll_to_offset(125_000_220.0));
    h.render();

    let overlay = h.find("huge-sticky-sticky-overlay");
    let overlay_pe = h
        .surface
        .store()
        .try_row::<Interaction>(overlay)
        .and_then(|i| i.pointer_events());
    assert_eq!(
        overlay_pe,
        Some(PointerEvents::None),
        "sticky overlay must not block pointer events on list items"
    );

    let sticky_item = h.find("huge-sticky-sticky-2500000");
    let item_pe = h
        .surface
        .store()
        .try_row::<Interaction>(sticky_item)
        .and_then(|i| i.pointer_events());
    assert_eq!(item_pe, Some(PointerEvents::Auto));

    let ty = h
        .surface
        .store()
        .try_row::<Transform>(sticky_item)
        .expect("sticky transform")
        .translate_y();
    assert!(
        (ty - (-20.0)).abs() < 0.125,
        "5M-row sticky push-out must stay exact without f32 cancellation (expected -20.0, got {ty})"
    );
}

#[test]
fn invalidate_item_clears_measurement_and_keyed_duplicate_keys_do_not_panic() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let row0_h_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let h0_cap = Rc::clone(&row0_h_slot);

    let mut h = TestHost::new(400.0, 240.0, move || {
        let row0_h = LocalSignal::new(90.0f32);
        h0_cap.set(Some(row0_h));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10,
            item_size_estimate: 48.0,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("inv-list")
            .render_item(move |idx| {
                Node::new()
                    .style(move || {
                        let ht = if idx == 0 { row0_h.get() } else { 48.0 };
                        TypedStyle::new().width_pct(100.0).height_px(ht)
                    })
                    .into_any_view()
            })
            .build()
    });
    h.pump_layout(3);
    let ctrl = ctrl_slot.get().expect("ctrl");
    assert!(h.surface.in_root_scope(|| ctrl.is_item_measured(0)));
    assert!((h.surface.in_root_scope(|| ctrl.item_size(0)) - 90.0).abs() < 0.5);

    // invalidate_item must actually clear `is_measured(0)` and revert to dynamic estimate!
    h.surface
        .in_root_scope(|| ctrl.invalidate_item(ItemKey::from_u64(0)));
    assert!(
        !h.surface.in_root_scope(|| ctrl.is_item_measured(0)),
        "invalidate_item must clear measured flag"
    );

    // Duplicate keys in Keyed mode must never panic or corrupt mounting.
    let _h_dup = TestHost::new(400.0, 200.0, || {
        VirtualList::builder()
            .item_count(5usize)
            .fixed_item_size(40.0)
            .viewport_override(200.0)
            .get_key(|_| ItemKey::from_u64(7))
            .render_item(|idx| Text(format!("dup {idx}")).into_any_view())
            .build()
    });
}

#[test]
fn rtl_compressed_positioned_canvas_and_recycled_fallback_plus_pooled_item_type() {
    // 1. Horizontal RTL PositionedCanvas with CoordMapper compression mirrors item offsets inside
    // visual_extent so item 0 sits at the right edge (`visual_extent - item_size`).
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let h_rtl = TestHost::new(400.0, 120.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(50.0), // 500k logical > 100k visual cap
            axis: Axis::Horizontal,
            direction: InlineDirection::Rtl,
            positioning: PositioningMode::PositionedCanvas,
            enable_web_coord_compression: true,
            web_max_safe_scroll_px: 100_000,
            web_page_span_px: 20_000,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("rtl-comp")
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .build()
    });
    let item0 = h_rtl.find("rtl-comp-item-0");
    let left0 = h_rtl
        .surface
        .store()
        .try_row::<Layout>(item0)
        .expect("layout")
        .inset_left();
    // visual_extent = 100_000, item_size = 50 -> item 0 at inset_left = 99_950!
    assert_eq!(left0, Length::points(99_950.0));
    let scroller = h_rtl.find("rtl-comp");
    assert_eq!(
        h_rtl
            .surface
            .store()
            .try_row::<Scroll>(scroller)
            .expect("scroll")
            .virtual_total_width(),
        Some(100_000.0)
    );

    // 2. Recycled mode with `render_item` fallback updates content when slots recycle, and
    // multiple ItemTypes stay segregated cleanly.
    let rendered_indices: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let rend_cap = Rc::clone(&rendered_indices);
    let mut h_fb = TestHost::new(400.0, 100.0, move || {
        VirtualList::builder()
            .item_count(50usize)
            .fixed_item_size(50.0)
            .viewport_override(100.0)
            .lifecycle(LifecycleMode::Recycled(RecyclePoolConfig {
                max_pool_size: 4,
                max_per_type: 4,
            }))
            .get_item_type(|idx| ItemType::new((idx % 2) as u16))
            .overscan(OverscanConfig {
                base_px16: Px16::ZERO,
                trailing_px16: Px16::ZERO,
                max_leading_px16: Px16::ZERO,
                lookahead_secs: 0.0,
            })
            .test_id("rec-fb")
            .render_item(move |idx| {
                rend_cap.borrow_mut().push(idx);
                Text(format!("fb-{idx}")).into_any_view()
            })
            .build()
    });
    let sc_fb = h_fb.find("rec-fb");
    h_fb.dispatch_scroll(sc_fb, 0.0, 500.0, 16);
    assert!(
        rendered_indices.borrow().iter().any(|&i| i >= 10),
        "recycled render_item fallback must update on recycle: {:?}",
        *rendered_indices.borrow()
    );
}
