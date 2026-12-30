//! Automated multi-monitor HiDPI scale transition tests (`1x → 1.25x → 1.5x → 2x → 1.25x → 1x`)
//! and frameless titlebar chrome hit-testing / `winit::window::ResizeDirection` mapping tests.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, SurfaceToken,
    ValidatedEvents,
};
use nativeview_backend_skia_desktop::physical_size::{apply_physical_size, Extent};
use nativeview_backend_skia_desktop::{
    chrome_hit_to_resize_direction, chrome_hit_to_scene_command, scale_to_x100, CoreHostServices,
    DesktopApp, DesktopHostBridge, DesktopHostError, DesktopHostEvent, DesktopSceneCommand,
    DesktopSession, LayoutEngineChoice,
};
use nativeview_engine::Viewport;
use nativeview_interop::{
    classify_window_chrome_hit, ChromeRect, PlatformOs, SurfacePresentation, TitlebarHitTestInput,
    TitlebarInsets, WindowChromeHit, WindowDescriptor, WindowManager, WindowRect,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Interaction, Layout, Visual};
use winit::keyboard::ModifiersState;
use winit::window::ResizeDirection;

type ScaleLog = Arc<Mutex<Vec<(SurfaceId, u16)>>>;

struct ScaleRecordingBridge {
    core: Arc<CoreHostServices>,
    scales: ScaleLog,
    bounds_updates: Arc<Mutex<Vec<(SurfaceId, WindowRect, f32)>>>,
}

impl ScaleRecordingBridge {
    fn new() -> (Arc<Self>, ScaleLog) {
        let scales = Arc::new(Mutex::new(Vec::new()));
        let bridge = Arc::new(Self {
            core: CoreHostServices::new(),
            scales: Arc::clone(&scales),
            bounds_updates: Arc::new(Mutex::new(Vec::new())),
        });
        (bridge, scales)
    }
}

impl DesktopHostBridge for ScaleRecordingBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn update_scale_factor_for_surface(
        &self,
        surface_id: SurfaceId,
        _token: SurfaceToken,
        scale_factor: f32,
    ) -> Option<DesktopHostEvent> {
        self.scales
            .lock()
            .expect("lock scales")
            .push((surface_id, scale_to_x100(scale_factor)));
        None
    }

    fn on_os_surface_bounds_changed(
        &self,
        surface_id: SurfaceId,
        bounds: WindowRect,
        scale_factor: f32,
    ) {
        self.bounds_updates
            .lock()
            .expect("lock bounds_updates")
            .push((surface_id, bounds, scale_factor));
    }
}

struct HitTestSceneApp {
    wire: Vec<u8>,
    emitted: bool,
    button_id: NodeId,
    button_downs: Arc<Mutex<Vec<NodeId>>>,
}

impl HitTestSceneApp {
    fn new() -> (Self, NodeId, Arc<Mutex<Vec<NodeId>>>) {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let button_id;
        {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(200.0))
                .height(Length::points(120.0));
            tx.set(NodeId::ROOT, Visual::BACKGROUND, Rgba::rgb(20, 30, 40));

            button_id = tx.create();
            tx.set_children(NodeId::ROOT, &[button_id]);
            tx.edit::<Layout>(button_id)
                .margin_left(Length::points(40.0))
                .margin_top(Length::points(30.0))
                .width(Length::points(80.0))
                .height(Length::points(40.0));
            tx.set(button_id, Visual::BACKGROUND, Rgba::rgb(230, 60, 40));
            tx.edit::<Interaction>(button_id)
                .listeners(EventSet::one(InteractionEvent::PointerDown));
            tx.commit_into(&mut changes);
        }
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        let downs = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                wire,
                emitted: false,
                button_id,
                button_downs: Arc::clone(&downs),
            },
            button_id,
            downs,
        )
    }
}

