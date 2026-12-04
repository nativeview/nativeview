//! Adaptive Light / Dark / High-Contrast theme tests for `nativeview-example-camera-demo`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, ColorScheme, ContrastLevel, EventBatchBuf, FrameId, NvModStatus, SurfaceId,
    SurfaceToken, TimestampUs,
};
use nativeview_engine::{NvApp, WakeBridge};
use nativeview_system_env::{
    MemorySystemEnv, NvModSystemEnvHostOps, RawThemeSnapshot, ThemeSnapshot,
    box_system_env_backend_host_ops, emit_system_env_theme_changed,
};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{TextContent, Typography, Visual};
use nativeview_ui::{AppBrand, Appearance, Theme, ThemeConfig, ThemeMode};
use nv_runtime::direct::{
    DirectDrainScratch, DirectSurfaceBinding, next_global_reload_gen, nv_runtime_direct_event_sink,
};

use nativeview_camera_demo::{CameraDemoNvApp, create_camera_demo_app};

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct RegisteredSysEnv(nativeview_abi::OwnedHostOps<NvModSystemEnvHostOps>);

impl RegisteredSysEnv {
    fn new(sys_env: Arc<MemorySystemEnv>) -> Self {
        let ops = box_system_env_backend_host_ops(sys_env as _);
        assert!(ops.register_global().is_ok());
        Self(ops)
    }
}

impl Drop for RegisteredSysEnv {
    fn drop(&mut self) {
        self.0.unregister_global();
    }
}

fn drain_and_render(
    app: &mut CameraDemoNvApp,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
    frame: &mut u64,
) {
    let _ = binding.queue().drain_with(
        scratch,
        app,
        |a, req_id, status, payload| a.dispatch_direct_completion(req_id, status, payload),
        |a, svc_id, ev_id, flags, payload| a.dispatch_direct_event(svc_id, ev_id, flags, payload),
    );
    *frame += 1;
    let _ = app.render(FrameId(*frame));
}

fn press_button(
    app: &mut CameraDemoNvApp,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
    frame: &mut u64,
    test_id: &str,
) {
    let node_id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("expected node with test_id");
    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::ROOT,
        node_id,
        TimestampUs(*frame * 16_000),
        4.0,
        4.0,
    );
    assert!(
        app.dispatch_events(batch.as_validated()),
        "expected press on '{test_id}' to be handled"
    );
    drain_and_render(app, binding, scratch, frame);
}

fn root_canvas_bg(app: &CameraDemoNvApp) -> ColorRgba {
    let store = app.surface().store();
    let node = store
        .get_by_test_id("cam-demo-root")
        .expect("cam-demo-root must exist");
    store
        .try_row::<Visual>(node)
        .expect("cam-demo-root Visual row must exist")
        .background()
        .into()
}

fn title_color(app: &CameraDemoNvApp) -> ColorRgba {
    let store = app.surface().store();
    let node = store
        .get_by_test_id("cam-app-title")
        .expect("cam-app-title must exist");
    store
        .try_row::<Typography>(node)
        .expect("cam-app-title Typography row must exist")
        .color()
        .into()
}

fn title_font_size(app: &CameraDemoNvApp) -> f32 {
    let store = app.surface().store();
    let node = store
        .get_by_test_id("cam-app-title")
        .expect("cam-app-title must exist");
    store
        .try_row::<Typography>(node)
        .expect("cam-app-title Typography row must exist")
        .font_size()
}

fn button_label(app: &CameraDemoNvApp, test_id: &str) -> String {
    let store = app.surface().store();
    let node = store.get_by_test_id(test_id).expect("button must exist");
    let mut out = String::new();
    let mut stack = vec![node];
    while let Some(cur) = stack.pop() {
        if let Some(row) = store.try_row::<TextContent>(cur) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(row.text());
        }
        for &child in store.children(cur).iter().rev() {
            stack.push(child);
        }
    }
    out
}

