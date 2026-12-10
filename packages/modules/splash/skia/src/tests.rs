use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_backend_skia::PaintLayer;
use nativeview_splash::{SplashBackend, SplashExit, SplashExitKind, SplashState};

use crate::{SkiaSplashConfig, SkiaSplashHost};

#[test]
fn default_unconfigured_host_starts_hidden() {
    let host = SkiaSplashHost::new();
    assert_eq!(host.state(), Ok(SplashState::Hidden));
    assert!(!host.is_visible());
    assert!(!host.overlay_frame().visible);
}

#[test]
fn centered_metrics_match_viewport_and_icon_size() {
    let host = SkiaSplashHost::with_config(SkiaSplashConfig {
        viewport_width: 1280.0,
        viewport_height: 720.0,
        icon_width: 160.0,
        icon_height: 120.0,
        starts_visible: true,
        ..Default::default()
    });
    let m = host.metrics().expect("valid metrics");
    assert!(m.visible);
    assert!(m.has_icon_rect);
    assert_eq!(m.viewport_width, 1280.0);
    assert_eq!(m.viewport_height, 720.0);
    assert_eq!(m.icon_x, 560.0);
    assert_eq!(m.icon_y, 300.0);
    assert_eq!(m.icon_width, 160.0);
    assert_eq!(m.icon_height, 120.0);

    host.set_viewport(800.0, 600.0);
    let m2 = host.metrics().expect("updated metrics");
    assert_eq!(m2.icon_x, 320.0);
    assert_eq!(m2.icon_y, 240.0);
}

#[test]
fn first_frame_auto_hides_unless_held() {
    let auto_host = SkiaSplashHost::with_config(SkiaSplashConfig {
        starts_visible: true,
        ..Default::default()
    });
    assert!(auto_host.notify_first_frame());
    assert_eq!(auto_host.state(), Ok(SplashState::Hidden));
    assert!(!auto_host.notify_first_frame());

    let prevented_host = SkiaSplashHost::with_config(SkiaSplashConfig {
        starts_visible: true,
        ..Default::default()
    });
    prevented_host.prevent_auto_hide().unwrap();
    assert!(!prevented_host.notify_first_frame());
    assert_eq!(prevented_host.state(), Ok(SplashState::Visible));

    let manual_host = SkiaSplashHost::with_config(SkiaSplashConfig {
        hold_manual: true,
        starts_visible: true,
        ..Default::default()
    });
    assert!(!manual_host.notify_first_frame());
    assert_eq!(manual_host.state(), Ok(SplashState::Visible));
}

#[test]
fn fade_and_scale_fade_animate_via_tick_and_paint_onto_skia_surface() {
    let host = Arc::new(SkiaSplashHost::with_config(SkiaSplashConfig {
        background_rgba: 0xFFFF_FFFF,
        dark_background_rgba: Some(0x0F17_2AFF),
        viewport_width: 320.0,
        viewport_height: 240.0,
        starts_visible: true,
        ..Default::default()
    }));
    host.set_dark_mode(true);
    assert_eq!(host.active_background_rgba(), 0x0F17_2AFF);

    let mut surface = skia_safe::surfaces::raster_n32_premul((320, 240)).expect("skia surface");
    surface.canvas().clear(skia_safe::Color::TRANSPARENT);
    host.paint_layer().paint(surface.canvas(), 1.0);
    let mut px = [0u8; 4];
    let info = skia_safe::ImageInfo::new(
        (1, 1),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    assert!(surface.read_pixels(&info, &mut px, 4, (2, 2)));
    assert_eq!(px, [0x0F, 0x17, 0x2A, 0xFF]);

    host.hide(SplashExit::scale_fade(200, 1.2)).unwrap();
    assert_eq!(host.state(), Ok(SplashState::Hiding));
    assert!(host.is_animating());

    let f0 = host.tick(1_000);
    assert!(f0.visible);
    assert!((f0.opacity - 1.0).abs() < 1e-4);
    assert!((f0.scale - 1.0).abs() < 1e-4);

    let f_mid = host.tick(1_100);
    assert!((f_mid.opacity - 0.5).abs() < 1e-4);
    assert!((f_mid.scale - 1.1).abs() < 1e-4);

    let f_end = host.tick(1_200);
    assert!(!f_end.visible);
    assert_eq!(f_end.state, SplashState::Hidden);
    assert!(!host.is_animating());

    let rm_host = SkiaSplashHost::with_config(SkiaSplashConfig {
        reduced_motion: true,
        starts_visible: true,
        ..Default::default()
    });
    rm_host.hide(SplashExit::scale_fade(200, 1.5)).unwrap();
    let _ = rm_host.tick(0);
    let rm_mid = rm_host.tick(100);
    assert!((rm_mid.opacity - 0.5).abs() < 1e-4);
    assert!((rm_mid.scale - 1.0).abs() < 1e-4);
}

#[test]
fn instant_hide_and_invalid_args() {
    let host = SkiaSplashHost::with_config(SkiaSplashConfig {
        starts_visible: true,
        ..Default::default()
    });
    assert_eq!(
        host.hide(SplashExit {
            kind: SplashExitKind::Instant,
            duration_ms: 100,
            scale_x1000: 0,
        }),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(host.state(), Ok(SplashState::Visible));
    assert_eq!(
        host.hide(SplashExit {
            kind: SplashExitKind::ScaleFade,
            duration_ms: 200,
            scale_x1000: 100,
        }),
        Err(NvModStatus::InvalidArg)
    );
    host.hide(SplashExit::instant()).unwrap();
    assert_eq!(host.state(), Ok(SplashState::Hidden));
}
