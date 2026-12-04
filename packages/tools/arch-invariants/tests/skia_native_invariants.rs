//! Skia renderer native-drawing invariants (`[INV:skia-only-rasterizer]`,
//! `[INV:plugins-native-skia]`).

use nativeview_arch_invariants::{assert_no_violations, repo_index, skia_native_guard};

/// Enforces `[INV:skia-only-rasterizer]`: mandatory `skia-safe`, zero hand-written rasterizer.
#[test]
fn inv_skia_only_rasterizer() {
    let violations = skia_native_guard::check_skia_only_rasterizer(repo_index());
    assert_no_violations(
        "Skia is the only rasterizer ([INV:skia-only-rasterizer])",
        &violations,
    );
}

/// Enforces `[INV:plugins-native-skia]`: plugins draw onto a recorded `PluginCanvas` only.
#[test]
fn inv_plugins_native_skia() {
    let violations = skia_native_guard::check_plugins_native_skia(repo_index());
    assert_no_violations(
        "Plugins draw natively through Skia ([INV:plugins-native-skia])",
        &violations,
    );
}
