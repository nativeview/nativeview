//! Registration tests for `nativeview-splash-web`.

use nativeview_abi::SurfaceToken;
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_splash::{DirectSplashClient, SplashBackend, SplashExit, SplashService, SplashState};
use nativeview_splash_web::{web_splash, web_splash_host_ops, web_splash_service};

#[test]
fn web_splash_registers_in_slots_and_direct_ops() {
    let slots = ServiceSlotsBuilder::new()
        .set::<SplashService>(std::sync::Arc::new(web_splash_service()))
        .build();
    let svc = slots.get::<SplashService>().expect("SLOT_SPLASH");
    assert_eq!(svc.state(), Ok(SplashState::Visible));

    let splash = web_splash();
    let owned = web_splash_host_ops(splash);
    let client =
        DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid host ops");
    client.prevent_auto_hide().unwrap();
    client.hide(SplashExit::instant()).unwrap();
    assert_eq!(client.state(), Ok(SplashState::Hidden));
}
