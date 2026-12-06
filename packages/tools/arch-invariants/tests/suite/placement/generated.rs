//! `[INV:core-generated-core-only]` over the live `nv codegen abi` module registry, plus mutation
//! tests proving each check fails on the drift it exists to stop.

use nativeview_arch_invariants::placement::generated_outputs::{
    check_module_outputs, scan_core_generated_dirs, CORE_GENERATED_DIRS,
};
use nativeview_arch_invariants::{assert_no_violations, repo_root};
use nativeview_xtask::module_codegen::module_generated_files;

fn module_paths() -> Vec<String> {
    module_generated_files()
        .expect("module codegen registry renders")
        .into_iter()
        .map(|f| f.relative_path)
        .collect()
}

/// [INV:core-generated-core-only] every module-owned generated output (tables, shared value sets,
/// module C ABI headers, flat-op codec decoders) lands in its own `packages/modules/<cap>/` leaf,
/// and no core host generated directory holds a file named like one.
#[test]
fn core_host_generated_dirs_hold_core_outputs_only() {
    let paths = module_paths();
    for codec in [
        "packages/modules/canvas/ts/nv_draw_list.generated.ts",
        "packages/modules/canvas/cxx/include/nv/canvas/nv_draw_list.generated.hpp",
        "packages/modules/svg/ts/nv_svg_picture.generated.ts",
        "packages/modules/charts/cxx/include/nv/charts/nv_chart_spec.generated.hpp",
    ] {
        assert!(paths.iter().any(|p| p == codec), "[INV:core-generated-core-only] registry lacks {codec}");
    }
    assert_no_violations(
        "Module-owned generated outputs land in packages/modules/<cap>/ ([INV:core-generated-core-only])",
        &check_module_outputs(paths.iter().map(String::as_str)),
    );
    assert_no_violations(
        "Core host generated dirs hold no module-owned output ([INV:core-generated-core-only])",
        &scan_core_generated_dirs(&repo_root(), paths.iter().map(String::as_str)),
    );
}

#[test]
fn core_generated_guard_rejects_module_outputs_in_core() {
    let bad = [
        "packages/core/host-ts/src/generated/nv_draw_list.generated.ts",
        "packages/core/host-cxx/include/nv/generated/nv_draw_list.generated.hpp",
        "packages/modules/nv_x.generated.ts",
        "packages/modules/canvas",
        "packages/modules//ts/x.generated.ts",
    ];
    let good = "packages/modules/canvas/ts/nv_draw_list.generated.ts";
    let found = check_module_outputs(bad.iter().copied().chain([good]));
    assert_eq!(found.iter().map(|v| v.path.as_str()).collect::<Vec<_>>(), bad);

    let root = std::env::temp_dir().join(format!("nv_core_generated_guard_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for dir in CORE_GENERATED_DIRS {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("packages/core/host-ts/src/generated/nv_draw_list.generated.ts"), "").unwrap();
    std::fs::write(root.join("packages/core/host-ts/src/generated/nv_abi.generated.ts"), "").unwrap();
    std::fs::write(
        root.join("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvDrawList.java"),
        "",
    )
    .unwrap();
    let modules = [good, "packages/modules/canvas/android/src/main/java/x/generated/NvDrawList.java"];
    let leftovers = scan_core_generated_dirs(&root, modules);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(
        leftovers.iter().map(|v| v.path.as_str()).collect::<Vec<_>>(),
        [
            "packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvDrawList.java",
            "packages/core/host-ts/src/generated/nv_draw_list.generated.ts",
        ]
    );
}