#[test]
fn camera_demo_follows_os_light_dark_high_contrast_and_supports_manual_toggle() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sink = nv_runtime_direct_event_sink();
    let sys_env = Arc::new(MemorySystemEnv::with_initial(
        ThemeSnapshot {
            color_scheme: Some(ColorScheme::Light),
            contrast: ContrastLevel::Standard,
            ..ThemeSnapshot::default()
        },
        nativeview_system_env::LocaleSnapshot::default(),
    ));
    let _ops = RegisteredSysEnv::new(Arc::clone(&sys_env));

    let surface_token = SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen());
    let (binding, _) = DirectSurfaceBinding::new(surface_token, Arc::new(WakeBridge::new()));
    let mut scratch = DirectDrainScratch::default();
    let mut frame = 1u64;

    let mut app = create_camera_demo_app(SurfaceId::ROOT);
    app.bind_direct_host(Some(binding.env()));
    let _ = app.render(FrameId(frame));

    // Initial hydration under OS Light mode: light canvas + dark primary text, Theme: Auto.
    assert_eq!(button_label(&app, "cam-btn-theme-mode"), "Theme: Auto");
    assert_eq!(root_canvas_bg(&app), Theme::LIGHT.surface.canvas);
    assert_eq!(title_color(&app), Theme::LIGHT.text.primary);

    // Live OS switch to Dark mode via EVENT_THEME_CHANGED updates both canvas and title.
    let dark_snap = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::Standard,
        ..ThemeSnapshot::default()
    };
    sys_env.set_theme(dark_snap);
    assert_eq!(
        emit_system_env_theme_changed(sink, SurfaceToken::NULL, RawThemeSnapshot::from(dark_snap)),
        NvModStatus::Ok
    );
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert_eq!(root_canvas_bg(&app), Theme::DARK.surface.canvas);
    assert_eq!(title_color(&app), Theme::DARK.text.primary);

    // Live OS High-Contrast Dark update resolves the high-contrast preset.
    let hc_dark = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        ..ThemeSnapshot::default()
    };
    sys_env.set_theme(hc_dark);
    assert_eq!(
        emit_system_env_theme_changed(sink, SurfaceToken::NULL, RawThemeSnapshot::from(hc_dark)),
        NvModStatus::Ok
    );
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    let expected_hc_dark = ThemeConfig::new(AppBrand::Default).resolve(Appearance {
        scheme: ColorScheme::Dark,
        contrast: ContrastLevel::High,
    });
    assert_eq!(root_canvas_bg(&app), expected_hc_dark.surface.canvas);
    assert_eq!(title_color(&app), expected_hc_dark.text.primary);

    // Manual Theme button cycles Auto -> Light -> Dark -> Auto while honoring OS contrast.
    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-theme-mode",
    );
    assert_eq!(button_label(&app, "cam-btn-theme-mode"), "Theme: Light");
    let expected_hc_light = ThemeConfig {
        mode: ThemeMode::Light,
        ..ThemeConfig::new(AppBrand::Default)
    }
    .resolve(Appearance {
        scheme: ColorScheme::Dark,
        contrast: ContrastLevel::High,
    });
    assert_eq!(root_canvas_bg(&app), expected_hc_light.surface.canvas);
    assert_eq!(title_color(&app), expected_hc_light.text.primary);

    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-theme-mode",
    );
    assert_eq!(button_label(&app, "cam-btn-theme-mode"), "Theme: Dark");
    assert_eq!(root_canvas_bg(&app), expected_hc_dark.surface.canvas);

    press_button(
        &mut app,
        &binding,
        &mut scratch,
        &mut frame,
        "cam-btn-theme-mode",
    );
    assert_eq!(button_label(&app, "cam-btn-theme-mode"), "Theme: Auto");

    // Switching OS back to Standard Light returns cleanly to Theme::LIGHT.
    let light_snap = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        contrast: ContrastLevel::Standard,
        ..ThemeSnapshot::default()
    };
    sys_env.set_theme(light_snap);
    assert_eq!(
        emit_system_env_theme_changed(sink, SurfaceToken::NULL, RawThemeSnapshot::from(light_snap)),
        NvModStatus::Ok
    );
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert_eq!(root_canvas_bg(&app), Theme::LIGHT.surface.canvas);
    assert_eq!(title_color(&app), Theme::LIGHT.text.primary);

    // Dynamic Type (`font_scale_x1000 = 1500` => 1.5x) propagates through `TextScale` trait.
    let base_title_size = title_font_size(&app);
    let scaled_snap = ThemeSnapshot {
        color_scheme: None, // Unspecified: must fall back to TraitStore rather than flipping to Light/Dark!
        contrast: ContrastLevel::Standard,
        font_scale_x1000: 1500,
        ..ThemeSnapshot::default()
    };
    app.runtime_app()
        .traits()
        .set::<ColorScheme>(ColorScheme::Dark);
    sys_env.set_theme(scaled_snap);
    assert_eq!(
        emit_system_env_theme_changed(
            sink,
            SurfaceToken::NULL,
            RawThemeSnapshot::from(scaled_snap)
        ),
        NvModStatus::Ok
    );
    drain_and_render(&mut app, &binding, &mut scratch, &mut frame);
    assert_eq!(
        root_canvas_bg(&app),
        Theme::DARK.surface.canvas,
        "RawColorScheme::Unspecified must defer to live TraitStore<ColorScheme>"
    );
    assert!(
        title_font_size(&app) > base_title_size * 1.25,
        "expected scaled title size > {:.2}, got {:.2}",
        base_title_size * 1.25,
        title_font_size(&app)
    );

    // Unbinding the host resets `TextScale` and falls back to TraitStore<ColorScheme>.
    app.runtime_app()
        .traits()
        .set::<ColorScheme>(ColorScheme::Light);
    app.bind_direct_host(None);
    frame += 1;
    let _ = app.render(FrameId(frame));
    assert_eq!(root_canvas_bg(&app), Theme::LIGHT.surface.canvas);
    assert!((title_font_size(&app) - base_title_size).abs() < 0.05);
}

#[test]
fn camera_demo_without_system_env_falls_back_to_light_trait_not_forced_dark() {
    let mut app = create_camera_demo_app(SurfaceId::ROOT);
    let _ = app.render(FrameId(1));
    assert_eq!(root_canvas_bg(&app), Theme::LIGHT.surface.canvas);
    assert_eq!(title_color(&app), Theme::LIGHT.text.primary);
}
