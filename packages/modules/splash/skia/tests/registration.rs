//! Registration tests for `nativeview-splash-skia`.

use nativeview_abi::SurfaceToken;
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_splash::{DirectSplashClient, SplashBackend, SplashExit, SplashService, SplashState};
use nativeview_splash_skia::{skia_splash, skia_splash_host_ops, skia_splash_service};

#[test]
fn skia_splash_registers_in_slots_and_direct_ops() {
    let slots = ServiceSlotsBuilder::new()
        .set::<SplashService>(std::sync::Arc::new(skia_splash_service()))
        .build();
    let svc = slots.get::<SplashService>().expect("SLOT_SPLASH");
    assert_eq!(svc.state(), Ok(SplashState::Visible));

    let splash = skia_splash();
    let owned = skia_splash_host_ops(splash);
    let client =
        DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid host ops");
    client.prevent_auto_hide().unwrap();
    client.hide(SplashExit::fade(240)).unwrap();
    assert_eq!(client.state(), Ok(SplashState::Hidden));
}
