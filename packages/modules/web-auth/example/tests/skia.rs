//! CPU-Skia verification test for `nativeview-example-web-auth-showcase`.

#![cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]

use nativeview_web_auth_showcase::desktop::run_web_auth_smoke;

#[test]
fn skia_web_auth_showcase_renders_distinct_states() {
    let report = run_web_auth_smoke(None).expect("skia web-auth smoke");
    assert!(report.rendered_non_blank);
    assert!(report.sign_in_pixels_distinct);
    assert!(report.cancel_pixels_distinct);
    assert!(report.theme_pixels_distinct);
}
