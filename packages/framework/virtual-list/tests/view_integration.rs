//! Headless integration tests for `nativeview-virtual-list` (`view` feature) over real
//! `ReactiveSurface` + `HeadlessBackend` (`TaffyStoreLayout`) and live `SurfaceRuntime` 2-pass
//! pre-publish relayout.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, NvLayoutRect, ScrollEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_accessibility::SetSemantics;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::{HeadlessBackend, HeadlessMutation};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, untrack};
use nv_runtime::{FrameTickHook, RuntimeBuilder, TickDemand};
use nativeview_store::{NodeStore, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, Direction as LayoutDirection, Layout, Scroll, ScrollAxes, Transform,
};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{
    AnchorConfig, AriaConfig, Axis, Direction, InitialAnchor, ItemKey, ItemLoadState,
    LifecycleMode, OverscanConfig, PositioningMode, PrefetchConfig, Px16, RecyclePoolConfig,
    RecycledSlot, RevealPhase, ScrollAlign, StickToEndConfig, StickyHeaderPlacement, StickyMode,
    UserScrollState, VirtualList, VirtualListController, VirtualListControllerConfig,
    sticky_specs_from_indices, use_recycling_state,
};

struct Harness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame_id: FrameId,
    ts_us: u64,
    layout_buf: EventBatchBuf,
}

impl Harness {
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

    /// Commits layout and delivers changed `LayoutEvent::Layout` rects back into `ReactiveSurface`,
    /// iterating up to `max_passes` until layout converges (simulating host layout feedback).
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
            let events = self.layout_buf.as_validated();
            let dirty = self.surface.dispatch_events(events);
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
            content_height: 10_000.0,
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn dispatch_key(&mut self, node: NodeId, key: &str) {
        self.ts_us += 16_000;
        let mut buf = EventBatchBuf::new();
        buf.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            key_code: 0,
            key,
            code: key,
            flags: EventFlags::default(),
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn find(&self, tid: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(tid);
        assert!(found.is_some(), "missing test_id '{tid}'");
        found.expect("test_id verified present")
    }

    fn maybe_find(&self, tid: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(tid)
    }

    fn scroll_row(&self, id: NodeId) -> nativeview_tables::tables::ScrollRef<'_> {
        self.surface
            .store()
            .try_row::<Scroll>(id)
            .expect("node has Scroll row")
    }
}

