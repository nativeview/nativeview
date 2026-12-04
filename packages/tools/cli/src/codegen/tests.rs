use super::*;

#[test]
fn codegen_reads_the_checkout_of_out_or_cwd_not_the_build() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
    let same = |found: Result<PathBuf, String>| found.unwrap().canonicalize().unwrap() == repo;
    // Out root inside the checkout (any depth), relative or absolute.
    assert!(same(nve_checkout(Path::new("."))));
    assert!(same(nve_checkout(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))));
    // Out root outside any checkout: the working directory's checkout (cargo test runs in it).
    assert!(same(nve_checkout(&std::env::temp_dir().join("nve-no-checkout"))));

    // Another checkout (a replayed build's own would be this repo): its specs, not this repo's.
    let other = std::env::temp_dir().join(format!("nve_cli_other_checkout_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    std::fs::create_dir_all(other.join(CODEGEN_TEMPLATES_REL)).unwrap();
    let out = other.join("packages/core/host-cxx");
    std::fs::create_dir_all(&out).unwrap();
    assert_eq!(nve_checkout(&out).unwrap(), other);
    assert_eq!(discovered_specs(&out).unwrap(), [], "the other checkout has no module specs");
    // The out root wins over the working directory; no start inside a checkout is an error.
    assert_eq!(find_nve_checkout([&out, &repo]), Some(other.clone()));
    let outside = std::env::temp_dir().join("nve-no-checkout");
    assert_eq!(find_nve_checkout([&outside, &std::env::temp_dir()]), None);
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
        parse_hybrid_targets("rust,cpp,swift,kotlin,dart,ts").unwrap(),
        HybridTarget::ALL
    );
    assert!(parse_hybrid_targets("unknown-target").is_err());
    assert!(parse_hybrid_targets("rust,").is_err());

    let tmp = std::env::temp_dir().join(format!(
        "nve_cli_codegen_e2e_{}",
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
        let per_spec = registry
            .iter()
            .filter(|f| f.relative_path.starts_with(&format!("packages/modules/{}/", spec.cap_dir)))
            .filter(|f| f.relative_path.contains("Hybrid") || f.relative_path.contains("_hybrid"))
            .count();
        assert_eq!(per_spec, 8, "{} must emit 8 host bindings (C ABI, C11 wire, C++, Swift, Kotlin, JNI, TS, Dart)", spec.stem);
    }
    assert!(tmp.join("packages/core/host-cxx/include/nve/generated/nve_wire_c11.generated.h").exists());
    for vectors in [
        "packages/modules/linking/cxx/tests/linking_contract_vectors.generated.hpp",
        "packages/modules/linking/apple/Tests/NveLinkingAppleTests/LinkingContractVectors.generated.swift",
        "packages/modules/linking/dart/test/src/linking_contract_vectors.generated.dart",
    ] {
        assert!(tmp.join(vectors).is_file(), "missing {vectors}");
    }
    assert!(!tmp.join("packages/core/host-java/src/main/java/dev/nve/host/generated/NveModuleTables.java").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/dev/nve/host/generated/NveSvgPicture.java").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/dev/nve/host/generated/NveDrawList.java").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/dev/nve/host/generated/NveChartSpec.java").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NveHost/NveModuleTables.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NveHost/NveDrawList.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NveHost/NveSvgPicture.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NveHost/NveChartSpec.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-dart/lib/src/generated/nve_module_tables.generated.dart").exists());
    assert!(!tmp.join("packages/core/host-dart/lib/nve_draw_list.generated.dart").exists());
    assert!(!tmp.join("packages/core/host-dart/lib/nve_svg_picture.generated.dart").exists());
    assert!(tmp.join("packages/modules/canvas/apple/Sources/NveCanvasApple/NveDrawList.generated.swift").exists());
    assert!(tmp.join("packages/modules/svg/apple/Sources/NveSvgApple/NveSvgPicture.generated.swift").exists());
    assert!(tmp.join("packages/modules/charts/apple/Sources/NveChartsApple/NveChartSpec.generated.swift").exists());
    assert!(tmp.join("packages/modules/svg/apple/Sources/NveSvgApple/NveSvgTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/canvas/apple/Sources/NveCanvasApple/NveCanvasTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/svg/dart/lib/src/nve_svg_tables.generated.dart").exists());
    assert!(tmp.join("packages/modules/svg/dart/lib/src/nve_svg_picture.generated.dart").exists());
    assert!(tmp.join("packages/modules/canvas/dart/lib/src/nve_canvas_tables.generated.dart").exists());
    assert!(tmp.join("packages/modules/canvas/dart/lib/src/nve_draw_list.generated.dart").exists());
    assert!(tmp.join("packages/modules/svg/android/src/main/java/dev/nve/modules/svg/generated/NveSvgTables.java").exists());
    assert!(tmp.join("packages/modules/svg/android/src/main/java/dev/nve/modules/svg/generated/NveSvgPicture.java").exists());
    assert!(tmp.join("packages/modules/canvas/android/src/main/java/dev/nve/modules/canvas/generated/NveCanvasTables.java").exists());
    assert!(tmp.join("packages/modules/canvas/android/src/main/java/dev/nve/modules/canvas/generated/NveDrawList.java").exists());
    assert!(tmp.join("packages/modules/charts/apple/Sources/NveChartsApple/NveChartsTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/charts/android/src/main/java/dev/nve/modules/charts/generated/NveChartsTables.java").exists());
    assert!(tmp.join("packages/modules/charts/android/src/main/java/dev/nve/modules/charts/generated/NveChartSpec.java").exists());
    assert!(tmp.join("packages/modules/charts/dart/lib/src/nve_charts_tables.generated.dart").exists());
    assert!(tmp.join("packages/modules/charts/ts/nve_charts_tables.generated.ts").exists());
    assert!(tmp.join("packages/modules/widgets/apple/Sources/NveWidgetsProviderApple/NveWidgetsTables.generated.swift").exists());
    assert!(tmp.join("packages/modules/camera/android/src/main/java/dev/nve/camera/generated/NveCameraTables.java").exists());
    assert!(tmp.join("cxx/cmake/NveModuleCatalog.generated.cmake").exists());
    assert!(tmp.join("packages/modules/image/apple/Sources/NveImageApple/NveImageCachePolicy.generated.swift").exists());
    assert!(tmp.join("packages/modules/image/cxx/include/nve/image/nve_image_cache_policy.generated.h").exists());
    assert!(tmp.join("packages/modules/image/android/src/main/java/dev/nve/modules/image/generated/NveImageCachePolicy.java").exists());
    assert!(!tmp.join("packages/core/host-swift/Sources/NveHost/NveImageCachePolicy.generated.swift").exists());
    assert!(!tmp.join("packages/core/host-cxx/include/nve/generated/nve_image_cache_policy.generated.h").exists());
    assert!(!tmp.join("packages/core/host-java/src/main/java/dev/nve/host/generated/NveImageCachePolicy.java").exists());
    assert!(tmp.join("packages/modules/image/cxx/include/nve/image/nve_image_cache_abi.generated.h").exists());
    assert!(tmp.join("packages/modules/media-fit/apple/Sources/NveMediaFit/NveMediaFitValues.generated.swift").exists());
    let layouts = discovered_module_layouts(&tmp, &specs).expect("discover module layouts");
    let img_policy_files = nve_codegen::generate_policy_files(&[&nve_image::policy::IMAGE_CACHE_POLICY], &layouts)
        .expect("table-only nve-image policy resolves via PolicyHome::Module");
    assert_eq!(img_policy_files.len(), 3);
    assert!(tmp.join("packages/modules/linking/cxx/include/nve/linking/nve_deep_link_policy.generated.h").exists());
    assert!(tmp.join("packages/modules/linking/apple/Sources/NveLinkingApple/NveDeepLinkPolicy.generated.swift").exists());
    assert!(tmp.join("packages/modules/linking/dart/lib/src/nve_deep_link_policy.generated.dart").exists());
    assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridAbi.generated.h").exists());
    assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridSpec.generated.hpp").exists());
    assert!(tmp.join("packages/modules/desktop-menu/cxx/include/nve/desktop_menu/DesktopMenuHybridWire.generated.h").exists());
    assert!(tmp.join("packages/modules/desktop-menu/apple/Sources/NveDesktopMenuApple/DesktopMenuHybridSpec.generated.swift").exists());
    assert!(tmp.join("packages/modules/camera/cxx/include/nve/camera/CameraHybridWire.generated.h").exists());
    assert!(tmp.join("packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridAbi.generated.h").exists());
    assert!(tmp.join("packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridSpec.generated.hpp").exists());
    assert!(tmp.join("packages/modules/clipboard/cxx/include/nve/clipboard/ClipboardHybridWire.generated.h").exists());
    assert!(tmp.join("packages/modules/clipboard/apple/Sources/NveClipboardApple/ClipboardHybridSpec.generated.swift").exists());
    assert!(tmp.join("packages/modules/clipboard/android/src/main/kotlin/dev/nve/hybrid/ClipboardHybridSpec.generated.kt").exists());
    assert!(tmp.join("packages/modules/clipboard/android/jni/ClipboardHybridJni.generated.cpp").exists());
    assert!(tmp.join("packages/modules/clipboard/web/ts/clipboard_hybrid.generated.ts").exists());
    assert!(tmp.join("packages/modules/clipboard/dart/lib/src/clipboard_hybrid.generated.dart").exists());
    assert!(run_codegen_abi(&tmp, true).is_ok());

    let target_file = tmp.join("packages/core/host-ts/src/generated/nve_abi.generated.ts");
    std::fs::write(&target_file, "// drifted\n").unwrap();
    let drift_err = run_codegen_abi(&tmp, true).unwrap_err();
    assert!(drift_err.contains("packages/core/host-ts/src/generated/nve_abi.generated.ts"));

    // `codegen export` from `#[nve_hybrid_spec]` `.rs`: exports all 6 targets and refuses specs with no views.
    let view_spec_file = tmp.join("counter_card.rs");
    std::fs::write(
        &view_spec_file,
        r#"
#[nve_hybrid_spec(namespace = "dev.nve.components")]
pub mod counter_card {
    #[nve_hybrid_view(name = "NveCounterCard", symbol = "nve_get_interface_counter_card")]
    pub trait NveCounterCardSpec {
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
    assert!(export_out.join("react-native/NveCounterCardNativeComponent.generated.ts").exists());
    assert!(export_out.join("react-native/NveCounterCardComponentView.generated.mm").exists());
    assert!(export_out.join("react-native/NveCounterCardViewManager.generated.kt").exists());
    assert!(export_out.join("react-native/NveCounterCardReactPackage.generated.kt").exists());
    assert!(export_out.join("react-native/NveCounterCardRnwComponentView.generated.hpp").exists());
    assert!(export_out.join("nitro-ui/src/specs/NativeNveCounterCard.nitro.ts").exists());
    assert!(export_out.join("nitro-ui/src/NveCounterCard.ts").exists());
    assert!(export_out.join("nitro-ui/ios/HybridNativeNveCounterCard.swift").exists());
    assert!(export_out.join("nitro-ui/android/src/main/java/com/margelo/nitro/dev/nve/components/HybridNativeNveCounterCard.kt").exists());
    assert!(export_out.join("nitro-ui/nitro.json").exists());
    assert!(export_out.join("web-component/nve-counter-card.generated.js").exists());
    assert!(export_out.join("web-component/nve-counter-card.generated.d.ts").exists());
    assert!(export_out.join("web-component/NveCounterCard.generated.tsx").exists());
    assert!(export_out.join("swiftui/NveCounterCardView.generated.swift").exists());
    assert!(export_out.join("compose/NveCounterCardComposable.generated.kt").exists());
    assert!(export_out.join("flutter/nve_counter_card.generated.dart").exists());
    assert!(run_codegen_export(&tmp.join("missing.rs"), "all", &export_out).is_err());

    let spec_file = tmp.join("greeter.rs");
    std::fs::write(
        &spec_file,
        r#"
#[nve_hybrid_spec]
pub mod ffi {
    #[nve_hybrid_module(name = "Greeter")]
    pub trait GreeterSpec {
        fn hello(&self, name: &str) -> String;
    }
}
"#,
    )
    .unwrap();
    let hybrid_out = tmp.join("hybrid_out");
    let summary = run_codegen_hybrid(&spec_file, "all", &hybrid_out).expect("hybrid gen");
    assert_eq!(summary.len(), 6);
    assert!(hybrid_out.join("rust/greeter_hybrid.generated.rs").exists());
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
