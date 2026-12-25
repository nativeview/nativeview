//! Multi-monitor live HiDPI per-window isolation, fractional scale (`1.0x <-> 1.25x <-> 1.5x <-> 2.0x`),
//! hit-test, IME physical cursor rect, AccessKit bounds, and SVG plugin cache tests for `skia-shell`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use accesskit::NodeId as A11yNodeId;
use nativeview_abi::{
    ColorRgba, ContrastLevel, FrameId, InteractionEvent, NodeId, SurfaceId, SurfaceToken,
    ValidatedEvents,
};
use nativeview_accessibility::AccessKitTreeBridge;
use nativeview_engine::{Viewport, WakeBridge};
use nativeview_host_services::{MemoryHostServices, ServiceSlots};
use nativeview_interop::{SurfacePresentation, WindowDescriptor};
use nv_runtime::direct::{next_global_reload_gen, DirectSurfaceBinding};
use nativeview_canvas::{Canvas, DrawList};
use nv_runtime::direct::DirectDrainScratch;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_system_env::{
    ColorScheme, LocaleSnapshot, MemorySystemEnv, SystemEnvService, TextDirection, ThemeSnapshot,
    EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, FlexDirection, Interaction, Layout,
};
use nativeview_text_input::{TextInput, TextInputEvent};
use winit::window::Theme as WinitTheme;

use super::services_tests::DIRECT_REGISTRY_TEST_LOCK;
use super::multi_window::HeadlessMultiWindowHost;
use super::physical_size::SCALE_RECONCILE_GRACE_REDRAWS;
use super::{DesktopApp, DesktopHostError, DesktopHostEvent, DesktopSession, DesktopSessionTestExt};
use crate::services::SkiaHostServices;

struct HiDpiTestApp {
    initial_frame: Vec<u8>,
    delta_empty: Vec<u8>,
    initial_sent: bool,
    btn_id: NodeId,
    press_count: Arc<AtomicU32>,
    received_themes: Arc<Mutex<Vec<ThemeSnapshot>>>,
    direct_binding: Option<DirectSurfaceBinding>,
}

struct HiDpiFixture {
    app: HiDpiTestApp,
    press_count: Arc<AtomicU32>,
    received_themes: Arc<Mutex<Vec<ThemeSnapshot>>>,
    btn_id: NodeId,
    input_id: NodeId,
}

