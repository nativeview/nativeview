use std::path::Path;

use super::*;

#[test]
fn codegen_reads_the_checkout_of_out_or_cwd_not_the_build() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
    let same = |found: Result<PathBuf, String>| found.unwrap().canonicalize().unwrap() == repo;
    // Out root inside the checkout (any depth), relative or absolute.
    assert!(same(nv_checkout(Path::new("."))));
    assert!(same(nv_checkout(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))));
    // Out root outside any checkout: the working directory's checkout (cargo test runs in it).
    assert!(same(nv_checkout(&std::env::temp_dir().join("nv-no-checkout"))));

    // Another checkout (a replayed build's own would be this repo): its specs, not this repo's.
    let other = std::env::temp_dir().join(format!("nv_cli_other_checkout_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    std::fs::create_dir_all(other.join(CODEGEN_TEMPLATES_REL)).unwrap();
    let out = other.join("packages/core/host-cxx");
    std::fs::create_dir_all(&out).unwrap();
    assert_eq!(nv_checkout(&out).unwrap(), other);
    assert_eq!(discovered_specs(&out).unwrap(), [], "the other checkout has no module specs");
    // The out root wins over the working directory; no start inside a checkout is an error.
    assert_eq!(find_nv_checkout([&out, &repo]), Some(other.clone()));
    let outside = std::env::temp_dir().join("nv-no-checkout");
    assert_eq!(find_nv_checkout([&outside, &std::env::temp_dir()]), None);
    std::fs::remove_dir_all(&other).unwrap();
}

#[test]
fn codegen_target_parsers_and_abi_hybrid_end_to_end() {
    assert_eq!(parse_export_targets("all").unwrap(), ExportTarget::ALL);
    assert_eq!(parse_export_targets(" ALL ").unwrap(), ExportTarget::ALL);
    assert_eq!(
        parse_export_targets("rn, nitro-ui, flutter , web").unwrap(),
        vec![
            ExportTarget::ReactNative,
            ExportTarget::NitroUi,
            ExportTarget::Flutter,
            ExportTarget::WebComponent,
        ]
    );
    assert!(parse_export_targets("unknown-framework").is_err());
    assert!(parse_export_targets("rn,").is_err());

    assert_eq!(parse_hybrid_targets("all").unwrap(), HybridTarget::ALL);
    assert_eq!(parse_hybrid_targets(" ALL ").unwrap(), HybridTarget::ALL);
    assert_eq!(
        parse_hybrid_targets("cpp,swift,kotlin,dart,ts").unwrap(),
        HybridTarget::ALL
    );
    assert!(parse_hybrid_targets("rust").is_err());
    assert!(parse_hybrid_targets("rs").is_err());
    assert!(parse_hybrid_targets("unknown-target").is_err());
    assert!(parse_hybrid_targets("cpp,").is_err());

    let tmp = std::env::temp_dir().join(format!(
        "nv_cli_codegen_e2e_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    assert!(run_codegen_abi(&tmp, true).is_err());
    let written = run_codegen_abi(&tmp, false).expect("write every host ABI file");
    // The written set is exactly the registry's (no file skipped, none written twice), so
    // adding a generated file never needs a hand-maintained count here.
    let registry = abi_generated_files(&tmp).expect("codegen registry");
    let expected: std::collections::BTreeSet<PathBuf> =
        registry.iter().map(|f| tmp.join(&f.relative_path)).collect();
    assert_eq!(expected.len(), registry.len(), "two generators claim the same output path");
    assert_eq!(written.iter().cloned().collect::<std::collections::BTreeSet<_>>(), expected);
    assert_eq!(written.len(), expected.len());
    assert!(written.iter().all(|p| p.is_file()), "every registered file is written");
    let specs = discovered_specs(&tmp).expect("discover specs");
    assert!(specs.len() >= 8, "every built-in module spec is discovered: {specs:?}");
    for spec in &specs {
        let spec_files: Vec<&str> = registry
            .iter()
            .map(|f| f.relative_path.as_str())
            .filter(|p| p.starts_with(&format!("packages/modules/{}/", spec.cap_dir)))
            .filter(|p| p.contains("Hybrid") || p.contains("_hybrid"))
            .collect();
        // Pure Direct `impl = "host"` specs also emit a web-safe `<stem>_hybrid_types.generated.dart`.
        let split_types = spec_files
            .iter()
            .filter(|p| p.ends_with("_hybrid_types.generated.dart"))
            .count();
        assert!(split_types <= 1, "{} emitted multiple _hybrid_types files: {spec_files:?}", spec.stem);
        assert_eq!(
            spec_files.len() - split_types,
            8,
            "{} must emit 8 host bindings (C ABI, C11 wire, C++, Swift, Kotlin, JNI, TS, Dart): {spec_files:?}",
            spec.stem
        );
    }
    assert!(tmp.join("packages/core/host-cxx/include/nv/generated/nv_wire_c11.generated.h").exists());
    for vectors in [
        "packages/modules/linking/cxx/tests/linking_contract_vectors.generated.hpp",
        "packages/modules/linking/apple/Tests/NativeViewLinkingAppleTests/LinkingContractVectors.generated.swift",
        "packages/modules/linking/dart/test/src/linking_contract_vectors.generated.dart",
    ] {
        assert!(tmp.join(vectors).is_file(), "missing {vectors}");
    }
    assert!(!tmp.join("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvModuleTables.java").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvSvgPicture.java").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvDrawList.java").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvChartSpec.java").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NativeViewHost/NvModuleTables.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NativeViewHost/NvDrawList.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NativeViewHost/NvSvgPicture.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NativeViewHost/NvChartSpec.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-dart/lib/src/generated/nv_module_tables.generated.dart").exists());
    assert!(!tmp.join("packages/core/host-dart/lib/nv_draw_list.generated.dart").exists());
    assert!(!tmp.join("packages/core/host-dart/lib/nv_svg_picture.generated.dart").exists());
    assert!(tmp.join("packages/modules/canvas/apple/Sources/NativeViewCanvasApple/NvDrawList.generated.swift").exists());
    assert!(tmp.join("packages/modules/svg/apple/Sources/NativeViewSvgApple/NvSvgPicture.generated.swift").exists());
    assert!(tmp.join("packages/modules/charts/apple/Sources/NativeViewChartsApple/NvChartSpec.generated.swift").exists());
    assert!(tmp.join("packages/modules/svg/apple/Sources/NativeViewSvgApple/NvSvgTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/canvas/apple/Sources/NativeViewCanvasApple/NvCanvasTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/svg/dart/lib/src/nv_svg_tables.generated.dart").exists());
    assert!(tmp.join("packages/modules/svg/dart/lib/src/nv_svg_picture.generated.dart").exists());
    assert!(tmp.join("packages/modules/canvas/dart/lib/src/nv_canvas_tables.generated.dart").exists());
    assert!(tmp.join("packages/modules/canvas/dart/lib/src/nv_draw_list.generated.dart").exists());
    assert!(tmp.join("packages/modules/svg/android/src/main/java/io/github/nativeview/modules/svg/generated/NvSvgTables.java").exists());
    assert!(tmp.join("packages/modules/svg/android/src/main/java/io/github/nativeview/modules/svg/generated/NvSvgPicture.java").exists());
    assert!(tmp.join("packages/modules/canvas/android/src/main/java/io/github/nativeview/modules/canvas/generated/NvCanvasTables.java").exists());
    assert!(tmp.join("packages/modules/canvas/android/src/main/java/io/github/nativeview/modules/canvas/generated/NvDrawList.java").exists());
    assert!(tmp.join("packages/modules/charts/apple/Sources/NativeViewChartsApple/NvChartsTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/charts/android/src/main/java/io/github/nativeview/modules/charts/generated/NvChartsTables.java").exists());
    assert!(tmp.join("packages/modules/charts/android/src/main/java/io/github/nativeview/modules/charts/generated/NvChartSpec.java").exists());
    assert!(tmp.join("packages/modules/charts/dart/lib/src/nv_charts_tables.generated.dart").exists());
    assert!(tmp.join("packages/modules/charts/ts/nv_charts_tables.generated.ts").exists());
    // Flat-op codec decoders live in their module's TS and C++ leaves, never in a core host.
    for (cap, snake) in [("canvas", "draw_list"), ("svg", "svg_picture"), ("charts", "chart_spec")] {
        assert!(tmp.join(format!("packages/modules/{cap}/ts/nv_{snake}.generated.ts")).is_file());
        assert!(tmp.join(format!("packages/modules/{cap}/cxx/include/nv/{cap}/nv_{snake}.generated.hpp")).is_file());
        assert!(!tmp.join(format!("packages/core/host-ts/src/generated/nv_{snake}.generated.ts")).exists());
        assert!(!tmp.join(format!("packages/core/host-cxx/include/nv/generated/nv_{snake}.generated.hpp")).exists());
    }
    assert!(tmp.join("packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple/NvWidgetsTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/camera/android/src/main/java/io/github/nativeview/camera/generated/NvCameraTables.java").exists());
    assert!(tmp.join("cxx/cmake/NvModuleCatalog.generated.cmake").exists());
    assert!(tmp.join("packages/modules/image/apple/Sources/NativeViewImageApple/NvImageCachePolicy.generated.swift").exists());
    assert!(tmp.join("packages/modules/image/cxx/include/nv/image/nv_image_cache_policy.generated.h").exists());
    assert!(tmp.join("packages/modules/image/android/src/main/java/io/github/nativeview/modules/image/generated/NvImageCachePolicy.java").exists());
    assert!(tmp.join("packages/modules/image/dart/lib/src/nv_image_cache_policy.generated.dart").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NativeViewHost/NvImageCachePolicy.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-cxx/include/nv/generated/nv_image_cache_policy.generated.h").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvImageCachePolicy.java").exists());
    assert!(tmp.join("packages/modules/image/cxx/include/nv/image/nv_image_cache_abi.generated.h").exists());
    assert!(tmp.join("packages/modules/media-fit/apple/Sources/NativeViewMediaFit/NvMediaFitValues.generated.swift").exists());
    let layouts = discovered_module_layouts(&tmp, &specs).expect("discover module layouts");
    let img_policy_files = nativeview_codegen::generate_policy_files(&[&nativeview_image::policy::IMAGE_CACHE_POLICY], &layouts)
        .expect("table-only nativeview-image policy resolves via PolicyHome::Module");
    assert_eq!(img_policy_files.len(), 4);
    assert!(tmp.join("packages/modules/linking/cxx/include/nv/linking/nv_deep_link_policy.generated.h").exists());
    assert!(tmp.join("packages/modules/linking/apple/Sources/NativeViewLinkingApple/NvDeepLinkPolicy.generated.swift").exists());
    assert!(tmp.join("packages/modules/linking/dart/lib/src/nv_deep_link_policy.generated.dart").exists());
    assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nv/desktop_menu/DesktopMenuHybridAbi.generated.h").exists());
    assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp").exists());
    assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nv/desktop_menu/DesktopMenuHybridWire.generated.h").exists());
    assert!(tmp.join("packages/modules/desktop-menu/apple/Sources/NativeViewDesktopMenuApple/DesktopMenuHybridSpec.generated.swift").exists());
    assert!(tmp.join("packages/modules/camera/cxx/include/nv/camera/CameraHybridWire.generated.h").exists());
    assert!(tmp.join("packages/modules/clipboard/cxx/include/nv/clipboard/ClipboardHybridAbi.generated.h").exists());
    assert!(tmp.join("packages/modules/clipboard/cxx/include/nv/clipboard/ClipboardHybridSpec.generated.hpp").exists());
    assert!(tmp.join("packages/modules/clipboard/cxx/include/nv/clipboard/ClipboardHybridWire.generated.h").exists());
    assert!(tmp.join("packages/modules/clipboard/apple/Sources/NativeViewClipboardApple/ClipboardHybridSpec.generated.swift").exists());
    assert!(tmp.join("packages/modules/clipboard/android/src/main/kotlin/io/github/nativeview/hybrid/ClipboardHybridSpec.generated.kt").exists());
    assert!(tmp.join("packages/modules/clipboard/android/jni/ClipboardHybridJni.generated.cpp").exists());
    assert!(tmp.join("packages/modules/clipboard/web/ts/clipboard_hybrid.generated.ts").exists());
    assert!(tmp.join("packages/modules/clipboard/dart/lib/src/clipboard_hybrid.generated.dart").exists());
    assert!(run_codegen_abi(&tmp, true).is_ok());

    let target_file = tmp.join("packages/core/host-ts/src/generated/nv_abi.generated.ts");
    std::fs::write(&target_file, "// drifted\n").unwrap();
    let drift_err = run_codegen_abi(&tmp, true).unwrap_err();
    assert!(drift_err.contains("packages/core/host-ts/src/generated/nv_abi.generated.ts"));

    // Every registered output lies under an owned root (never inside a skipped dir) or the
    // `nativeview-module-build` header mirror, so renames/moves cannot escape stale cleanup.
    for f in &registry {
        let rel = f.relative_path.as_str();
        let in_mirror = rel.starts_with("packages/tools/module-build/include/")
            || rel.starts_with("packages/tools/module-build/apple/");
        if !in_mirror {
            let owner = OWNED_GENERATED_ROOTS
                .iter()
                .find(|root| rel.starts_with(&format!("{root}/")));
            assert!(owner.is_some(), "{rel} is outside OWNED_GENERATED_ROOTS");
            let tail = &rel[owner.unwrap().len() + 1..];
            for comp in tail.split('/').take(tail.split('/').count().saturating_sub(1)) {
                assert!(
                    !OWNED_ROOT_SKIP_DIRS.contains(&comp),
                    "{rel} lives under skipped dir `{comp}`"
                );
            }
        }
    }

    // Leftovers of moved / renamed outputs anywhere under an owned root (including directories
    // codegen no longer writes to at all, like legacy `packages/core/host-dart/lib/nve_*.generated.dart`)
    // are drift under `--check` and removed on write; hand-written files and outputs of other
    // generators (`nv codegen export` / `hybrid`, examples, build caches) stay untouched.
    let stale = [
        "packages/core/host-ts/src/generated/nv_renamed_draw_list.generated.ts",
        "packages/core/host-cxx/include/nv/generated/nv_draw_list.generated.hpp",
        "packages/core/host-java/src/main/java/io/github/nativeview/host/generated/NvDrawList.java",
        "packages/core/host-dart/lib/nve_legacy.generated.dart",
        "packages/core/host-dart/lib/nv_draw_list.generated.dart",
        "packages/modules/clipboard/dart/lib/old_layout.generated.dart",
        "packages/modules/clipboard/android/src/main/java/io/github/nativeview/old/generated/NvOldTable.java",
        "cxx/cmake/NvOldCatalog.generated.cmake",
    ];
    for rel in stale {
        let p = tmp.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "// stale\n").unwrap();
    }
    let kept = [
        "packages/core/host-ts/src/generated/notes.ts",
        "packages/core/host-dart/lib/nativeview_host.dart",
        "generated/export/flutter/nv_counter_card.generated.dart",
        "generated/hybrid/dart/greeter_hybrid.generated.dart",
        "packages/backends/flutter/test/generated/nv_counter_card.generated.dart",
        "packages/modules/clipboard/example/generated/user_export.generated.dart",
        "packages/core/host-dart/build/cache.generated.dart",
    ];
    for rel in kept {
        let p = tmp.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "// kept\n").unwrap();
    }
    let stale_err = run_codegen_abi(&tmp, true).unwrap_err();
    for rel in stale {
        assert!(stale_err.contains(&format!("{rel} (stale")), "{rel} not reported: {stale_err}");
        assert!(tmp.join(rel).is_file(), "--check never removes {rel}");
    }
    for rel in kept {
        assert!(!stale_err.contains(rel), "must not flag {rel} as stale: {stale_err}");
    }
    run_codegen_abi(&tmp, false).expect("regenerate and remove stale files");
    for rel in stale {
        assert!(!tmp.join(rel).exists(), "{rel} must be removed");
    }
    for rel in kept {
        assert!(tmp.join(rel).is_file(), "{rel} must stay untouched");
    }
    assert!(run_codegen_abi(&tmp, true).is_ok());

    // `codegen export` from `#[nativeview_hybrid_spec]` `.rs`: exports all 6 targets and refuses specs with no views.
    let view_spec_file = tmp.join("counter_card.rs");
    std::fs::write(
        &view_spec_file,
        r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.components")]
pub mod counter_card {
    #[nv_hybrid_view(name = "NvCounterCard", symbol = "nv_get_interface_counter_card")]
    pub trait NvCounterCardSpec {
        #[prop(default = 0)]
        fn initial_count(&self) -> i32;
        #[event]
        fn on_count_change(&self, count: i32);
        fn set_count(&self, value: i32);
    }
}
"#,
    )
    .unwrap();
    let export_out = tmp.join("export_out");
    let export_summary = run_codegen_export(&view_spec_file, "all", &export_out).expect("export all targets");
    assert_eq!(export_summary.len(), 6);
    assert!(export_out.join("react-native/NvCounterCardNativeComponent.generated.ts").exists());
    assert!(export_out.join("react-native/NvCounterCardComponentView.generated.mm").exists());
    assert!(export_out.join("react-native/NvCounterCardViewManager.generated.kt").exists());
    assert!(export_out.join("react-native/NvCounterCardReactPackage.generated.kt").exists());
    assert!(export_out.join("react-native/NvCounterCardRnwComponentView.generated.hpp").exists());
    assert!(export_out.join("nitro-ui/src/specs/NativeNvCounterCard.nitro.ts").exists());
    assert!(export_out.join("nitro-ui/src/NvCounterCard.ts").exists());
    assert!(export_out.join("nitro-ui/ios/HybridNativeNvCounterCard.swift").exists());
    assert!(export_out.join("nitro-ui/android/src/main/java/com/margelo/nitro/io/github/nativeview/components/HybridNativeNvCounterCard.kt").exists());
    assert!(export_out.join("nitro-ui/nitro.json").exists());
    assert!(export_out.join("web-component/nv-counter-card.generated.js").exists());
    assert!(export_out.join("web-component/nv-counter-card.generated.d.ts").exists());
    assert!(export_out.join("web-component/NvCounterCard.generated.tsx").exists());
    assert!(export_out.join("swiftui/NvCounterCardView.generated.swift").exists());
    assert!(export_out.join("compose/NvCounterCardComposable.generated.kt").exists());
    assert!(export_out.join("flutter/nv_counter_card.generated.dart").exists());
    assert!(run_codegen_export(&tmp.join("missing.rs"), "all", &export_out).is_err());

    let spec_file = tmp.join("greeter.rs");
    std::fs::write(
        &spec_file,
        r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    #[nv_hybrid_module(name = "Greeter")]
    pub trait GreeterSpec {
        fn hello(&self, name: &str) -> String;
    }
}
"#,
    )
    .unwrap();
    let hybrid_out = tmp.join("hybrid_out");
    let summary = run_codegen_hybrid(&spec_file, "all", &hybrid_out).expect("hybrid gen");
    assert_eq!(summary.len(), 5);
    assert!(!hybrid_out.join("rust").exists());
    assert!(hybrid_out.join("cpp/GreeterHybridAbi.generated.h").exists());
    assert!(hybrid_out.join("cpp/GreeterHybridSpec.generated.hpp").exists());
    assert!(hybrid_out.join("cpp/GreeterHybridWire.generated.h").exists());
    assert!(hybrid_out.join("swift/GreeterHybridSpec.generated.swift").exists());
    assert!(hybrid_out.join("kotlin/GreeterHybridSpec.generated.kt").exists());
    assert!(hybrid_out.join("kotlin/GreeterHybridJni.generated.cpp").exists());
    assert!(hybrid_out.join("dart/greeter_hybrid.generated.dart").exists());
    assert!(hybrid_out.join("ts/greeter_hybrid.generated.ts").exists());

    let _ = std::fs::remove_dir_all(&tmp);
}