#[test]
fn auto_measured_viewport_and_variable_height_items_with_zero_upfront_heights() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_capture = Rc::clone(&ctrl_slot);

    let mut h = Harness::new(400.0, 300.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 50,
            item_size_estimate: 40.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(80),
                trailing_px16: Px16::from_px_u32(40),
                max_leading_px16: Px16::from_px_u32(200),
                lookahead_secs: 0.2,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_capture.set(Some(ctrl));

        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(300.0).flex_col())
            .child(
                VirtualList::builder()
                    .controller(ctrl)
                    .test_id("auto-list")
                    .render_item(move |idx| {
                        // Distinct natural content heights: 36, 64, 92, 120 px (NO fixed height on row wrapper!).
                        let natural_h = 36.0 + ((idx % 4) as f32) * 28.0;
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(natural_h))
                            .child(Text(format!("row {idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    h.pump_layout(4);

    let ctrl = ctrl_slot.get().expect("controller captured");
    let (vp_main, range, measured_0, measured_1, measured_2, measured_3) =
        h.surface.in_root_scope(|| {
            (
                untrack(|| ctrl.viewport_main().get()),
                untrack(|| ctrl.visible_range().get()),
                ctrl.item_size(0),
                ctrl.item_size(1),
                ctrl.item_size(2),
                ctrl.item_size(3),
            )
        });

    assert!(
        (vp_main - 300.0).abs() < 0.5,
        "viewport should auto-measure to 300px, got {vp_main}"
    );
    assert!(range.end >= 4, "expected >= 4 mounted items, got {range:?}");
    assert!((measured_0 - 36.0).abs() < 0.5, "row 0 height={measured_0}");
    assert!((measured_1 - 64.0).abs() < 0.5, "row 1 height={measured_1}");
    assert!((measured_2 - 92.0).abs() < 0.5, "row 2 height={measured_2}");
    assert!((measured_3 - 120.0).abs() < 0.5, "row 3 height={measured_3}");

    // Verify FlowSpacers row wrapper has NO fixed height constraint (`Auto`!).
    let row0_node = h.find("auto-list-item-0");
    let row0_layout = h
        .surface
        .store()
        .try_row::<Layout>(row0_node)
        .expect("row0 layout");
    assert!(
        row0_layout.height().is_auto(),
        "auto-measured FlowSpacers row wrapper must not force fixed height_px"
    );

    // Verify Scroll virtual hints match exact converged totals.
    let scroller = h.find("auto-list");
    let sr = h.scroll_row(scroller);
    assert_eq!(sr.virtual_top_spacer(), Some(0.0));
    let total_expected = h.surface.in_root_scope(|| untrack(|| ctrl.total_extent().get()));
    let virtual_total = sr.virtual_total_height().expect("virtual_total_height set");
    assert!(
        (f64::from(virtual_total) - total_expected).abs() < 1.0,
        "virtual_total_height={virtual_total} vs total_expected={total_expected}"
    );
}

#[test]
fn zero_jump_prepend_preserves_stable_item_keys_and_shifts_scroll_atomically() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let items_slot: Rc<Cell<Option<LocalSignal<Vec<u64>>>>> = Rc::new(Cell::new(None));
    let mount_counts: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let items_cap = Rc::clone(&items_slot);
    let mounts_cap = Rc::clone(&mount_counts);

    let mut h = Harness::new(400.0, 240.0, move || {
        let initial_ids: Vec<u64> = (1000..1040).collect();
        let items = LocalSignal::new(initial_ids);
        items_cap.set(Some(items));

        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 40,
            fixed_item_size: Some(48.0),
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(48),
                trailing_px16: Px16::from_px_u32(48),
                max_leading_px16: Px16::from_px_u32(96),
                lookahead_secs: 0.1,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("prepend-list")
            .get_key(move |idx| {
                items.with(|v| ItemKey::from_u64(v.get(idx).copied().unwrap_or(idx as u64)))
            })
            .render_item(move |idx| {
                let id = untrack(|| items.with(|v| v[idx]));
                mounts_cap.borrow_mut().push(id);
                Text(format!("msg-{id}")).into_any_view()
            })
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    let items = items_slot.get().expect("items");

    // Scroll to offset 480px (index 10 = id 1010 at top of viewport).
    h.surface.in_root_scope(|| ctrl.scroll_to_offset(480.0));
    h.render();

    let node_1010_before = h.find("prepend-list-item-1010");
    let mounts_1010_before = mount_counts.borrow().iter().filter(|&&id| id == 1010).count();
    assert_eq!(mounts_1010_before, 1);

    let ss_before = h
        .surface
        .store()
        .try_row::<SetSemantics>(node_1010_before)
        .expect("SetSemantics attached");
    assert_eq!(ss_before.pos_in_set(), 11); // 1-based index 10
    assert_eq!(ss_before.set_size(), 40);

    let seq_before = h.surface.in_root_scope(|| ctrl.requested_scroll_seq());

    // Prepend 15 older messages (ids 500..515).
    h.surface.in_root_scope(|| {
        items.with_mut(|v| {
            let mut next: Vec<u64> = (500..515).collect();
            next.extend_from_slice(v);
            *v = next;
        });
        ctrl.prepend(15);
    });
    h.render();

    let node_1010_after = h.find("prepend-list-item-1010");
    let mounts_1010_after = mount_counts.borrow().iter().filter(|&&id| id == 1010).count();

    // Exact same NodeId preserved (zero unmount/remount on prepend!).
    assert_eq!(node_1010_before, node_1010_after);
    assert_eq!(mounts_1010_after, 1);

    // Scroll shifted atomically by +15 * 48 = +720 -> 1200px!
    let scroller = h.find("prepend-list");
    let sr = h.scroll_row(scroller);
    assert_eq!(sr.requested_scroll_y(), Some(1200.0));
    assert!(sr.requested_scroll_seq() > seq_before);

    // SetSemantics updated reactively on the preserved node (index 10 -> 25 => pos_in_set 26, set_size 55).
    let ss_after = h
        .surface
        .store()
        .try_row::<SetSemantics>(node_1010_after)
        .expect("SetSemantics still attached");
    assert_eq!(ss_after.pos_in_set(), 26);
    assert_eq!(ss_after.set_size(), 55);
}

#[test]
fn active_fling_never_yanks_scroll_for_routine_measurements() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let item8_h_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let h8_cap = Rc::clone(&item8_h_slot);

    let mut h = Harness::new(400.0, 240.0, move || {
        let item8_h = LocalSignal::new(48.0f32);
        h8_cap.set(Some(item8_h));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            item_size_estimate: 48.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(144),
                trailing_px16: Px16::from_px_u32(96),
                max_leading_px16: Px16::from_px_u32(240),
                lookahead_secs: 0.1,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("fling-list")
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

    let ctrl = ctrl_slot.get().expect("ctrl");
    let item8_h = item8_h_slot.get().expect("item8_h");

    // Scroll to 480px (item 10 at top, item 8 is mounted in overscan above viewport).
    h.surface.in_root_scope(|| ctrl.scroll_to_offset(480.0));
    h.render();
    h.pump_layout(3);

    // Enter active fling gesture and grow item 8 above the viewport from 48px -> 140px.
    let (seq_before, scroll_before) = h.surface.in_root_scope(|| {
        ctrl.set_user_scroll_state(UserScrollState::Flinging);
        (ctrl.requested_scroll_seq(), untrack(|| ctrl.scroll_offset().get()))
    });

    h.surface.in_root_scope(|| item8_h.set(140.0));
    h.render();
    h.pump_layout(3);

    let (seq_during, scroll_during, recorded_h8) = h.surface.in_root_scope(|| {
        (
            ctrl.requested_scroll_seq(),
            untrack(|| ctrl.scroll_offset().get()),
            ctrl.item_size(8),
        )
    });

    assert!(
        (recorded_h8 - 140.0).abs() < 0.5,
        "measurement must still be recorded silently: {recorded_h8}"
    );
    assert_eq!(
        seq_during, seq_before,
        "must NOT emit a scroll jump while user is flinging"
    );
    assert!(
        (scroll_during - scroll_before).abs() < 0.5,
        "scroll offset must remain untouched during fling"
    );
}

#[test]
fn scroll_past_lazy_loading_renders_placeholders_prefetch_and_preserves_averages() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let loaded_until_slot: Rc<Cell<Option<LocalSignal<usize>>>> = Rc::new(Cell::new(None));
    let needed_ranges: Rc<RefCell<Vec<Range<usize>>>> = Rc::new(RefCell::new(Vec::new()));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let loaded_cap = Rc::clone(&loaded_until_slot);
    let needed_cap = Rc::clone(&needed_ranges);

    let mut h = Harness::new(400.0, 240.0, move || {
        let loaded_until = LocalSignal::new(15usize);
        loaded_cap.set(Some(loaded_until));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 200,
            item_size_estimate: 60.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(60),
                trailing_px16: Px16::from_px_u32(60),
                max_leading_px16: Px16::from_px_u32(240),
                lookahead_secs: 0.1,
            },
            prefetch: PrefetchConfig {
                base_items: 4,
                trailing_items: 2,
                max_leading_items: 32,
                max_velocity_px_per_sec: 2000.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("lazy-list")
            .get_load_state(move |idx| {
                if idx < loaded_until.get() {
                    ItemLoadState::Ready
                } else {
                    ItemLoadState::Loading
                }
            })
            .on_range_needed(move |r| needed_cap.borrow_mut().push(r))
            .render_placeholder(move |idx| {
                // Intentionally oversized skeleton (200px) to prove it never poisons averages.
                Node::new()
                    .test_id(format!("placeholder-{idx}"))
                    .style(TypedStyle::new().width_pct(100.0).height_px(200.0))
                    .into_any_view()
            })
            .render_item(move |idx| {
                Node::new()
                    .test_id(format!("ready-{idx}"))
                    .style(TypedStyle::new().width_pct(100.0).height_px(60.0))
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(3);
    let scroller = h.find("lazy-list");
    let ctrl = ctrl_slot.get().expect("ctrl");
    let loaded_until = loaded_until_slot.get().expect("loaded_until");

    // Fast forward scroll sequence into unloaded pages (index 20+).
    h.dispatch_scroll(scroller, 0.0, 400.0, 16);
    h.dispatch_scroll(scroller, 0.0, 900.0, 16);
    h.dispatch_scroll(scroller, 0.0, 1400.0, 16);
    h.pump_layout(3);

    let visible = h.surface.in_root_scope(|| untrack(|| ctrl.visible_range().get()));
    assert!(visible.start >= 15, "scrolled into unloaded zone: {visible:?}");
    let sample_idx = visible.start;
    assert!(
        h.maybe_find(&format!("placeholder-{sample_idx}")).is_some(),
        "loading item {sample_idx} must render placeholder"
    );

    // Verify velocity-biased forward prefetch was emitted (`after > before`).
    let last_prefetch = needed_ranges.borrow().last().cloned().expect("prefetch fired");
    let lead = last_prefetch.end.saturating_sub(visible.end);
    let trail = visible.start.saturating_sub(last_prefetch.start);
    assert!(
        lead > trail,
        "forward fling prefetch must bias ahead: visible={visible:?}, prefetch={last_prefetch:?}"
    );

    // Unmeasured far item must NOT be poisoned by 200px placeholder measurements!
    let far_est = h.surface.in_root_scope(|| ctrl.item_size(190));
    assert!(
        (far_est - 60.0).abs() < 1.0,
        "placeholder measurements poisoned average: far_est={far_est}"
    );

    // Stream page in -> placeholder transitions smoothly to Ready content.
    h.surface.in_root_scope(|| loaded_until.set(100));
    h.render();
    h.pump_layout(3);
    assert!(
        h.maybe_find(&format!("ready-{sample_idx}")).is_some(),
        "loaded item {sample_idx} must swap to ready content"
    );
}

#[test]
fn uninverted_chat_initial_end_stick_to_end_tail_grow_disengage_and_align_end() {
    // Subcase A: short chat history with align_items_at_end pushes items to viewport bottom.
    let h_short = Harness::new(400.0, 300.0, || {
        VirtualList::builder()
            .item_count(3usize)
            .fixed_item_size(40.0)
            .viewport_override(300.0)
            .align_items_at_end(true)
            .test_id("short-chat")
            .render_item(|idx| Text(format!("hi {idx}")).into_any_view())
            .build()
    });
    let short_scroller = h_short.find("short-chat");
    let short_sr = h_short.scroll_row(short_scroller);
    assert_eq!(
        short_sr.virtual_top_spacer(),
        Some(180.0),
        "3*40=120px content in 300px viewport needs 180px top align spacer"
    );

    // Subcase B: long chat with InitialAnchor::End + StickToEnd + streaming tail grow + disengage.
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let tail_h_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let tail_cap = Rc::clone(&tail_h_slot);

    let mut h = Harness::new(400.0, 240.0, move || {
        let tail_h = LocalSignal::new(48.0f32);
        tail_cap.set(Some(tail_h));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 30,
            item_size_estimate: 48.0,
            anchor: AnchorConfig {
                initial_anchor: InitialAnchor::End,
                stick_to_end: StickToEndConfig {
                    enabled: true,
                    threshold_px16: Px16::from_px_u32(48),
                    on_append: true,
                    on_tail_grow: true,
                },
                ..AnchorConfig::default()
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("chat-list")
            .render_item(move |idx| {
                Node::new()
                    .style(move || {
                        let ht = if idx == 31 { tail_h.get() } else { 48.0 };
                        TypedStyle::new().width_pct(100.0).height_px(ht)
                    })
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(4);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let tail_h = tail_h_slot.get().expect("tail_h");
    let scroller = h.find("chat-list");

    // Converged at bottom and revealed.
    let (scroll0, at_end0, phase0) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.is_at_end().get()),
            untrack(|| ctrl.reveal_phase().get()),
        )
    });
    assert!(at_end0, "chat must start stuck to end");
    assert_eq!(phase0, RevealPhase::Revealed);
    assert!((scroll0 - 1200.0).abs() < 1.0, "30*48 - 240 = 1200, got {scroll0}");

    // Append 2 new messages -> automatically sticks to new bottom (32*48 - 240 = 1296).
    h.surface.in_root_scope(|| ctrl.append(2));
    h.render();
    h.pump_layout(3);
    let scroll_after_append = h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        (scroll_after_append - 1296.0).abs() < 1.0,
        "stick_to_end must follow appends: {scroll_after_append}"
    );

    // Streaming tail item (index 31) grows from 48px -> 120px (+72px, plus running-average update
    // for unmeasured offscreen items) -> StickToEnd pins to the exact new `max_scroll`.
    h.surface.in_root_scope(|| tail_h.set(120.0));
    h.render();
    h.pump_layout(3);
    let (scroll_after_grow, total_after_grow, at_end_after_grow) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.total_extent().get()),
            untrack(|| ctrl.is_at_end().get()),
        )
    });
    assert!(at_end_after_grow, "must remain stuck to end after tail grow");
    assert!(
        scroll_after_grow >= scroll_after_append + 72.0 - 0.5,
        "stick_to_end must follow tail growth by at least +72px: before={scroll_after_append}, after={scroll_after_grow}"
    );
    assert!(
        (scroll_after_grow - (total_after_grow - 240.0)).abs() < 0.5,
        "must pin to exact max_scroll: scroll={scroll_after_grow}, max={}",
        total_after_grow - 240.0
    );

    // User scrolls upward -> disengages stick_to_end; further appends do NOT yank user down!
    let scroll_up_target = (scroll_after_grow - 300.0) as f32;
    h.dispatch_scroll(scroller, 0.0, scroll_up_target, 16);
    let at_end_up = h.surface.in_root_scope(|| untrack(|| ctrl.is_at_end().get()));
    assert!(!at_end_up, "upward scroll must disengage stick_to_end");

    h.surface.in_root_scope(|| ctrl.append(5));
    h.render();
    let scroll_after_disengaged_append =
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        (scroll_after_disengaged_append - f64::from(scroll_up_target)).abs() < 1.0,
        "disengaged chat must not yank scroll on append: {scroll_after_disengaged_append}"
    );
}

#[test]
fn horizontal_and_rtl_list_sets_axes_requested_scroll_x_and_virtual_total_width() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let selected_log: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let sel_cap = Rc::clone(&selected_log);

    let mut h = Harness::new(320.0, 120.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            fixed_item_size: Some(80.0),
            axis: Axis::Horizontal,
            direction: Direction::Rtl,
            positioning: PositioningMode::PositionedCanvas,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(320.0)
            .selected_index(0usize)
            .on_select(move |idx| sel_cap.borrow_mut().push(idx))
            .test_id("horiz-rtl")
            .render_item(|idx| Text(format!("card {idx}")).into_any_view())
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller = h.find("horiz-rtl");
    let sr = h.scroll_row(scroller);
    assert_eq!(sr.axes(), ScrollAxes::Horizontal);
    assert_eq!(sr.virtual_total_width(), Some(8000.0));
    assert_eq!(sr.virtual_total_height(), None);
    assert_eq!(sr.virtual_top_spacer(), None);

    let layout_row = h.surface.store().try_row::<Layout>(scroller).expect("layout");
    assert_eq!(layout_row.direction(), LayoutDirection::Rtl);

    h.surface.in_root_scope(|| ctrl.scroll_to_offset(640.0));
    h.render();
    let sr2 = h.scroll_row(scroller);
    // W3C / Core / Web RTL horizontal scrollLeft uses negative offsets `[-max_x, 0.0]`.
    assert_eq!(sr2.requested_scroll_x(), Some(-640.0));
    assert_eq!(sr2.requested_scroll_y(), None);
    assert!(sr2.requested_scroll_seq() > 0);

    // Host RTL user scroll emits negative `ev.x()` which maps to positive logical scroll offset.
    h.dispatch_scroll(scroller, -1200.0, 0.0, 16);
    let (rtl_offset, rtl_range) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.visible_range().get()),
        )
    });
    assert!(
        (rtl_offset - 1200.0).abs() < 0.5,
        "RTL negative host scroll -1200 must map to +1200 logical offset, got {rtl_offset}"
    );
    assert!(
        rtl_range.contains(&15),
        "RTL scroll to 1200px (15 * 80px) must mount index 15, got {rtl_range:?}"
    );

    // RTL keyboard navigation: ArrowLeft advances forward (0 -> 1), ArrowRight goes backward (1 -> 0).
    h.dispatch_key(scroller, "ArrowLeft");
    h.dispatch_key(scroller, "ArrowRight");
    assert_eq!(*selected_log.borrow(), vec![1, 0]);
}

