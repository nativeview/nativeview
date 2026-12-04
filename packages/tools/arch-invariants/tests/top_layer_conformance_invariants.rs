//! `[INV:top-layer-policy-conformance]`: the top-layer pointer-down / close-key policy has one Rust
//! reference (`nativeview_layout::hide_popovers_until`, with `top_layer_press`, the topmost-modal and
//! close-request facts and `nativeview_abi::is_close_request_key`) and every port runs the conformance
//! vectors `nv codegen abi` computes from it, instead of hand-written rule tables.

use nativeview_arch_invariants::repo_index;
use nativeview_layout::PressOutcome;
use nativeview_layout::scene::top_layer_conformance::{CLOSE_KEY_PROBES, press_cases};

/// [INV:top-layer-policy-conformance] the cases cover the scenarios ports drifted on.
#[test]
fn conformance_cases_cover_the_drift_prone_scenarios() {
    let cases = press_cases();
    for topic in [
        "empty stack",
        "nested menus",
        "three levels",
        "popover in modal",
        "anchor under the modal is inert",
        "stale anchor",
        "manual toast above a menu",
        "manual toast above a modal",
        "close-on-escape without light dismiss",
        "scrim without modal",
        "non-finite press",
        "far edge",
        "fact names no modal",
        "fact names an unflagged overlay",
    ] {
        assert!(
            cases.iter().any(|c| c.name.contains(topic)),
            "[INV:top-layer-policy-conformance] no conformance case covers `{topic}`"
        );
    }
    let verdicts: Vec<_> = cases.iter().map(|c| c.evaluate()).collect();
    for outcome in [PressOutcome::None, PressOutcome::Inside, PressOutcome::LightDismiss, PressOutcome::BlockedByModal] {
        assert!(
            verdicts.iter().any(|v| v.press.outcome == outcome),
            "[INV:top-layer-policy-conformance] no case decides {outcome:?}"
        );
    }
    assert!(
        CLOSE_KEY_PROBES.iter().filter(|k| nativeview_abi::is_close_request_key(k)).count() == 2
            && CLOSE_KEY_PROBES.len() > 2,
        "[INV:top-layer-policy-conformance] close-key probes need both keys and near misses"
    );
}

/// [INV:top-layer-policy-conformance] every port's suite runs the generated vectors, and the Web
/// emulation runs the reference itself (no second Rust walk).
#[test]
fn every_port_runs_the_generated_vectors() {
    let idx = repo_index();
    let suites = [
        ("packages/core/host-cxx/tests/test_top_layer_policy.cpp", "top_layer_vectors::kPressVectors"),
        ("packages/core/host-cxx/tests/test_top_layer_policy.cpp", "top_layer_vectors::kCloseKeyVectors"),
        ("packages/core/host-swift/Tests/NativeViewHostTests/TopLayerPolicyTests.swift", "topLayerPressVectors"),
        ("packages/core/host-swift/Tests/NativeViewHostTests/TopLayerPolicyTests.swift", "closeKeyVectors"),
        ("packages/core/host-java/src/test/java/io/github/nativeview/host/OverlaySlabTest.java", "TopLayerVectors.press()"),
        ("packages/core/host-java/src/test/java/io/github/nativeview/host/OverlaySlabTest.java", "TopLayerVectors.closeKeys()"),
        ("packages/core/host-dart/test/src/overlay_slab_suite.dart", "topLayerPressVectors"),
        ("packages/core/host-dart/test/src/overlay_slab_suite.dart", "closeKeyVectors"),
        ("packages/core/host-ts/test/overlay_slab.test.ts", "TOP_LAYER_PRESS_VECTORS"),
        ("packages/core/host-ts/test/overlay_slab.test.ts", "CLOSE_KEY_VECTORS"),
        ("packages/modules/web-html/web/src/overlay.rs", "hide_popovers_until("),
    ];
    let missing: Vec<String> = suites
        .iter()
        .filter(|(path, needle)| !idx.read_text(path).is_some_and(|t| t.contains(needle)))
        .map(|(path, needle)| format!("{path}: `{needle}`"))
        .collect();
    assert!(
        missing.is_empty(),
        "[INV:top-layer-policy-conformance] ports not running the reference vectors: {missing:?}"
    );
    let second_walks: Vec<&String> = idx
        .tracked
        .iter()
        .filter(|p| p.ends_with(".rs") && !p.starts_with("packages/core/layout/") && !p.starts_with("packages/tools/arch-invariants/"))
        .filter(|p| idx.read_text(p).is_some_and(|t| t.contains("fn light_dismiss_from") || t.contains("fn hide_popovers_until")))
        .collect();
    assert!(
        second_walks.is_empty(),
        "[INV:top-layer-policy-conformance] a second Rust light-dismiss walk: {second_walks:?}"
    );
}
