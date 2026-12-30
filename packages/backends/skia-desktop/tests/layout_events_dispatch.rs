//! Regression tests for `DesktopSession` post-relayout `LayoutEvent::Layout` delivery:
//! - `resize()` when the app ignores root resize delivers fresh post-relayout child rects (never
//!   stale pre-layout rects) and re-ingests if an observer dirties app state;
//! - `pass == 1` newly mounted nodes receive their initial `LayoutEvent::Layout` rect.

use std::path::Path;

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, LayoutEvent, NodeId, SurfaceId, ValidatedEvents,
};
use nativeview_backend_skia_desktop::{DesktopApp, DesktopHostError, DesktopSession};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{register_core_tables, FlexDirection, Layout};

struct ResizeAndPass1App {
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    wire: Vec<u8>,
    child_a: NodeId,
    child_b: Option<NodeId>,
    dirty: bool,
    mount_b_on_a_layout: bool,
    dirty_on_a_resize: bool,
    handles_viewport: bool,
    render_count: u32,
    seen_layouts: Vec<(NodeId, f32, f32)>,
}

impl ResizeAndPass1App {
    fn new(mount_b_on_a_layout: bool, dirty_on_a_resize: bool) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let child_a = {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let a = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(a)
                .width(Length::percent(50.0))
                .height(Length::points(40.0))
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.set(a, nativeview_tables::tables::Visual::BACKGROUND, nativeview_store::Rgba::rgb(255, 0, 0));
            tx.set_children(NodeId::ROOT, &[a]);
            tx.commit_into(&mut changes);
            a
        };
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self {
            store,
            changes,
            enc,
            wire,
            child_a,
            child_b: None,
            dirty: true,
            mount_b_on_a_layout,
            dirty_on_a_resize,
            handles_viewport: false,
            render_count: 0,
            seen_layouts: Vec::new(),
        }
    }
}

impl DesktopApp for ResizeAndPass1App {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.dirty {
            return &[];
        }
        self.dirty = false;
        self.render_count += 1;
        &self.wire
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        for ev in events.iter() {
            if ev.layout_event() == Some(LayoutEvent::Layout) {
                let id = ev.node();
                if ev.is_viewport() && self.handles_viewport { handled = true; }
                if id != NodeId::ROOT {
                    self.seen_layouts.push((id, ev.width(), ev.height()));
                }
                if id == self.child_a && self.mount_b_on_a_layout && self.child_b.is_none() {
                    let b = {
                        let mut tx = self.store.tx();
                        let b = tx.create();
                        tx.edit::<Layout>(b)
                            .width(Length::points(123.0))
                            .height(Length::points(45.0))
                            .listeners(EventSet::one(LayoutEvent::Layout));
                        tx.set_children(NodeId::ROOT, &[self.child_a, b]);
                        tx.commit_into(&mut self.changes);
                        b
                    };
                    self.child_b = Some(b);
                    self.wire.clear();
                    self.enc.encode(&self.store, &self.changes, &mut self.wire);
                    self.dirty = true;
                    handled = true;
                } else if id == self.child_a && self.dirty_on_a_resize && ev.width() >= 400.0 {
                    // Observer reacts to the post-relayout width by updating height.
                    let mut tx = self.store.tx();
                    tx.edit::<Layout>(self.child_a).height(Length::points(88.0));
                    tx.commit_into(&mut self.changes);
                    self.wire.clear();
                    self.enc.encode(&self.store, &self.changes, &mut self.wire);
                    self.dirty = true;
                    handled = true;
                }
            }
        }
        handled
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn resize_delivers_post_relayout_rects_and_reingests_when_observer_dirties_state() {
    let app = ResizeAndPass1App::new(false, true);
    let child_a = app.child_a;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    session.ingest_frame().expect("initial ingest");
    assert_eq!(session.app().seen_layouts, vec![(child_a, 200.0, 40.0)]);
    session.app_mut().seen_layouts.clear();

    // Resize viewport from 400x300 -> 800x600. App ignores root resize (`app_handled_resize=false`),
    // so `DesktopSession::resize` must relayout FIRST, deliver `child_a`'s NEW width (400.0, NEVER
    // stale 200.0!), and re-ingest when `child_a`'s observer updates its height to 88.0.
    session.resize(800, 600, 1.0).expect("resize");
    assert!(
        !session
            .app()
            .seen_layouts
            .iter()
            .any(|&(id, w, _)| id == child_a && (w - 200.0).abs() < 0.5),
        "resize must NEVER dispatch stale pre-layout rect (200.0): {:?}",
        session.app().seen_layouts
    );
    assert!(
        session
            .app()
            .seen_layouts
            .iter()
            .any(|&(id, w, _)| id == child_a && (w - 400.0).abs() < 0.5),
        "resize must dispatch post-relayout rect (400.0): {:?}",
        session.app().seen_layouts
    );
    assert_eq!(
        session.replica().backend().layout_tree().layout_of(child_a).expect("child_a").height,
        88.0,
        "observer state update during resize must be re-ingested before returning"
    );
}

#[test]
fn pass_one_mounted_layout_observer_receives_initial_layout_event() {
    let app = ResizeAndPass1App::new(true, false);
    let child_a = app.child_a;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
        ColorRgba::rgb(0, 0, 0),
        false,
    );
    session.ingest_frame().expect("initial ingest");
    let child_b = session
        .app()
        .child_b
        .expect("child_a layout handler should mount child_b for pass == 1");
    assert!(
        session
            .app()
            .seen_layouts
            .contains(&(child_a, 200.0, 40.0)),
        "pass 0 must deliver child_a layout: {:?}",
        session.app().seen_layouts
    );
    assert!(
        session
            .app()
            .seen_layouts
            .contains(&(child_b, 123.0, 45.0)),
        "pass 1 must deliver initial LayoutEvent::Layout to newly mounted child_b: {:?}",
        session.app().seen_layouts
    );
}

