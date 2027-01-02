//! Hot-path allocation guard (`[INV:bench-and-alloc-guards]`) for `nativeview-backend-skia-desktop`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, HostServiceId, NodeId, ScrollEvent, SurfaceId, SurfaceToken,
    ValidatedEvents,
};
use nativeview_backend_skia::CosmicTextEngine;
use nativeview_backend_skia_desktop::physical_size::{scale_change_extent, Extent, ScaleReconcile};
use nativeview_backend_skia_desktop::pointer::TouchPhase;
use nativeview_backend_skia_desktop::{
    resolve_surface_token, scale_to_x100, DesktopApp, DesktopHostError, DesktopHostEvent,
    DesktopSession,
};
use nativeview_engine::Viewport;
use nativeview_layout::{
    push_unique_node, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollGestureEnd,
    ScrollInputKind, ScrollOffsets, ScrollPhysicsEngine, ScrollTimestampMs, ScrollTouchPhase,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Layout, Scroll, ScrollAxes, Visual,
};
use nativeview_test_support::trace_allocs;
use winit::keyboard::{Key, ModifiersState, NamedKey};

nativeview_test_support::install_counting_allocator!();

struct CleanSceneApp {
    wire: Vec<u8>,
    emitted: bool,
}

impl CleanSceneApp {
    fn new() -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            tx.set(NodeId::ROOT, Layout::FLEX_DIRECTION, FlexDirection::Column);
            tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(400.0));
            tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(400.0));
            tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::rgb(15, 23, 42));
            tx.commit_into(&mut changes);
        }
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self {
            wire,
            emitted: false,
        }
    }
}

