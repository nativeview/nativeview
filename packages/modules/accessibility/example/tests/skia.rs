//! CPU-Skia rendering & live AccessKit projection tests for `packages/modules/accessibility/example`.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_accessibility_showcase::desktop::run_accessibility_smoke;

#[test]
fn skia_headless_smoke_renders_distinct_transitions_and_projects_live_accesskit_tree() {
    let report = run_accessibility_smoke(None).expect("smoke report");
    assert!(report.rendered_non_blank);
    assert!(report.sort_pixels_distinct);
    assert!(report.audit_pixels_distinct);
    assert!(report.live_tree_node_count >= 10);
    assert!(report.live_tree_has_button_role);
}
