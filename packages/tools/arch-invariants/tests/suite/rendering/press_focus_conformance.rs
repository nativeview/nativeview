//! `[INV:press-focus-conformance]`: which press moves the focus, and where to, has one Rust reference
//! (`nativeview_engine::press_focus`). Every native host has a port of its own over the published scene and runs the vectors
//! `nv codegen abi` computes from the reference.

use nativeview_arch_invariants::repo_index;
use nativeview_engine::press_focus::conformance::{focus_press_cases, focus_target_cases};

/// [INV:press-focus-conformance] the cases cover what a host gets wrong.
#[test]
fn conformance_cases_cover_the_drift_prone_scenarios() {
    let names: Vec<_> =
        focus_target_cases().iter().map(|case| case.name).chain(focus_press_cases().iter().map(|case| case.name)).collect();
    for topic in [
        "empty places",
        "keep the focus, and labels",
        "disabled and hidden",
        "popovers",
        "60 boxes",
        "native control",
        "slop",
        "scrolling",
        "long press",
        "two fingers",
        "modal",
        "captures the finger",
        "pen",
        "mouse",
    ] {
        assert!(names.iter().any(|name| name.contains(topic)), "[INV:press-focus-conformance] no conformance case covers `{topic}`");
    }
}

/// [INV:press-focus-conformance] every port's suite runs the generated vectors, against its shared walk.
#[test]
fn every_port_runs_the_generated_vectors() {
    let idx = repo_index();
    let ports = [
        ("packages/core/host-cxx/tests/scene/focus_press.cpp", "vectors::kTargets"),
        ("packages/core/host-cxx/include/nv/host/focus_press.hpp", "press_focus_target("),
        ("packages/core/host-swift/Tests/NativeViewHostTests/FocusPress.swift", "pressFocusTargetVectors"),
        ("packages/core/host-swift/Sources/NativeViewHost/scene/FocusPress.swift", "func pressFocusTarget("),
        ("packages/core/host-java/src/test/java/io/github/nativeview/host/FocusPressTest.java", "PressFocusVectors.targets()"),
        ("packages/core/host-java/src/main/java/io/github/nativeview/host/FocusPress.java", "int target(SceneReader"),
        ("packages/core/host-dart/test/src/focus_press_suite.dart", "pressFocusTargetVectors"),
        ("packages/core/host-dart/lib/src/scene/focus_press.dart", "int pressFocusTarget("),
    ];
    let missing: Vec<String> = ports
        .iter()
        .filter(|(path, needle)| !idx.read_text(path).is_some_and(|text| text.contains(needle)))
        .map(|(path, needle)| format!("{path}: `{needle}`"))
        .collect();
    assert!(missing.is_empty(), "[INV:press-focus-conformance] ports without the reference vectors: {missing:?}");
}

/// [INV:press-focus-conformance] every host with a focus of its own asks the rule of its core host.
#[test]
fn every_host_asks_the_shared_rule() {
    let idx = repo_index();
    let hosts = [
        ("packages/backends/apple/", "FocusPress"),
        ("packages/backends/gtk/", "FocusPress"),
        ("packages/backends/qt/", "FocusPress"),
        ("packages/backends/windows/", "FocusPress"),
        ("packages/backends/android/", "FocusPress"),
        ("packages/backends/compose/", "FocusPress"),
        ("packages/backends/flutter/", "FocusPress"),
        ("packages/backends/watchos/", "FocusPress"),
        ("packages/backends/skia-desktop/", "FocusPress"),
    ];
    let missing: Vec<&str> = hosts
        .iter()
        .filter(|(dir, needle)| {
            !idx.tracked.iter().any(|path| {
                path.starts_with(dir)
                    && !path.to_lowercase().contains("test")
                    && idx.read_text(path).is_some_and(|text| text.contains(needle))
            })
        })
        .map(|(dir, _)| *dir)
        .collect();
    assert!(missing.is_empty(), "[INV:press-focus-conformance] hosts with a press focus rule of their own: {missing:?}");
}
