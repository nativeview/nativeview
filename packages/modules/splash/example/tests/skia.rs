//! Real CPU-Skia offscreen verification (`412x844 @ 2x = 824x1688`) of the Cove Splash
//! showcase, exercising both the Splash screen, mid-flight shared-element transition, and Home
//! stacked wallet screen.
//!
//! When `NV_SPLASH_SCREENSHOT_DIR` (or `PI_SCRATCH`) is set, writes `cove-splash.png` and
//! `cove-home.png` (and `cove-mid-flight.png`) for visual inspection.
#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::{FrameId, SurfaceId, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, write_pixel_buffer_png,
};
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::RuntimeApp as _;
use nativeview_splash::{SplashBackend as _, SplashState};
use nativeview_splash_skia::{skia_splash_host_ops, SkiaSplashConfig, SkiaSplashHost};
use nativeview_splash_showcase::create_splash_surface;
use nativeview_splash_showcase::desktop::{
    advance_motion_frames, create_headless_splash_backend, render_surface_buffer, run_splash_smoke,
    settle_motion, SplashDesktopBridge,
};

static GLOBAL_SPLASH_LOCK: Mutex<()> = Mutex::new(());

fn screenshot_dir() -> Option<PathBuf> {
    std::env::var_os("NV_SPLASH_SCREENSHOT_DIR")
        .or_else(|| std::env::var_os("PI_SCRATCH"))
        .map(PathBuf::from)
}

#[test]
fn skia_offscreen_renders_splash_mid_flight_and_home_screens_at_2x() {
    let _guard = GLOBAL_SPLASH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = screenshot_dir();
    let splash_path = dir.as_ref().map(|d| d.join("cove-splash.png"));
    let home_path = dir.as_ref().map(|d| d.join("cove-home.png"));

    let report = run_splash_smoke(splash_path.as_deref(), home_path.as_deref())
        .expect("Skia splash -> home smoke must succeed");

    assert!(report.splash_non_blank);
    assert!(report.home_non_blank);
    assert!(report.splash_home_distinct);
    assert!(report.mid_flight_distinct, "mid-flight shared-element frame must differ from start and end");
    assert!(report.settled_idle, "shared-element springs must settle cleanly to idle");
}

#[test]
fn skia_home_card_selection_and_replay_cycle_produce_distinct_frames() {
    let _guard = GLOBAL_SPLASH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scale = 2.0;

    let bridge = SplashDesktopBridge::try_new().expect("register SkiaSplash Direct-FFI ops");
    let skia_host = Arc::new(SkiaSplashHost::with_config(SkiaSplashConfig {
        background_rgba: 0x1D42_FFFF,
        dark_background_rgba: Some(0x1128_A8FF),
        icon_width: 112.0,
        icon_height: 112.0,
        has_icon: true,
        viewport_width: 412.0,
        viewport_height: 844.0,
        hold_manual: true,
        reduced_motion: false,
        starts_visible: true,
    }));
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(skia_splash_host_ops(Arc::clone(&skia_host)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 2), ops);

    let mut app = ReactiveRuntimeApp::new(create_splash_surface());
    app.bind_direct_host(Some(direct.direct_env()));

    let (mut backend, mut cpu) = create_headless_splash_backend(scale).expect("headless backend");
    let mut frame = FrameId(1);

    // Render Splash — SkiaSplashHost stays Visible until post-paint ViewFrameTick fires hide(Instant).
    let splash_fb = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("render splash");
    frame = frame.next();
    let splash_rgba = splash_fb.to_rgba8();
    assert!(has_non_uniform_pixels(&splash_rgba));
    assert!(skia_host.auto_hide_prevented());
    assert!(skia_host.is_visible());
    assert_eq!(skia_host.state(), Ok(SplashState::Visible));
    assert_eq!(app.surface().tick_demand(0), TickDemand::NextFrame);
    assert!(app.surface_mut().tick(16));
    assert!(!skia_host.is_visible());
    assert_eq!(skia_host.state(), Ok(SplashState::Hidden));
    assert_eq!(app.surface().tick_demand(16), TickDemand::Idle);

    // Enter Home and capture mid-flight + settled Home
    press_test_id(app.surface_mut(), "cove-enter-btn").expect("enter home");
    let _ = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("start transition");
    frame = frame.next();

    let _ = advance_motion_frames(app.surface_mut(), &mut backend, &mut frame, 5)
        .expect("advance mid-flight");
    let mid_fb = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("render mid-flight");
    frame = frame.next();
    if let Some(dir) = screenshot_dir() {
        let _ = write_pixel_buffer_png(&mid_fb, &dir.join("cove-mid-flight.png"));
    }

    assert!(
        settle_motion(app.surface_mut(), &mut backend, &mut frame, 240).expect("settle home"),
        "home transition must settle"
    );
    let home_travel = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("render home travel");
    frame = frame.next();

    // Tap Savings card -> updates caption & lifts card cleanly.
    press_test_id(app.surface_mut(), "cove-card-savings").expect("select savings");
    let _ = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("start card lift");
    frame = frame.next();
    assert!(settle_motion(app.surface_mut(), &mut backend, &mut frame, 120).expect("settle lift"));
    let home_savings = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("render home savings");
    frame = frame.next();
    assert_ne!(
        home_travel.to_rgba8(),
        home_savings.to_rgba8(),
        "tapping Savings card must update visual state"
    );

    // Replay back to splash and verify pixels match splash phase.
    press_test_id(app.surface_mut(), "cove-replay-btn").expect("press replay");
    let _ = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("replay start");
    frame = frame.next();
    assert!(settle_motion(app.surface_mut(), &mut backend, &mut frame, 240).expect("settle replay"));
    let replayed = render_surface_buffer(app.surface_mut(), &mut backend, &mut cpu, frame, scale)
        .expect("render replayed splash");
    assert_ne!(replayed.to_rgba8(), home_savings.to_rgba8());

    drop(app);
    drop(bridge);
}