#[test]
fn headless_layout_observers_receive_each_changed_rect_once() {
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_backend_skia_desktop::{dispatch_layout_events, render_surface_rgba};
    use nativeview_view::{Node, ReactiveSurface};
    use std::{cell::RefCell, rc::Rc};

    let widths = Rc::new(RefCell::new(Vec::new()));
    let seen = widths.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().width(Length::percent(100.0)).height(Length::points(20.0))
            .on_layout(move |cx| seen.borrow_mut().push(cx.event().width()))
    });
    let mut backend = SkiaBackend::new();
    for (frame, width) in [(1, 120), (2, 240), (3, 240)] {
        render_surface_rgba(&mut surface, &mut backend, FrameId(frame), width, 40, ColorRgba::TRANSPARENT).unwrap();
        dispatch_layout_events(&mut surface, &mut backend);
    }
    assert_eq!(*widths.borrow(), [120.0, 240.0]);
}

#[test]
fn live_resize_after_idle_repaints_even_if_handled_viewport_yields_no_frame() {
    use nativeview_backend_skia::gpu::SkiaCanvasRenderer;
    use nativeview_backend_skia_desktop::session::OffscreenMode;

    let mut app = ResizeAndPass1App::new(false, false);
    app.handles_viewport = true;
    let mut session = DesktopSession::new(
        app, SurfaceId::ROOT, Viewport { width: 420.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::rgb(0, 0, 0), false,
    );
    let renderer = SkiaCanvasRenderer::new();
    session.set_offscreen_mode(OffscreenMode::CpuOnly);
    session.ingest_frame().unwrap();
    session.ingest_frame().unwrap(); // Idle, no pending wire frame.
    for (width, scale) in [(1040, 1.0), (420, 1.0), (840, 2.0), (2100, 2.0), (500, 1.25)] {
        session.resize(width, 100, scale).unwrap();
        let mut pixels = vec![0; width as usize * 100];
        session.present_to_softbuffer_pixels(&renderer, &mut pixels, width, 100, None).unwrap();
        let mid = width as usize / 2;
        assert_eq!(pixels[mid - 1] & 0xFF_FFFF, 0xFF_0000, "red up to {mid}");
        assert_eq!(pixels[mid] & 0xFF_FFFF, 0, "clear from {mid}");
    }
    assert_eq!(session.app().render_count, 1);
}

#[test]
fn minimize_preserves_last_drawable_extent_until_restore() {
    let mut session = DesktopSession::new(
        ResizeAndPass1App::new(false, false), SurfaceId::ROOT,
        Viewport { width: 420.0, height: 100.0, scale_factor: 1.0 },
        ColorRgba::TRANSPARENT, false,
    );
    session.ingest_frame().unwrap();
    for (w, h) in [(0, 0), (0, 100), (420, 0)] {
        session.resize(w, h, 2.0).unwrap();
        assert_eq!(session.physical_size(), (420, 100));
        assert_eq!(session.viewport().scale_factor, 1.0);
    }
    session.resize(1800, 200, 2.0).unwrap();
    assert_eq!(session.viewport().width, 900.0);
}

#[test]
fn shared_signal_repaints_idle_cpu_frames_without_pointer_input() {
    use nativeview_backend_skia::gpu::SkiaCanvasRenderer;
    use nativeview_backend_skia_desktop::{ReactiveSkiaApp, session::OffscreenMode};
    use nativeview_reactive::SharedSignal;
    use nativeview_style::TypedStyle;
    use nativeview_view::Node;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

    let expanded = SharedSignal::new(false);
    let source = expanded.clone();
    let app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
        let open = source.subscribe();
        Node::new().style(move || TypedStyle::new()
            .width_px(if open.get() { 80.0 } else { 20.0 })
            .height_px(30.0)
            .bg(ColorRgba::rgb(255, 0, 0)))
    });
    let mut session = DesktopSession::new(
        app, SurfaceId::ROOT, Viewport { width: 100.0, height: 40.0, scale_factor: 1.0 },
        ColorRgba::BLACK, false,
    );
    let woken = Arc::new(AtomicBool::new(false));
    let wake = woken.clone();
    session.app_mut().install_wake_callback(Arc::new(move || wake.store(true, Ordering::Release)));
    session.set_offscreen_mode(OffscreenMode::CpuOnly);
    session.ingest_frame().unwrap();
    let renderer = SkiaCanvasRenderer::new();
    let mut pixels = vec![0; 4000];
    for open in [true, false, true, false] {
        assert!(!session.app_mut().poll_async_work());
        woken.store(false, Ordering::Release);
        expanded.set(open);
        assert!(woken.load(Ordering::Acquire));
        assert!(session.app_mut().poll_async_work());
        session.ingest_frame().unwrap();
        session.present_to_softbuffer_pixels(&renderer, &mut pixels, 100, 40, None).unwrap();
        assert_eq!(pixels[50] & 0xFF_FFFF, if open { 0xFF_0000 } else { 0 });
    }
}

