//! CPU-Skia rendering verification for `packages/modules/tv/example`.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_tv_showcase::desktop::run_tv_smoke;

#[test]
fn skia_headless_smoke_renders_distinct_spatial_focus_transitions() {
    let report = run_tv_smoke(None).expect("smoke report");
    assert!(report.rendered_non_blank);
    assert!(report.dpad_pixels_distinct);
    assert!(report.modal_pixels_distinct);
    assert!(report.tizen_back_pixels_distinct);
}