impl DesktopApp for HitTestSceneApp {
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
        let mut hit = false;
        for ev in events.iter() {
            if ev.interaction() == Some(InteractionEvent::PointerDown)
                && ev.node() == self.button_id
            {
                self.button_downs.lock().expect("lock button_downs").push(self.button_id);
                hit = true;
            }
        }
        hit
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _p: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn live_multi_dpi_transitions_preserve_logical_layout_hit_testing_and_physical_pixels() {
    let (bridge, recorded_scales) = ScaleRecordingBridge::new();
    let (app, button_id, button_downs) = HitTestSceneApp::new();
    let initial = Viewport {
        width: 200.0,
        height: 120.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new_with_bridge(
        app,
        SurfaceId::ROOT,
        initial,
        ColorRgba::rgb(0, 0, 0),
        false,
        LayoutEngineChoice::default(),
        Some(Arc::clone(&bridge) as Arc<dyn DesktopHostBridge>),
    )
    .expect("create DesktopSession");
    session.render_and_rasterize().expect("initial 1x render");

    let mut wm = WindowManager::new();
    let desc = WindowDescriptor::new("DPI Test", 200.0, 120.0)
        .with_bounds(WindowRect::new(10.0, 20.0, 200.0, 120.0));
    wm.open_window(SurfaceId::ROOT, SurfacePresentation::PrimaryWindow(desc))
        .expect("register root window");

    // Simulate dragging across 1.0x -> 1.25x (KeepLogical then Physical) -> 1.5x -> 2.0x -> 1.25x -> 1.0x.
    let transitions: &[(f32, bool)] = &[
        (1.25, false), // ScaleFactorChanged interim (KeepLogical)
        (1.25, true),  // OS Resized physical extent (250x150)
        (1.5, true),   // 300x180
        (2.0, true),   // 400x240
        (1.25, true),  // back to 125% (250x150)
        (1.0, true),   // back to 100% (200x120)
    ];

    for &(scale, use_physical) in transitions {
        let phys_w = (200.0 * scale).round() as u32;
        let phys_h = (120.0 * scale).round() as u32;
        let extent = if use_physical {
            Extent::Physical(phys_w, phys_h)
        } else {
            Extent::KeepLogical
        };

        let vp = apply_physical_size(
            &mut session,
            bridge.as_ref(),
            Some(&mut wm),
            SurfaceId::ROOT,
            extent,
            scale,
        )
        .expect("apply_physical_size");

        assert!((vp.width - 200.0).abs() < 0.01, "logical width must stay 200 at {scale}x");
        assert!((vp.height - 120.0).abs() < 0.01, "logical height must stay 120 at {scale}x");
        assert!((vp.scale_factor - scale).abs() < 1e-4, "viewport scale mismatch");
        if use_physical {
            assert_eq!(session.physical_size(), (phys_w, phys_h), "physical_size mismatch at {scale}x");
            // Force a fresh CPU rasterization and inspect physical pixel dimensions + painted color.
            session.render_and_rasterize().expect("rasterize at scale");
            let pb = session.pixel_buffer();
            assert_eq!((pb.width(), pb.height()), (phys_w, phys_h), "pixel buffer dims at {scale}x");

            let btn_px = pb.get_rgb((80.0 * scale).round() as u32, (50.0 * scale).round() as u32);
            let bg_px = pb.get_rgb((10.0 * scale).round() as u32, (10.0 * scale).round() as u32);
            assert_eq!(btn_px, Some((230, 60, 40)), "button pixel at {scale}x");
            assert_eq!(bg_px, Some((20, 30, 40)), "background pixel at {scale}x");
        } else {
            // Interim KeepLogical preserves existing physical dimensions until OS Resized arrives.
            assert_eq!(session.physical_size(), (200, 120), "interim KeepLogical preserves prior physical size");
        }

        // Logical hit-testing must hit the exact button at logical (80, 50) and miss at (10, 10).
        let before = button_downs.lock().expect("lock button_downs").len();
        let _ = session
            .handle_pointer_down_logical(10.0, 10.0, 0, ModifiersState::empty())
            .expect("pointer down miss");
        session.handle_pointer_up_logical();
        assert_eq!(
            button_downs.lock().expect("lock button_downs").len(),
            before,
            "background click must miss at {scale}x"
        );

        let _ = session
            .handle_pointer_down_logical(80.0, 50.0, 0, ModifiersState::empty())
            .expect("pointer down hit");
        session.handle_pointer_up_logical();
        assert_eq!(
            button_downs.lock().expect("lock button_downs").len(),
            before + 1,
            "button click must hit at {scale}x"
        );
        assert_eq!(
            *button_downs.lock().expect("lock button_downs").last().expect("recorded hit"),
            button_id
        );

        // WindowManager logical bounds remain invariant across DPI changes.
        let managed = wm.get(SurfaceId::ROOT).expect("managed window");
        assert!((managed.descriptor.bounds.width - 200.0).abs() < 0.01);
        assert!((managed.descriptor.bounds.height - 120.0).abs() < 0.01);
    }

    // Malformed scales (NaN, 0, negative) preserve the last valid scale factor (1.0x).
    for bad in [f32::NAN, 0.0, -2.0, f32::INFINITY] {
        let vp = apply_physical_size(
            &mut session,
            bridge.as_ref(),
            Some(&mut wm),
            SurfaceId::ROOT,
            Extent::KeepLogical,
            bad,
        )
        .expect("malformed scale degrades safely");
        assert_eq!(vp.scale_factor, 1.0);
    }

    let scales: Vec<u16> = recorded_scales
        .lock()
        .expect("lock scales")
        .iter()
        .map(|&(_, s)| s)
        .collect();
    assert_eq!(&scales[..6], &[125, 125, 150, 200, 125, 100]);
}

#[test]
fn apply_physical_size_zero_extent_early_returns_without_scale_or_bounds_desync() {
    let (bridge, recorded_scales) = ScaleRecordingBridge::new();
    let (app, _, _) = HitTestSceneApp::new();
    let initial = Viewport {
        width: 200.0,
        height: 120.0,
        scale_factor: 1.0,
    };
    let mut session = DesktopSession::new_with_bridge(
        app,
        SurfaceId::ROOT,
        initial,
        ColorRgba::rgb(0, 0, 0),
        false,
        LayoutEngineChoice::default(),
        Some(Arc::clone(&bridge) as Arc<dyn DesktopHostBridge>),
    )
    .expect("create DesktopSession");
    session.ingest_frame().expect("initial ingest");

    let mut wm = WindowManager::new();
    let desc = WindowDescriptor::new("Zero Extent Test", 200.0, 120.0)
        .with_bounds(WindowRect::new(10.0, 20.0, 200.0, 120.0));
    wm.open_window(SurfaceId::ROOT, SurfacePresentation::PrimaryWindow(desc))
        .expect("register root window");
    wm.set_bounds_with_scale(SurfaceId::ROOT, WindowRect::new(10.0, 20.0, 200.0, 120.0), 1.0)
        .expect("seed bounds");
    let _ = wm.drain_events();
    recorded_scales.lock().expect("lock scales").clear();
    bridge.bounds_updates.lock().expect("lock bounds_updates").clear();

    for zero in [Extent::Physical(0, 0), Extent::Physical(0, 120), Extent::Physical(200, 0)] {
        let vp = apply_physical_size(
            &mut session,
            bridge.as_ref(),
            Some(&mut wm),
            SurfaceId::ROOT,
            zero,
            2.0,
        )
        .expect("zero extent must succeed without error");
        assert_eq!(vp, initial, "zero extent must preserve prior viewport");
        assert_eq!(session.physical_size(), (200, 120));
        assert_eq!(session.viewport().scale_factor, 1.0);
        assert!(
            recorded_scales.lock().expect("lock scales").is_empty(),
            "zero extent must NOT broadcast scale_factor to host bridge (caused scale desync)"
        );
        assert!(wm.drain_events().is_empty(), "zero extent must NOT emit WindowManager events");
        let managed = wm.get(SurfaceId::ROOT).expect("managed window");
        assert_eq!(managed.descriptor.bounds, WindowRect::new(10.0, 20.0, 200.0, 120.0));

        // Also test the live-host `window_manager: None` path: must NOT push stale scale to bridge!
        let vp_live = apply_physical_size(
            &mut session,
            bridge.as_ref(),
            None,
            SurfaceId::ROOT,
            zero,
            2.0,
        )
        .expect("zero extent without wm");
        assert_eq!(vp_live, initial);
        assert!(
            bridge.bounds_updates.lock().expect("lock bounds_updates").is_empty(),
            "zero extent must NOT call on_os_surface_bounds_changed with desynced scale"
        );
    }
}

#[test]
fn frameless_chrome_hit_maps_exhaustively_to_winit_resize_directions() {
    let cases = [
        (WindowChromeHit::ResizeLeft, Some(ResizeDirection::West)),
        (WindowChromeHit::ResizeRight, Some(ResizeDirection::East)),
        (WindowChromeHit::ResizeTop, Some(ResizeDirection::North)),
        (WindowChromeHit::ResizeBottom, Some(ResizeDirection::South)),
        (WindowChromeHit::ResizeTopLeft, Some(ResizeDirection::NorthWest)),
        (WindowChromeHit::ResizeTopRight, Some(ResizeDirection::NorthEast)),
        (WindowChromeHit::ResizeBottomLeft, Some(ResizeDirection::SouthWest)),
        (WindowChromeHit::ResizeBottomRight, Some(ResizeDirection::SouthEast)),
        (WindowChromeHit::Caption, None),
        (WindowChromeHit::Client, None),
        (WindowChromeHit::MinimizeButton, None),
        (WindowChromeHit::MaximizeButton, None),
        (WindowChromeHit::CloseButton, None),
    ];
    for (hit, expected) in cases {
        assert_eq!(chrome_hit_to_resize_direction(hit), expected, "mismatch for {hit:?}");
    }

    let exclusions = [ChromeRect::new(300.0, 4.0, 200.0, 28.0)];
    let input = TitlebarHitTestInput {
        window_width: 1000.0,
        window_height: 700.0,
        insets: TitlebarInsets::platform_preset(PlatformOs::Windows, false),
        is_maximized: false,
        is_resizable: true,
        minimize_rect: Some(ChromeRect::new(862.0, 0.0, 46.0, 32.0)),
        maximize_rect: Some(ChromeRect::new(908.0, 0.0, 46.0, 32.0)),
        close_rect: Some(ChromeRect::new(954.0, 0.0, 46.0, 32.0)),
        interactive_exclusions: &exclusions,
    };
    assert_eq!(
        chrome_hit_to_resize_direction(classify_window_chrome_hit(1.0, 1.0, &input)),
        Some(ResizeDirection::NorthWest)
    );
    assert_eq!(
        chrome_hit_to_resize_direction(classify_window_chrome_hit(999.0, 699.0, &input)),
        Some(ResizeDirection::SouthEast)
    );
    assert_eq!(
        classify_window_chrome_hit(120.0, 16.0, &input),
        WindowChromeHit::Caption
    );
    assert_eq!(
        classify_window_chrome_hit(350.0, 16.0, &input),
        WindowChromeHit::Client
    );
    assert_eq!(
        classify_window_chrome_hit(920.0, 16.0, &input).to_win32_nchittest(),
        9 // HTMAXBUTTON for Windows 11 Snap Layouts
    );

    assert!(matches!(
        chrome_hit_to_scene_command(SurfaceId::ROOT, WindowChromeHit::Caption),
        Some(DesktopSceneCommand::StartDragWindow { surface_id }) if surface_id == SurfaceId::ROOT
    ));
    assert!(matches!(
        chrome_hit_to_scene_command(SurfaceId::ROOT, WindowChromeHit::ResizeBottomRight),
        Some(DesktopSceneCommand::StartDragResizeWindow { surface_id, hit })
            if surface_id == SurfaceId::ROOT && hit == WindowChromeHit::ResizeBottomRight
    ));
    for ignored in [
        WindowChromeHit::Client,
        WindowChromeHit::MinimizeButton,
        WindowChromeHit::MaximizeButton,
        WindowChromeHit::CloseButton,
    ] {
        assert!(chrome_hit_to_scene_command(SurfaceId::ROOT, ignored).is_none());
    }
}
