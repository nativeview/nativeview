//! Unit & overlay tests for `[INV:max-650-lines]` multi-language enforcement
//! (`hygiene::check_production_file_sizes` / `check_production_file_sizes_with`).

use std::collections::BTreeMap;
use std::sync::Arc;

use nativeview_arch_invariants::{hygiene, repo_index, source_files};

const MULTI_LANG_PROD_PATHS: &[&str] = &[
    "packages/core/sample/src/lib.rs",
    "packages/modules/sample/apple/Sources/SampleCore/core.m",
    "packages/backends/apple/SampleHost.mm",
    "packages/modules/sample/cxx/include/nv/sample/helpers.h",
    "packages/modules/sample/cxx/include/nv/sample/common.hpp",
    "packages/backends/gtk/SampleHost.cpp",
    "packages/modules/sample/windows/core.c",
    "packages/core/host-swift/Sources/NativeViewHost/Sample.swift",
    "packages/backends/compose/src/main/kotlin/Sample.kt",
    "packages/backends/android/src/main/java/Sample.java",
    "packages/core/host-dart/lib/src/sample.dart",
    "packages/core/host-ts/src/sample.ts",
    "packages/core/host-ts/src/sample.tsx",
    "packages/modules/sample/web/js/host.mjs",
    "packages/modules/sample/web/js/host.js",
];

fn synthetic_lines(count: usize) -> String {
    "x\n".repeat(count)
}

#[test]
fn oversize_production_files_fail_across_all_languages() {
    let idx = repo_index();
    let rust = idx.rust_file_kinds();
    let body: Arc<str> = synthetic_lines(hygiene::MAX_PROD_LINES + 1).into();
    let files: BTreeMap<&str, Arc<str>> = MULTI_LANG_PROD_PATHS
        .iter()
        .map(|&p| (p, Arc::clone(&body)))
        .collect();

    let violations = hygiene::check_production_file_sizes_with(
        files.keys().copied(),
        |rel| source_files::is_production_source(rust, rel),
        |rel| files.get(rel).cloned(),
    );

    let flagged: Vec<&str> = violations.iter().map(|v| v.path.as_str()).collect();
    for &path in MULTI_LANG_PROD_PATHS {
        assert!(
            flagged.contains(&path),
            "expected oversize production file `{path}` (> {} lines) to fail [INV:max-650-lines]; flagged: {flagged:#?}",
            hygiene::MAX_PROD_LINES,
        );
    }
    assert_eq!(violations.len(), MULTI_LANG_PROD_PATHS.len());
}

#[test]
fn production_files_at_650_lines_pass_across_all_languages() {
    let idx = repo_index();
    let rust = idx.rust_file_kinds();
    let body: Arc<str> = synthetic_lines(hygiene::MAX_PROD_LINES).into();
    let files: BTreeMap<&str, Arc<str>> = MULTI_LANG_PROD_PATHS
        .iter()
        .map(|&p| (p, Arc::clone(&body)))
        .collect();

    let violations = hygiene::check_production_file_sizes_with(
        files.keys().copied(),
        |rel| source_files::is_production_source(rust, rel),
        |rel| files.get(rel).cloned(),
    );
    assert!(
        violations.is_empty(),
        "expected <= {} line files to pass, got {violations:#?}",
        hygiene::MAX_PROD_LINES,
    );
}

#[test]
fn test_bench_e2e_generated_and_gradle_files_are_exempt_above_650_lines() {
    let idx = repo_index();
    let rust = idx.rust_file_kinds();
    let body: Arc<str> = synthetic_lines(hygiene::MAX_PROD_LINES + 100).into();
    let exempt_paths = [
        "packages/modules/sample/tests/large_case.cpp",
        "packages/modules/sample/apple/Tests/SampleTests/LargeTests.swift",
        "packages/modules/sample/android/src/test/java/SampleTest.java",
        "packages/modules/sample/android/src/androidTest/kotlin/SampleInstrumentedTest.kt",
        "packages/modules/sample/android/src/testFixtures/java/Fixtures.java",
        "packages/modules/sample/dart/test/large_test.dart",
        "packages/modules/sample/web/js/host.test.mjs",
        "packages/modules/sample/web/src/widget.spec.ts",
        "packages/modules/sample/web/src/widget_test.ts",
        "hosts/web-shell/e2e/large_suite.mjs",
        "packages/core/sample/benches/large_bench.rs",
        "packages/core/sample/bench/large_bench.cpp",
        "packages/core/host-cxx/include/nv/generated/abi.generated.hpp",
        "packages/core/host-java/src/main/java/io/github/nativeview/host/generated/Abi.java",
        "packages/modules/camera/android/src/main/java/io/github/nativeview/camera/generated/CameraAbi.java",
        "packages/modules/sample/android/build.gradle.kts",
        "packages/modules/sample/README.md",
        "packages/modules/sample/package.json",
    ];
    let files: BTreeMap<&str, Arc<str>> = exempt_paths
        .iter()
        .map(|&p| (p, Arc::clone(&body)))
        .collect();

    let violations = hygiene::check_production_file_sizes_with(
        files.keys().copied(),
        |rel| source_files::is_production_source(rust, rel),
        |rel| files.get(rel).cloned(),
    );
    assert!(
        violations.is_empty(),
        "expected test/bench/e2e/generated/gradle/non-code files to be exempt from [INV:max-650-lines], got {violations:#?}",
    );
}

#[test]
fn overlaid_repo_rejects_oversize_non_rust_file_and_exempts_test_and_generated() {
    let idx = repo_index();
    let scratch = std::env::temp_dir().join(format!("nv-file-sizes-overlay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let oversize = synthetic_lines(hygiene::MAX_PROD_LINES + 5);

    let overlay_paths = [
        "packages/backends/gtk/OversizeProbe.cpp",
        "packages/core/host-swift/Sources/NativeViewHost/OversizeProbe.swift",
        "cxx/include/nv/os_modules/oversize_probe.hpp",
        "packages/backends/gtk/tests/OversizeTest.cpp",
        "hosts/web-shell/e2e/oversize_e2e.mjs",
        "packages/core/host-cxx/include/nv/generated/oversize.generated.hpp",
        "packages/modules/camera/android/src/main/java/io/github/nativeview/camera/generated/OversizeGen.java",
    ];
    let overlaid = idx.overlaid(
        overlay_paths.into_iter().map(|p| (p.to_owned(), oversize.clone())),
        &scratch,
    );
    let violations = hygiene::check_production_file_sizes(&overlaid);
    let _ = std::fs::remove_dir_all(&scratch);

    let paths: Vec<&str> = violations
        .iter()
        .map(|v| v.path.as_str())
        .filter(|p| overlay_paths.contains(p))
        .collect();
    assert_eq!(
        paths,
        vec![
            "packages/backends/gtk/OversizeProbe.cpp",
            "packages/core/host-swift/Sources/NativeViewHost/OversizeProbe.swift",
            "cxx/include/nv/os_modules/oversize_probe.hpp",
        ],
        "expected only non-Rust production files > 650 lines (including cxx/) to fail; got {violations:#?}",
    );
}
