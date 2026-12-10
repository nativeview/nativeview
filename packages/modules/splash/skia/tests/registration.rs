//! Registration tests for `nativeview-splash-skia`.

use nativeview_abi::SurfaceToken;
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_splash::{DirectSplashClient, SplashBackend, SplashExit, SplashService, SplashState};
use nativeview_splash_skia::{
    skia_splash, skia_splash_host_ops, skia_splash_service, SkiaSplashConfig, SkiaSplashHost,
};

#[test]
fn skia_splash_registers_in_slots_and_direct_ops() {
    let slots = ServiceSlotsBuilder::new()
        .set::<SplashService>(std::sync::Arc::new(skia_splash_service()))
        .build();
    let svc = slots.get::<SplashService>().expect("SLOT_SPLASH");
    assert_eq!(svc.state(), Ok(SplashState::Visible));

    let splash = std::sync::Arc::new(SkiaSplashHost::with_config(SkiaSplashConfig {
        viewport_width: 1000.0,
        viewport_height: 800.0,
        icon_width: 120.0,
        icon_height: 120.0,
        ..Default::default()
    }));
    let owned = skia_splash_host_ops(std::sync::Arc::clone(&splash));
    let client =
        DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid host ops");
    client.prevent_auto_hide().unwrap();
    let metrics = client.metrics().unwrap();
    assert!(metrics.visible);
    assert!(metrics.has_icon_rect);
    assert_eq!(metrics.icon_x, 440.0);
    assert_eq!(metrics.icon_y, 340.0);

    client.hide(SplashExit::fade(240)).unwrap();
    assert_eq!(client.state(), Ok(SplashState::Hiding));
    let _ = splash.tick(0);
    let mid = splash.tick(120);
    assert_eq!(mid.state, SplashState::Hiding);
    let done = splash.tick(240);
    assert_eq!(done.state, SplashState::Hidden);
    assert_eq!(client.state(), Ok(SplashState::Hidden));

    let instant_splash = skia_splash();
    let instant_ops = skia_splash_host_ops(instant_splash);
    let instant_client = DirectSplashClient::from_owned_ops(&instant_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    instant_client.hide(SplashExit::instant()).unwrap();
    assert_eq!(instant_client.state(), Ok(SplashState::Hidden));
}