#[test]
fn desktop_session_applies_initial_viewport_traits_before_frame_zero() {
    use nativeview_backend_skia_desktop::ReactiveSkiaApp;
    use nativeview_interop::traits::{use_trait, ContainerSize, SizeClass};
    use nativeview_view::Node;
    use std::cell::RefCell;
    use std::rc::Rc;

    let seen = Rc::new(RefCell::new(Vec::new()));
    let capture = Rc::clone(&seen);
    let app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
        let cs = use_trait::<ContainerSize>();
        let sc = use_trait::<SizeClass>();
        capture.borrow_mut().push((cs.width, cs.height, sc));
        Node::new()
    });
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 900.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    // Invalid viewports must not clobber the valid initial viewport.
    session.app_mut().apply_initial_viewport(
        SurfaceId::ROOT,
        Viewport { width: 0.0, height: 100.0, scale_factor: 1.0 },
    );
    session.app_mut().apply_initial_viewport(
        SurfaceId::ROOT,
        Viewport { width: f32::NAN, height: 100.0, scale_factor: 1.0 },
    );
    session.ingest_frame().unwrap();
    assert_eq!(seen.borrow().as_slice(), &[(1280.0, 900.0, SizeClass::Expanded)]);
}

#[test]
fn headless_dispatch_layout_events_delivers_dynamic_observers_scroll_seed_and_secondary_surface() {
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_backend_skia_desktop::{dispatch_layout_events, render_surface_rgba};
    use nativeview_reactive::LocalSignal;
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::Overflow;
    use nativeview_view::{Node, ReactiveSurface, TypedEventModifier};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    let secondary = SurfaceId::new(2, 0);
    let attach_signal: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let attach_slot = Rc::clone(&attach_signal);
    let settled_signal: Rc<Cell<Option<LocalSignal<u32>>>> = Rc::new(Cell::new(None));
    let settled_slot = Rc::clone(&settled_signal);

    let layout_seen = Rc::new(RefCell::new(Vec::<(SurfaceId, f32, f32)>::new()));
    let resize_seen = Rc::new(RefCell::new(Vec::<(SurfaceId, f32, f32)>::new()));
    let scroll_seen = Rc::new(RefCell::new(Vec::<(SurfaceId, f32, f32)>::new()));

    let l_log = Rc::clone(&layout_seen);
    let r_log = Rc::clone(&resize_seen);
    let s_log = Rc::clone(&scroll_seen);

    let mut surface = ReactiveSurface::new(secondary, move || {
        let attach = LocalSignal::new(false);
        let settled = LocalSignal::new(0u32);
        attach_slot.set(Some(attach));
        settled_slot.set(Some(settled));

        let l_log = Rc::clone(&l_log);
        let r_log = Rc::clone(&r_log);
        let s_log = Rc::clone(&s_log);

        Node::new()
            .width(Length::percent(100.0))
            .height(Length::percent(100.0))
            .child(
                // Fixed-size node that starts WITHOUT on_layout/on_resize and attaches them on
                // Frame 2 with zero geometry change — requires `surface.last_changes()`!
                Node::new()
                    .width(Length::points(120.0))
                    .height(Length::points(40.0))
                    .when(move || attach.get(), move || {
                        let log = Rc::clone(&l_log);
                        TypedEventModifier::<Layout> {
                            event: LayoutEvent::Layout,
                            listener: Rc::new(move |cx| {
                                log.borrow_mut().push((cx.event().surface(), cx.event().width(), cx.event().height()));
                                settled.set(1);
                            }),
                        }
                    })
                    .when(move || attach.get(), move || {
                        let log = Rc::clone(&r_log);
                        TypedEventModifier::<Layout> {
                            event: LayoutEvent::Resize,
                            listener: Rc::new(move |cx| {
                                log.borrow_mut().push((cx.event().surface(), cx.event().width(), cx.event().height()));
                            }),
                        }
                    }),
            )
            .child(
                // Scrollable container with ONLY `on_scroll` (no `on_resize`): initial scroll
                // seeding requires `surface.last_changes()` (`Scroll` table changes)!
                Node::new()
                    .style(
                        TypedStyle::col()
                            .width_px(100.0)
                            .height_px(80.0)
                            .overflow(Overflow::Scroll),
                    )
                    .on_scroll(move |cx| {
                        s_log.borrow_mut().push((
                            cx.event().surface(),
                            cx.event().width(),
                            cx.event().height(),
                        ));
                    })
                    .child(
                        Node::new().style(
                            TypedStyle::new()
                                .width_px(100.0)
                                .height_px(320.0)
                                .flex_shrink(0.0),
                        ),
                    ),
            )
    });

    let mut backend = SkiaBackend::new();

    // Frame 1: initial scroll seeding must fire with secondary SurfaceId and content height 320,
    // returning `true` because the `on_scroll` listener handled the seeded scroll event.
    render_surface_rgba(&mut surface, &mut backend, FrameId(1), 240, 200, ColorRgba::TRANSPARENT)
        .expect("frame 1");
    assert!(
        dispatch_layout_events(&mut surface, &mut backend),
        "scroll seed listener handled event so dispatch_layout_events must return true"
    );
    assert_eq!(
        scroll_seen.borrow().as_slice(),
        &[(secondary, 100.0, 320.0)],
        "Scroll container must receive initial scroll seed with secondary SurfaceId"
    );
    assert!(layout_seen.borrow().is_empty());
    assert!(resize_seen.borrow().is_empty());

    // Re-rendering without changes produces zero layout/scroll events -> returns `false`.
    render_surface_rgba(&mut surface, &mut backend, FrameId(2), 240, 200, ColorRgba::TRANSPARENT)
        .expect("frame 2 idle");
    assert!(!dispatch_layout_events(&mut surface, &mut backend));

    // Frame 3: dynamically attach on_layout + on_resize onto the unchanged 120x40 node; the
    // on_layout observer mutates `settled`, so `dispatch_layout_events` returns `true`, allowing
    // a bounded settle loop to commit the reactive update and stop once `false`.
    {
        let _enter = surface.runtime().enter();
        attach_signal.get().expect("attach signal").set(true);
    }
    let mut frame = 3u64;
    let mut passes = 0u32;
    loop {
        render_surface_rgba(&mut surface, &mut backend, FrameId(frame), 240, 200, ColorRgba::TRANSPARENT)
            .expect("settle frame");
        frame += 1;
        passes += 1;
        if !dispatch_layout_events(&mut surface, &mut backend) || passes >= 4 {
            break;
        }
    }
    assert_eq!(passes, 2, "bounded settle loop must run 1 dirty pass + 1 settled pass");
    assert_eq!(
        layout_seen.borrow().as_slice(),
        &[(secondary, 120.0, 40.0)],
        "newly attached on_layout on unchanged node must fire via surface.last_changes()"
    );
    assert_eq!(
        resize_seen.borrow().as_slice(),
        &[(secondary, 120.0, 40.0)],
        "newly attached on_resize on unchanged node must fire via surface.last_changes()"
    );
    {
        let _enter = surface.runtime().enter();
        assert_eq!(settled_signal.get().expect("settled").get(), 1);
    }
}