#[test]
fn recycled_lifecycle_zero_node_churn_and_use_recycling_state_auto_reset() {
    type SlotStates = Rc<RefCell<Vec<(RecycledSlot, LocalSignal<u32>)>>>;
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let slot_states: SlotStates = Rc::new(RefCell::new(Vec::new()));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let states_cap = Rc::clone(&slot_states);

    let mut h = Harness::new(400.0, 240.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(48.0),
            positioning: PositioningMode::PositionedCanvas,
            lifecycle: LifecycleMode::Recycled(RecyclePoolConfig {
                max_pool_size: 32,
                max_per_type: 32,
            }),
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(96),
                trailing_px16: Px16::from_px_u32(48),
                max_leading_px16: Px16::from_px_u32(192),
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("recycled-list")
            .render_recycled_item(move |slot: RecycledSlot| {
                let local_counter = use_recycling_state(slot, || 0u32);
                states_cap.borrow_mut().push((slot, local_counter));
                Node::new()
                    .child(Text(move || format!("item-{}", slot.index.get())))
                    .into_any_view()
            })
            .build()
    });

    let scroller = h.find("recycled-list");
    // Warm up the pool with two initial scroll steps so trailing + leading overscan slots exist.
    h.dispatch_scroll(scroller, 0.0, 240.0, 16);
    h.dispatch_scroll(scroller, 0.0, 480.0, 16);

    // Mutate every mounted slot's `use_recycling_state` to 42.
    h.surface.in_root_scope(|| {
        for &(_, sig) in slot_states.borrow().iter() {
            sig.set(42);
        }
    });
    h.render();

    let live_before = h.surface.store().stats().live_nodes;
    let slot_mounts_before = slot_states.borrow().len();
    assert!(slot_mounts_before > 0 && slot_mounts_before <= 24);

    // Scroll 20 consecutive steps across 200+ items and prove ZERO NodeStore node create/destroy!
    let mut created_during_scroll = 0usize;
    let mut destroyed_during_scroll = 0usize;
    for step in 1..=20u32 {
        h.dispatch_scroll(scroller, 0.0, 480.0 + (step as f32) * 144.0, 16);
        for m in h.backend.last_mutations() {
            match m {
                HeadlessMutation::Create(..) => created_during_scroll += 1,
                HeadlessMutation::Remove(..) => destroyed_during_scroll += 1,
                _ => {}
            }
        }
    }

    assert_eq!(created_during_scroll, 0, "steady-state recycled scroll created nodes");
    assert_eq!(destroyed_during_scroll, 0, "steady-state recycled scroll destroyed nodes");
    assert_eq!(h.surface.store().stats().live_nodes, live_before);
    assert_eq!(
        slot_states.borrow().len(),
        slot_mounts_before,
        "render_recycled_item must never re-mount during steady-state scroll"
    );

    // Every recycled slot had its epoch advance and `use_recycling_state` auto-reset to 0!
    let (max_epoch, all_reset) = h.surface.in_root_scope(|| {
        let mut max_ep = 0u64;
        let mut reset_ok = true;
        for &(slot, sig) in slot_states.borrow().iter() {
            let ep = untrack(|| slot.epoch.get());
            max_ep = max_ep.max(ep);
            if ep > 0 && untrack(|| sig.get()) != 0 {
                reset_ok = false;
            }
        }
        (max_ep, reset_ok)
    });
    assert!(max_epoch >= 1, "expected slots to recycle at least once");
    assert!(all_reset, "use_recycling_state must auto-reset to 0 when epoch advances");
}

