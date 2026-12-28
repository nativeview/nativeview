//! Skips real-Yoga tests on machines built without `RN_REACT_COMMON_DIR` (fails instead when
//! `NV_REQUIRE_YOGA` is set).

use nativeview_layout_yoga::YogaLayoutEngine;

pub fn require_yoga_or_skip() -> bool {
    if YogaLayoutEngine::is_available() {
        return true;
    }
    nativeview_test_support::skip(
        "yoga",
        "real React Native Yoga was not compiled in (set RN_REACT_COMMON_DIR)",
    );
    false
}