impl DesktopApp for CleanSceneApp {
    fn generation(&self) -> u64 {
        1
    }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.emitted {
            self.emitted = true;
            &self.wire
        } else {
            &[]
        }
    }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn hot_path_helpers_and_warm_keydown_dispatch_zero_alloc() {
    let mut session = DesktopSession::new(
        CleanSceneApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.ingest_frame().expect("initial ingest");

    // Warm up once before measuring.
    let key = Key::Named(NamedKey::ArrowDown);
    let _ = session
        .handle_keyboard_input(&key, None, ModifiersState::empty())
        .expect("warm keydown");
    let _ = session
        .handle_pointer_move_logical(20.0, 20.0)
        .expect("warm pointer move");
    let _ = session.sync_a11y_with(false, false, |_, _, _, _, _, _| ());

    let ((), stats) = nativeview_test_support::measure_allocs(|| {
        let _ = scale_to_x100(2.0);
        let _ = resolve_surface_token(SurfaceId::ROOT, SurfaceToken::NULL);
        let mut r = ScaleReconcile::armed();
        let _ = r.on_redraw();
        let _ = r.on_redraw();
        assert_eq!(scale_change_extent((800, 600), (400, 300)), Extent::Physical(800, 600));
        let handled = session
            .handle_keyboard_input(&key, None, ModifiersState::empty())
            .expect("keydown");
        assert!(!handled);
        let moved = session
            .handle_pointer_move_logical(24.0, 28.0)
            .expect("warm pointer move");
        assert!(!moved);
        assert!(session.sync_a11y_with(false, false, |_, _, _, _, _, _| ()).is_none());
        session.ingest_frame().expect("clean ingest");
    });
    assert_eq!(
        stats.allocs, 0,
        "warm keydown + warm pointer move + inactive sync_a11y_with + clean ingest + scale helpers must be 0-alloc (got {} allocs / {} bytes)",
        stats.allocs, stats.bytes
    );
}

/// Minimal zero-allocation mock `ScrollPhysicsEngine` exercising `ScrollEvent::Snap` across
/// gesture end, physics tick, pointer drag release, and `set_reduced_motion(true)`.
struct MockSnapPhysics {
    target_node: NodeId,
    animating_snap: bool,
    reduced_motion: bool,
    snapped: Option<NodeId>,
}

impl MockSnapPhysics {
    fn new(target_node: NodeId) -> Self {
        Self {
            target_node,
            animating_snap: false,
            reduced_motion: false,
            snapped: None,
        }
    }
}

impl ScrollPhysicsEngine for MockSnapPhysics {
    fn on_scroll_delta(
        &mut self,
        ctx: &ScrollContainerCtx<'_>,
        dx: f32,
        _dy: f32,
        _kind: ScrollInputKind,
        out: &mut ScrollDeltaResult,
    ) {
        let nx = (ctx.offset.0 + dx).clamp(0.0, ctx.max_offset.0);
        let moved = (nx - ctx.offset.0).abs() > 1e-4;
        out.next_offset = (nx, ctx.offset.1);
        out.remaining = (0.0, 0.0);
        out.consumed_x = moved;
        out.visual_changed = moved;
        out.clamped_changed = moved;
    }

    fn on_gesture_end(
        &mut self,
        _store: &NodeStore,
        _bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        _now_ms: ScrollTimestampMs,
        _end: ScrollGestureEnd,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) {
        let (x, y) = scroll.get(self.target_node);
        let snapped_x = (x / 300.0).round() * 300.0;
        if self.reduced_motion || (snapped_x - x).abs() <= 0.25 {
            scroll.set_raw(self.target_node, snapped_x, y);
            push_unique_node(out_visual, self.target_node);
            push_unique_node(out_clamped, self.target_node);
            self.animating_snap = false;
            self.snapped = Some(self.target_node);
        } else {
            self.animating_snap = true;
        }
    }

    fn step(
        &mut self,
        _store: &NodeStore,
        _bounds: &dyn ScrollBoundsLookup,
        scroll: &mut ScrollOffsets,
        _dt_s: f32,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        if !self.animating_snap {
            return false;
        }
        let (x, y) = scroll.get(self.target_node);
        let snapped_x = (x / 300.0).round() * 300.0;
        scroll.set_raw(self.target_node, snapped_x, y);
        push_unique_node(out_visual, self.target_node);
        push_unique_node(out_clamped, self.target_node);
        self.animating_snap = false;
        self.snapped = Some(self.target_node);
        false
    }

    fn has_active(&self) -> bool {
        self.animating_snap
    }

    fn set_reduced_motion(
        &mut self,
        reduced: bool,
        scroll: &mut ScrollOffsets,
        out_visual: &mut Vec<NodeId>,
        out_clamped: &mut Vec<NodeId>,
    ) -> bool {
        self.reduced_motion = reduced;
        if reduced && self.animating_snap {
            let (x, y) = scroll.get(self.target_node);
            let snapped_x = (x / 300.0).round() * 300.0;
            scroll.set_raw(self.target_node, snapped_x, y);
            push_unique_node(out_visual, self.target_node);
            push_unique_node(out_clamped, self.target_node);
            self.animating_snap = false;
            self.snapped = Some(self.target_node);
            return true;
        }
        false
    }

    fn take_snapped_nodes(&mut self, out: &mut Vec<NodeId>) {
        if let Some(id) = self.snapped.take() {
            push_unique_node(out, id);
        }
    }
}

struct SnapSceneApp {
    wire: Vec<u8>,
    emitted: bool,
    snap_count: Arc<std::sync::atomic::AtomicUsize>,
    last_snap_x: Arc<Mutex<f32>>,
    scroller: NodeId,
}

impl SnapSceneApp {
    fn new() -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let scroller = {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let sc = tx.create();
            let content = tx.create();
            tx.set(NodeId::ROOT, Layout::WIDTH, Length::points(300.0));
            tx.set(NodeId::ROOT, Layout::HEIGHT, Length::points(200.0));
            tx.edit::<Layout>(sc)
                .width(Length::points(300.0))
                .height(Length::points(200.0))
                .flex_direction(FlexDirection::Row);
            tx.edit::<Scroll>(sc)
                .axes(ScrollAxes::Horizontal)
                .paging(true)
                .listeners(EventSet::one(ScrollEvent::Scroll) | EventSet::one(ScrollEvent::Snap));
            tx.edit::<Layout>(content)
                .width(Length::points(1200.0))
                .height(Length::points(200.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[content]);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes);
            sc
        };
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self {
            wire,
            emitted: false,
            snap_count: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            last_snap_x: Arc::new(Mutex::new(0.0)),
            scroller,
        }
    }
}