#[test]
fn sticky_push_stack_headless_aria_set_semantics_and_web_coord_compression() {
    // 1. StickyMode::Push collision push-out + headless AriaConfig (NO hardcoded ListBox!).
    let specs = sticky_specs_from_indices(&[0, 5, 10]);
    let mut h_push = Harness::new(400.0, 240.0, move || {
        VirtualList::builder()
            .item_count(30usize)
            .fixed_item_size(40.0)
            .viewport_override(240.0)
            .sticky_mode(StickyMode::Push)
            .sticky_headers(specs)
            .render_sticky_header(|p: StickyHeaderPlacement| {
                Text(format!("sec {}", p.index)).into_any_view()
            })
            .render_item(|idx| Text(format!("row {idx}")).into_any_view())
            .test_id("sticky-push")
            .build()
    });
    let scroller_push = h_push.find("sticky-push");

    // Verify zero hardcoded AriaRole::ListBox when default AriaConfig is used!
    let a11y_role = h_push
        .surface
        .store()
        .try_row::<Accessibility>(scroller_push)
        .and_then(|a| a.role());
    assert_eq!(a11y_role, None, "default headless AriaConfig must not hardcode AriaRole::ListBox");

    // Scroll to 180px: header 0 is pinned at 180..220, header 5 starts at 200px -> pushed by 20px!
    h_push.dispatch_scroll(scroller_push, 0.0, 180.0, 16);
    let sticky0 = h_push.find("sticky-push-sticky-0");
    let tr = h_push
        .surface
        .store()
        .try_row::<Transform>(sticky0)
        .expect("sticky Transform");
    assert!(
        (tr.translate_y() - (-20.0)).abs() < 0.5,
        "push-out translate_y should be -20px, got {}",
        tr.translate_y()
    );

    // 2. StickyMode::Stack { max_depth: 2 }: both header 0 and header 5 pinned simultaneously!
    let specs_stack = sticky_specs_from_indices(&[0, 5, 10]);
    let mut h_stack = Harness::new(400.0, 240.0, move || {
        VirtualList::builder()
            .item_count(30usize)
            .fixed_item_size(40.0)
            .viewport_override(240.0)
            .sticky_mode(StickyMode::Stack { max_depth: 2 })
            .sticky_headers(specs_stack)
            .aria(AriaConfig::list("Sections"))
            .render_sticky_header(|p: StickyHeaderPlacement| {
                Text(format!("sec {}", p.index)).into_any_view()
            })
            .render_item(|idx| Text(format!("row {idx}")).into_any_view())
            .test_id("sticky-stack")
            .build()
    });
    let scroller_stack = h_stack.find("sticky-stack");
    h_stack.dispatch_scroll(scroller_stack, 0.0, 220.0, 16);
    let s0 = h_stack.find("sticky-stack-sticky-0");
    let s5 = h_stack.find("sticky-stack-sticky-5");
    let ty0 = h_stack.surface.store().try_row::<Transform>(s0).expect("t0").translate_y();
    let ty5 = h_stack.surface.store().try_row::<Transform>(s5).expect("t5").translate_y();
    assert!((ty0 - 0.0).abs() < 0.5, "depth-0 stacked header at y=0, got {ty0}");
    assert!((ty5 - 40.0).abs() < 0.5, "depth-1 stacked header at y=40, got {ty5}");

    // 3. Web CoordMapper compression for huge lists.
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut h_web = Harness::new(400.0, 400.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(50.0), // 500,000px logical > 100,000px test cap
            enable_web_coord_compression: true,
            web_max_safe_scroll_px: 100_000,
            web_page_span_px: 20_000,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("web-huge")
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .build()
    });
    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller_web = h_web.find("web-huge");
    assert!(h_web.surface.in_root_scope(|| ctrl.is_web_compressed()));
    assert_eq!(h_web.scroll_row(scroller_web).virtual_total_height(), Some(100_000.0));

    h_web.surface.in_root_scope(|| ctrl.scroll_to_index(5_000, ScrollAlign::Start));
    h_web.render();
    let vis = h_web.surface.in_root_scope(|| untrack(|| ctrl.visible_range().get()));
    assert!(vis.contains(&5_000), "compressed huge list must scroll accurately to index 5000: {vis:?}");
}