impl HiDpiFixture {
    fn new(surface_id: SurfaceId) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (btn_id, input_id) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(320.0))
                .height(Length::points(220.0))
                .flex_direction(FlexDirection::Column);

            let btn = tx.create();
            tx.edit::<Layout>(btn)
                .width(Length::points(120.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            tx.edit::<Accessibility>(btn)
                .role(Some(AriaRole::Button))
                .label("Action");
            tx.edit::<Interaction>(btn)
                .listen(InteractionEvent::Press)
                .focusable(true);

            let input = tx.create();
            tx.edit::<Layout>(input)
                .width(Length::points(200.0))
                .height(Length::points(32.0))
                .flex_shrink(0.0);
            tx.edit::<Accessibility>(input).label("Query");
            tx.edit::<TextInput>(input)
                .value("hello")
                .listen(TextInputEvent::Change);
            tx.edit::<Interaction>(input)
                .focusable(true)
                .captures_text_keys(true)
                .listen(InteractionEvent::Focus)
                .listen(InteractionEvent::Blur);

            let canvas = tx.create();
            tx.edit::<Layout>(canvas)
                .width(Length::points(40.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            let dl = DrawList::record(|p| {
                p.fill_rect(0.0, 0.0, 40.0, 40.0, ColorRgba::rgb(0x22, 0xCC, 0x66));
            });
            tx.edit::<Canvas>(canvas).draw_list_ephemeral(&dl);

            tx.set_children(NodeId::ROOT, &[btn, input, canvas]);
            tx.commit_into(&mut changes);
            (btn, input)
        };
        let mut encoder = WireEncoder::default();
        let mut initial_frame = Vec::new();
        encoder.encode_full(&store, &mut initial_frame);
        let mut delta_empty = Vec::new();
        encoder.encode(&store, &ChangeSet::default(), &mut delta_empty);

        let token = SurfaceToken::new(surface_id, next_global_reload_gen());
        let (direct_binding, _) = DirectSurfaceBinding::new(token, Arc::new(WakeBridge::new()));

        let press_count = Arc::new(AtomicU32::new(0));
        let received_themes = Arc::new(Mutex::new(Vec::new()));
        let app = HiDpiTestApp {
            initial_frame,
            delta_empty,
            initial_sent: false,
            btn_id,
            press_count: Arc::clone(&press_count),
            received_themes: Arc::clone(&received_themes),
            direct_binding: Some(direct_binding),
        };
        Self {
            app,
            press_count,
            received_themes,
            btn_id,
            input_id,
        }
    }
}

impl HiDpiTestApp {
    fn drain_direct_themes(&self) -> Vec<ThemeSnapshot> {
        let Some(binding) = &self.direct_binding else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut scratch = DirectDrainScratch::default();
        let _ = binding.queue().drain_with(
            &mut scratch,
            &mut out,
            |_, _, _, _| false,
            |out, svc, ev_id, _flags, payload| {
                if svc == NV_MOD_SYSTEM_ENV_SERVICE_ID
                    && ev_id == EVENT_THEME_CHANGED
                    && let Ok(snap) = ThemeSnapshot::from_repr_c_bytes(payload)
                {
                    out.push(snap);
                }
                true
            },
        );
        out
    }
}

impl DesktopApp for HiDpiTestApp {
    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.initial_sent {
            self.initial_sent = true;
            &self.initial_frame
        } else {
            &self.delta_empty
        }
    }

    fn dispatch_events(&mut self, batch: ValidatedEvents<'_>) -> bool {
        let mut changed = false;
        for ev in batch.iter() {
            if ev.node() == self.btn_id && ev.interaction() == Some(InteractionEvent::Press) {
                self.press_count.fetch_add(1, Ordering::Relaxed);
                changed = true;
            }
        }
        changed
    }

    fn apply_hot_patch(&mut self, _patch_bytes: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _dylib_path: &Path, _surface_id: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }

    fn generation(&self) -> u64 {
        1
    }

    fn direct_surface_token(&self) -> SurfaceToken {
        self.direct_binding
            .as_ref()
            .map_or(SurfaceToken::NULL, DirectSurfaceBinding::token)
    }

    fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool {
        if let DesktopHostEvent::DirectEvent {
            service_id,
            event_id,
            payload,
            ..
        } = event
            && *service_id == nativeview_system_env::NV_MOD_SYSTEM_ENV_SERVICE_ID
            && *event_id == nativeview_system_env::EVENT_THEME_CHANGED
            && let Ok(theme) = ThemeSnapshot::from_repr_c_bytes(payload)
        {
            self.received_themes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(theme);
            true
        } else {
            false
        }
    }
}

fn make_services_with_env() -> (Arc<MemorySystemEnv>, Arc<SkiaHostServices>) {
    let mem = Arc::new(MemoryHostServices::new());
    let sys_env = Arc::new(MemorySystemEnv::with_initial(
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x3B82_F6FF,
            font_scale_x1000: 1000,
            scale_factor_x100: 100,
        },
        LocaleSnapshot {
            tag: "en-US".into(),
            language: "en".into(),
            region: "US".into(),
            text_direction: TextDirection::Ltr,
            uses_24h_clock: false,
            timezone: "UTC".into(),
        },
    ));
    let slots = ServiceSlots::builder()
        .set_value(SystemEnvService::new(Arc::clone(&sys_env)))
        .build();
    let services = SkiaHostServices::with_slots_and_provider(slots, mem);
    (sys_env, services)
}