impl DesktopApp for SnapSceneApp {
    fn generation(&self) -> u64 {
        1
    }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.emitted {
            self.emitted = true;
            &self.wire
        } else {
            &[]
        }
    }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        for ev in events.iter() {
            if ev.scroll_event() == Some(ScrollEvent::Snap) {
                self.snap_count
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if let Ok(mut guard) = self.last_snap_x.try_lock() {
                    *guard = ev.x();
                }
            }
        }
        false
    }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }
    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn scroll_snap_tick_input_pointer_and_reduced_motion_dispatch_zero_alloc() {
    // Outside macOS the scan for further fonts runs in the background and empties the text caches at its end.
    CosmicTextEngine::shared().ensure_full_system_fonts_loaded();
    let app = SnapSceneApp::new();
    let scroller = app.scroller;
    let snap_count = Arc::clone(&app.snap_count);
    let last_snap_x = Arc::clone(&app.last_snap_x);

    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.set_scroll_physics(Box::new(MockSnapPhysics::new(scroller)));
    session.ingest_frame().expect("initial ingest");

    // 1. Warm up input + tick + rasterize once so internal buffers & pixel surface are allocated.
    let _ = session
        .handle_scroll_input_logical(
            150.0,
            100.0,
            180.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 10,
            },
        )
        .expect("warm start");
    let _ = session
        .handle_scroll_input_logical(
            150.0,
            100.0,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 20,
            },
        )
        .expect("warm end");
    let _ = session.tick_animations_dt(1.0 / 60.0);
    assert_eq!(snap_count.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert!((*last_snap_x.lock().expect("x") - 300.0).abs() < 1e-3);

    // 2. Steady-state scroll input + physics tick snap settlement must allocate 0 bytes!
    let ((), allocs) = trace_allocs(|| {
        let _ = session
            .handle_scroll_input_logical(
                150.0,
                100.0,
                180.0,
                0.0,
                ScrollInputKind::SmoothPixels {
                    phase: ScrollTouchPhase::Started,
                    timestamp_ms: 100,
                },
            )
            .expect("steady start");
        let _ = session
            .handle_scroll_input_logical(
                150.0,
                100.0,
                0.0,
                0.0,
                ScrollInputKind::SmoothPixels {
                    phase: ScrollTouchPhase::Ended,
                    timestamp_ms: 110,
                },
            )
            .expect("steady end");
        let _ = session.tick_animations_dt(1.0 / 60.0);
    });
    assert_eq!(snap_count.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert!((*last_snap_x.lock().expect("x") - 600.0).abs() < 1e-3);
    assert!(allocs.is_empty(), "a scroll and the snap after it must not allocate: {} times, first\n{}", allocs.len(), allocs[0]);

    // 3. Touch drag release settling immediately (`exact landing` -> `resolve_raw_pointer`).
    let _ = session
        .handle_touch_logical(TouchPhase::Started, 1, 250.0, 100.0, None)
        .expect("touch start");
    let _ = session
        .handle_touch_logical(TouchPhase::Moved, 1, 150.0, 100.0, None)
        .expect("touch move 1");
    let _ = session
        .handle_touch_logical(TouchPhase::Moved, 1, 50.0, 100.0, None)
        .expect("touch move 2");
    let _ = session
        .handle_touch_logical(TouchPhase::Ended, 1, 50.0, 100.0, None)
        .expect("touch end");
    let _ = session.tick_animations_dt(1.0 / 60.0);
    assert!(
        snap_count.load(std::sync::atomic::Ordering::Relaxed) >= 3,
        "touch drag release must emit ScrollEvent::Snap"
    );

    // 4. Mid-snap `reduce_animations: Some(true)` host event immediately dispatches `ScrollEvent::Snap`.
    let before_rm = snap_count.load(std::sync::atomic::Ordering::Relaxed);
    let _ = session
        .handle_scroll_input_logical(
            150.0,
            100.0,
            -180.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 300,
            },
        )
        .expect("rm start");
    let _ = session
        .handle_scroll_input_logical(
            150.0,
            100.0,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 310,
            },
        )
        .expect("rm end");
    assert_eq!(
        snap_count.load(std::sync::atomic::Ordering::Relaxed),
        before_rm
    );
    let _ = session.dispatch_host_event(&DesktopHostEvent::DirectEvent {
        service_id: HostServiceId(0),
        event_id: 0,
        flags: 0,
        payload: Vec::new(),
        reduce_animations: Some(true),
        font_scale_x1000: None,
    });
    assert_eq!(
        snap_count.load(std::sync::atomic::Ordering::Relaxed),
        before_rm + 1,
        "reduce_animations=true must immediately dispatch ScrollEvent::Snap"
    );
}