#[test]
fn surface_runtime_live_two_pass_pre_publish_zero_mismeasured_intermediate_frame() {
    struct PublishSpy {
        published_virtual_totals: Arc<Mutex<Vec<Option<f32>>>>,
    }
    impl FrameTickHook for PublishSpy {
        fn demand(&self) -> TickDemand {
            TickDemand::Idle
        }
        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn on_layout(
            &mut self,
            store: &NodeStore,
            _rects: &[NvLayoutRect],
            _kinds: &[u8],
            _frame: u32,
        ) -> TickDemand {
            if let Some(scroller) = store.find_by_test_id("rt-vlist")
                && let Some(sr) = store.try_row::<Scroll>(scroller)
            {
                self.published_virtual_totals
                    .lock()
                    .expect("lock")
                    .push(sr.virtual_total_height());
            }
            TickDemand::Idle
        }
    }

    let spy_totals = Arc::new(Mutex::new(Vec::new()));
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(300.0).flex_col())
            .child(
                VirtualList::builder()
                    .item_count(20usize)
                    // Intentionally wrong initial estimate (40px) vs real child height (100px)!
                    .item_size_estimate(40.0)
                    .viewport_override(300.0)
                    .overscan(OverscanConfig {
                        base_px16: Px16::from_px_u32(0),
                        trailing_px16: Px16::from_px_u32(0),
                        max_leading_px16: Px16::from_px_u32(0),
                        lookahead_secs: 0.0,
                    })
                    .test_id("rt-vlist")
                    .render_item(|idx| {
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(100.0))
                            .child(Text(format!("row {idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .tick_hook(Box::new(PublishSpy {
            published_virtual_totals: Arc::clone(&spy_totals),
        }))
        .app(Box::new(app))
        .build();

    let out = rt.tick_ex(1.0 / 60.0, 100).expect("initial 2-pass tick");
    assert!(out.changed);

    // Exactly ONE published frame (`frame_id == 1`), and its published virtual_total_height MUST
    // ALREADY reflect the converged 100px measured items (NOT the initial 20 * 40 = 800px guess!).
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);
    let totals = spy_totals.lock().expect("lock").clone();
    assert_eq!(totals.len(), 1, "expected exactly 1 published frame, saw {totals:?}");
    let published_total = totals[0].expect("virtual_total_height present on frame 1");
    assert!(
        (published_total - 2000.0).abs() < 1.0,
        "2-pass pre-publish must converge 20 * 100px = 2000px before Frame 1 publish, got {published_total}"
    );
}