#[test]
fn multi_window_fractional_hidpi_isolates_siblings_hit_test_ime_and_a11y() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (sys_env, services) = make_services_with_env();
    let mut host = HeadlessMultiWindowHost::<u32, HiDpiTestApp>::with_host_services(Arc::clone(&services));

    let sid_a = SurfaceId::from_raw(101).unwrap();
    let sid_b = SurfaceId::from_raw(102).unwrap();

    let HiDpiFixture {
        app: app_a,
        press_count: clicks_a,
        received_themes: themes_a,
        btn_id: btn_a,
        input_id: input_a,
    } = HiDpiFixture::new(sid_a);
    let HiDpiFixture {
        app: app_b,
        press_count: clicks_b,
        received_themes: themes_b,
        btn_id: btn_b,
        input_id: _input_b,
    } = HiDpiFixture::new(sid_b);

    let session_a = DesktopSession::new(
        app_a,
        sid_a,
        Viewport { width: 320.0, height: 220.0, scale_factor: 1.0 },
        ColorRgba::BLACK,
        false,
    );
    let session_b = DesktopSession::new(
        app_b,
        sid_b,
        Viewport { width: 320.0, height: 220.0, scale_factor: 2.0 },
        ColorRgba::BLACK,
        false,
    );

    let _h_a = host
        .open_window(
            1,
            sid_a,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Win A", 320.0, 220.0)),
            session_a,
        )
        .expect("open window A");
    let _h_b = host
        .open_window(
            2,
            sid_b,
            SurfacePresentation::SecondaryWindow {
                parent: Some(sid_a),
                modal: false,
                descriptor: WindowDescriptor::new("Win B", 320.0, 220.0),
            },
            session_b,
        )
        .expect("open window B");

    // Initial direct event hub delivery must preserve each window's distinct scale factor.
    let init_a = host.window(1).unwrap().session.app().drain_direct_themes();
    let init_b = host.window(2).unwrap().session.app().drain_direct_themes();
    assert_eq!(init_a.last().map(|t| t.scale_factor_x100), Some(100));
    assert_eq!(init_b.last().map(|t| t.scale_factor_x100), Some(200));

    // Focus the text input on Window A so `ime_cursor_rect_physical()` is active at every scale.
    assert!(host.route_click(1, 50.0, 56.0).expect("focus input A"));
    assert_eq!(host.window(1).unwrap().session.focused_node(), Some(input_a));
    let base_ime_1x = host
        .window(1)
        .unwrap()
        .session
        .ime_cursor_rect_physical()
        .expect("baseline 1.0x IME cursor rect active on focused input");
    assert!(base_ime_1x.height > 0.0 && base_ime_1x.y >= 40.0);

    // Activate AccessKit bridge on Window A and capture logical button bounds at 1.0x.
    let mut a11y_a = AccessKitTreeBridge::new();
    a11y_a.activate();
    let full_a11y = host
        .window_mut(1)
        .unwrap()
        .session
        .build_a11y_full_tree(&mut a11y_a, "Win A");
    let root_a11y_id: A11yNodeId = a11y_a.encode_store_node_id(NodeId::ROOT);
    let btn_a11y_id: A11yNodeId = a11y_a.encode_store_node_id(btn_a);
    let init_nodes: HashMap<_, _> = full_a11y.nodes.into_iter().collect();
    let logical_btn_bounds = init_nodes
        .get(&btn_a11y_id)
        .and_then(|n| n.bounds())
        .expect("initial button logical bounds present");
    assert!(((logical_btn_bounds.x1 - logical_btn_bounds.x0) - 120.0).abs() <= 1.0);
    assert!(((logical_btn_bounds.y1 - logical_btn_bounds.y0) - 40.0).abs() <= 1.0);

    // Clear initial theme logs before stepping through fractional scales on Window A.
    themes_a.lock().unwrap().clear();
    themes_b.lock().unwrap().clear();

    // Sweep Window A through 1.25x -> 1.5x -> 2.0x -> 1.25x -> 1.0x.
    // First send `ScaleFactorChanged` WITHOUT physical size change (winit 0.30 pre-Resized order),
    // verify interim scale/IME/a11y, then send `Resized` with OS-scaled physical dimensions.
    let mut expected_clicks = 0u32;
    for &(scale, expected_x100) in &[(1.25f32, 125u16), (1.5, 150), (2.0, 200), (1.25, 125), (1.0, 100)] {
        let b_theme_count_before = themes_b.lock().unwrap().len();

        // Phase 1: ScaleFactorChanged arrives BEFORE Resized (physical size unchanged yet).
        assert!(host
            .route_scale_factor_changed(1, scale, None)
            .expect("route_scale_factor_changed"));

        let win_a = host.window(1).unwrap();
        assert!((win_a.session.viewport().scale_factor - scale).abs() < 1e-4);
        assert!((win_a.session.viewport().width - 320.0).abs() < 1e-3);
        assert!((win_a.session.viewport().height - 220.0).abs() < 1e-3);

        // Window B MUST stay completely untouched at 2.0x (zero sibling scale clobber!).
        let win_b = host.window(2).unwrap();
        assert!((win_b.session.viewport().scale_factor - 2.0).abs() < 1e-4);
        assert_eq!(themes_b.lock().unwrap().len(), b_theme_count_before);
        assert!(
            win_b.session.app().drain_direct_themes().is_empty(),
            "Window A scale change must NEVER leak DirectEventHub theme events into Window B"
        );
        let direct_a = win_a.session.app().drain_direct_themes();
        assert_eq!(
            direct_a.last().map(|t| t.scale_factor_x100),
            Some(expected_x100),
            "Window A must receive its own per-window SurfaceToken theme event"
        );
        assert_eq!(services.theme_for_surface(sid_a, 1.0).scale_factor_x100, expected_x100);
        assert_eq!(services.theme_for_surface(sid_b, 1.0).scale_factor_x100, 200);

        // Interim IME physical cursor rect must scale cleanly by `scale` BEFORE `Resized`.
        let ime_pre = win_a
            .session
            .ime_cursor_rect_physical()
            .expect("IME cursor rect active on focused input");
        assert!(
            (ime_pre.y - base_ime_1x.y * scale).abs() <= 1.5,
            "interim IME y={} should match base_y({}) * {} = {}",
            ime_pre.y,
            base_ime_1x.y,
            scale,
            base_ime_1x.y * scale
        );
        assert!(
            (ime_pre.height - base_ime_1x.height * scale).abs() <= 1.5,
            "interim IME h={} should match base_h({}) * {} = {}",
            ime_pre.height,
            base_ime_1x.height,
            scale,
            base_ime_1x.height * scale
        );

        // Phase 2: OS emits `Resized` with native DPI-scaled physical dimensions.
        let phys_w = (320.0 * scale).round() as u32;
        let phys_h = (220.0 * scale).round() as u32;
        assert!(host
            .route_resize(1, phys_w, phys_h, scale)
            .expect("route_resize"));
        assert_eq!(host.window(1).unwrap().session.physical_size(), (phys_w, phys_h));

        // AccessKit updates the O(1) root `Affine::scale(scale)` transform so all descendant
        // bounds scale cleanly into physical screen coordinates without rebuilding the full tree.
        let a11y_update = host
            .window_mut(1)
            .unwrap()
            .session
            .sync_a11y_incremental(&mut a11y_a, "Win A", false)
            .expect("a11y incremental sync after scale change");
        let by_id: HashMap<_, _> = a11y_update.nodes.into_iter().collect();
        let root_node = by_id
            .get(&root_a11y_id)
            .expect("root node updated in AccessKit scale sync");
        let applied_scale = root_node
            .transform()
            .map_or(1.0, |tf| tf.as_coeffs()[0] as f32);
        assert!(
            (applied_scale - scale).abs() <= 1e-4,
            "AccessKit root Affine scale at {scale}x: got {applied_scale}"
        );
        let phys_btn_w = (logical_btn_bounds.x1 - logical_btn_bounds.x0) as f32 * applied_scale;
        let phys_btn_h = (logical_btn_bounds.y1 - logical_btn_bounds.y0) as f32 * applied_scale;
        assert!((phys_btn_w - 120.0 * scale).abs() <= 1.5);
        assert!((phys_btn_h - 40.0 * scale).abs() <= 1.5);

        // Verify rasterized canvas green pixels cover the scaled physical footprint (40x40 * scale)
        // at y = 72 * scale (below 40px button + 32px input).
        let buf = host.window(1).unwrap().session.pixel_buffer();
        let expected_side = (40.0 * scale).round() as usize;
        let expected_area = expected_side * expected_side;
        let green_pixels = buf
            .pixels()
            .iter()
            .filter(|&&argb| {
                let r = ((argb >> 16) & 0xFF) as u8;
                let g = ((argb >> 8) & 0xFF) as u8;
                let b = (argb & 0xFF) as u8;
                g > 180 && r < 80 && b < 140
            })
            .count();
        assert!(
            (green_pixels as isize - expected_area as isize).unsigned_abs() <= expected_side * 4,
            "Canvas physical rasterized area at {scale}x: got {green_pixels} px, expected ~{expected_area} px ({expected_side}x{expected_side})"
        );

        // Hit-test click at logical button center (60, 20) succeeds at every fractional scale.
        assert!(host.route_click(1, 60.0, 20.0).expect("click btn A"));
        expected_clicks += 1;
        assert_eq!(clicks_a.load(Ordering::Relaxed), expected_clicks);
        // Re-focus input for next scale step's IME check.
        assert!(host.route_click(1, 50.0, 56.0).expect("refocus input A"));
    }

    // Window B click still works cleanly at its untouched 2.0x scale.
    assert!(host.route_click(2, 60.0, 20.0).expect("click btn B"));
    assert_eq!(clicks_b.load(Ordering::Relaxed), 1);

    // Global `ThemeChanged` + `Focused(true)` OS refresh must update shared OS fields on BOTH
    // windows while preserving Window A's 1.25x and Window B's 2.0x scales!
    assert!(host.route_scale_factor_changed(1, 1.25, Some((400, 275))).unwrap());
    let _ = host.window(1).unwrap().session.app().drain_direct_themes();
    let _ = host.window(2).unwrap().session.app().drain_direct_themes();

    host.simulate_theme_change(WinitTheme::Dark);
    let a_dark = host.window(1).unwrap().session.app().drain_direct_themes();
    let b_dark = host.window(2).unwrap().session.app().drain_direct_themes();
    assert_eq!(a_dark.last().map(|t| (t.color_scheme, t.scale_factor_x100)), Some((Some(ColorScheme::Dark), 125)));
    assert_eq!(b_dark.last().map(|t| (t.color_scheme, t.scale_factor_x100)), Some((Some(ColorScheme::Dark), 200)));

    // Simulate OS high-contrast + font-scale change on focus regain.
    let mut os_theme = sys_env.theme();
    os_theme.contrast = ContrastLevel::High;
    os_theme.font_scale_x1000 = 1500;
    sys_env.set_theme(os_theme);
    assert!(host.simulate_focus_os_theme_refresh());

    let a_focus = host.window(1).unwrap().session.app().drain_direct_themes();
    let b_focus = host.window(2).unwrap().session.app().drain_direct_themes();
    assert_eq!(
        a_focus.last().map(|t| (t.contrast, t.font_scale_x1000, t.scale_factor_x100)),
        Some((ContrastLevel::High, 1500, 125))
    );
    assert_eq!(
        b_focus.last().map(|t| (t.contrast, t.font_scale_x1000, t.scale_factor_x100)),
        Some((ContrastLevel::High, 1500, 200))
    );

    // Closing Window A drops its per-window scale entry cleanly without disturbing Window B.
    let _ = btn_b;
    let outcome = host.handle_close_requested(1).expect("close window A");
    assert!(!outcome.vetoed);
    assert_eq!(services.theme_for_surface(sid_b, 1.0).scale_factor_x100, 200);
}