#[test]
fn cpu_fallback_telemetry_with_fallback_reason_is_zero_alloc() {
    use nativeview_backend_skia::gpu::{CpuSkiaSurface, GpuFramePresenter, SkiaCanvasRenderer};
    use nativeview_backend_skia::DisplayList;

    CosmicTextEngine::shared().ensure_full_system_fonts_loaded();
    let mut session = DesktopSession::new(
        CleanSceneApp::new(),
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 120.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(15, 23, 42),
        false,
    );
    session.ingest_frame().expect("initial ingest");

    let renderer = SkiaCanvasRenderer::new();
    let mut softbuf = vec![0u32; 160 * 120];
    let reason: Arc<str> = Arc::from("vulkan: not compiled for this target");
    let empty_dl = DisplayList::default();
    let clear = ColorRgba::rgb(15, 23, 42);

    // Warm up softbuffer present path and CpuSkiaSurface presenter path.
    let _ = session
        .present_to_softbuffer_pixels(&renderer, &mut softbuf, 160, 120, Some(Arc::clone(&reason)))
        .expect("warm softbuffer present");

    let mut cpu = CpuSkiaSurface::new(160, 120).expect("cpu surface");
    cpu.set_fallback_reason(Some(Arc::clone(&reason)));
    cpu.begin_frame().expect("warm begin");
    cpu.render_display_list(&empty_dl, 1.0, clear, None).expect("warm render");
    cpu.submit_frame().expect("warm submit");
    let _ = cpu.present_frame().expect("warm present");

    let ((), allocs) = trace_allocs(|| {
        for _ in 0..4 {
            let tel = session
                .present_to_softbuffer_pixels(
                    &renderer,
                    &mut softbuf,
                    160,
                    120,
                    Some(Arc::clone(&reason)),
                )
                .expect("steady softbuffer present");
            assert_eq!(tel.fallback_reason.as_deref(), Some("vulkan: not compiled for this target"));

            cpu.begin_frame().expect("steady begin");
            cpu.render_display_list(&empty_dl, 1.0, clear, None).expect("steady render");
            cpu.submit_frame().expect("steady submit");
            let ctel = cpu.present_frame().expect("steady present");
            assert_eq!(ctel.fallback_reason.as_deref(), Some("vulkan: not compiled for this target"));
        }
    });
    assert!(
        allocs.is_empty(),
        "CPU fallback telemetry must not allocate per frame: {} times, first\n{}",
        allocs.len(),
        allocs[0]
    );
}