#[test]
fn fixed_physical_size_scale_factor_change_reconciles_viewport_on_redraw_without_resized() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (_sys_env, services) = make_services_with_env();
    let mut host =
        HeadlessMultiWindowHost::<u32, HiDpiTestApp>::with_host_services(Arc::clone(&services));

    let sid = SurfaceId::from_raw(201).unwrap();
    let HiDpiFixture {
        app,
        press_count: clicks,
        ..
    } = HiDpiFixture::new(sid);
    let session = DesktopSession::new(
        app,
        sid,
        Viewport {
            width: 1920.0,
            height: 1080.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    let handle = host
        .open_window(
            1,
            sid,
            SurfacePresentation::PrimaryWindow(WindowDescriptor::new("Maximized", 1920.0, 1080.0)),
            session,
        )
        .expect("open maximized window");
    assert_eq!(host.window(1).unwrap().session.physical_size(), (1920, 1080));

    // Case 1: Maximized/fullscreen/tiled window changes display scale 1.0x -> 1.5x with unchanged
    // physical extent (1920x1080) and NO follow-up `WindowEvent::Resized`.
    assert!(host
        .route_scale_factor_changed(1, 1.5, None)
        .expect("ScaleFactorChanged without physical resize"));
    assert!(
        host.scale_reconcile_pending(1),
        "unchanged-physical ScaleFactorChanged must arm ScaleReconcile"
    );

    // Grace redraw(s): X11 may still deliver `Resized`, so the logical viewport must not reflow
    // to `old_physical / new_scale` yet.
    for _ in 0..SCALE_RECONCILE_GRACE_REDRAWS {
        assert!(!host
            .route_redraw_requested(1, (1920, 1080), 1.5)
            .expect("grace RedrawRequested"));
        let vp = host.window(1).unwrap().session.viewport();
        assert!((vp.width - 1920.0).abs() < 1e-3, "grace redraw reflowed to {}", vp.width);
    }

    // Next RedrawRequested reconciles logical viewport to 1920/1.5 x 1080/1.5 = 1280x720 so
    // `viewport * scale == physical_size` with zero clipping or coordinate desync.
    assert!(host
        .route_redraw_requested(1, (1920, 1080), 1.5)
        .expect("RedrawRequested reconciles fixed-physical-size window"));
    assert!(!host.scale_reconcile_pending(1));
    let win = host.window(1).unwrap();
    assert_eq!(win.session.physical_size(), (1920, 1080));
    let vp = win.session.viewport();
    assert!((vp.scale_factor - 1.5).abs() < 1e-4);
    assert!((vp.width - 1280.0).abs() < 1e-3, "got logical width {}", vp.width);
    assert!((vp.height - 720.0).abs() < 1e-3, "got logical height {}", vp.height);
    let wm_bounds = host.window_manager().get(handle).unwrap().descriptor.bounds;
    assert!((wm_bounds.width - 1280.0).abs() < 1e-3);
    assert!((wm_bounds.height - 720.0).abs() < 1e-3);
    assert!(host.route_click(1, 60.0, 20.0).expect("click after reconcile"));
    assert_eq!(clicks.load(Ordering::Relaxed), 1);

    // A subsequent RedrawRequested MUST be a no-op (zero spurious reflow).
    assert!(!host
        .route_redraw_requested(1, (1920, 1080), 1.5)
        .expect("second RedrawRequested is a no-op"));

    // Case 2 (X11 ordering): `RedrawRequested` runs BEFORE the asynchronous `Resized`. The
    // grace redraw must not reflow at the stale extent; `Resized` then settles and disarms.
    assert!(host
        .route_scale_factor_changed(1, 2.0, None)
        .expect("ScaleFactorChanged to 2.0x"));
    assert!(host.scale_reconcile_pending(1));
    assert!(!host
        .route_redraw_requested(1, (1920, 1080), 2.0)
        .expect("early RedrawRequested before X11 Resized"));
    let vp = host.window(1).unwrap().session.viewport();
    assert!(
        (vp.width - 1280.0).abs() < 1e-3,
        "redraw before Resized must keep the logical viewport, got {}",
        vp.width
    );
    assert!(host
        .route_resize(1, 2560, 1440, 2.0)
        .expect("Resized clears ScaleReconcile"));
    assert!(!host.scale_reconcile_pending(1));
    for _ in 0..=SCALE_RECONCILE_GRACE_REDRAWS {
        assert!(!host
            .route_redraw_requested(1, (2560, 1440), 2.0)
            .expect("RedrawRequested after Resized does zero redundant reflow"));
    }
    let vp = host.window(1).unwrap().session.viewport();
    assert!((vp.width - 1280.0).abs() < 1e-3 && (vp.height - 720.0).abs() < 1e-3);
}
