//! Synthetic positive, negative, and stale-allowlist unit tests for the Slice 6 anti-slop
//! mechanical guards:
//! - `[INV:module-foreign-leaf-thin]` (`placement::module_leaves`)
//! - `[INV:ui-composes-primitives]` (`guards::ui_primitives`)
//! - `[INV:no-duplicate-host-runtime]` (`host_runtimes::duplicates`)

use std::collections::BTreeMap;

use nativeview_arch_invariants::guards::ui_primitives::{
    check_ui_composes_primitives_in, collect_primitive_widget_stems, composes_primitives,
    ui_component_stem,
};
use nativeview_arch_invariants::host_runtimes::duplicates::{
    check_duplicate_host_runtime_in, extract_top_level_types,
};
use nativeview_arch_invariants::placement::module_leaves::{
    check_module_foreign_leaf_ceilings, foreign_leaf_of, measure_module_foreign_leaves_in,
    MODULE_FOREIGN_LEAF_DEFAULT_CEILING, MODULE_FOREIGN_LEAF_SLACK,
};
use nativeview_arch_invariants::rust_modules::RustFileKinds;
use nativeview_arch_invariants::source_lexer::Lang;
use nativeview_arch_invariants::SourceTree;

struct MemTree(BTreeMap<String, String>);

impl SourceTree for MemTree {
    fn read_text(&self, rel: &str) -> Option<String> {
        self.0.get(rel).cloned()
    }
    fn is_file(&self, rel: &str) -> bool {
        self.0.contains_key(rel)
    }
    fn files_under(&self, dir: &str) -> Vec<String> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{}/", dir.trim_end_matches('/'))
        };
        self.0
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect()
    }
    fn dirs_in(&self, _dir: &str) -> Vec<String> {
        Vec::new()
    }
}

#[test]
fn module_foreign_leaf_filters_platforms_rust_generated_tests_and_third_party() {
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/apple/Sources/Cam.swift"),
        Some(("camera", "apple"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/android/src/main/java/Cam.java"),
        Some(("camera", "android"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/cxx/capture.cpp"),
        Some(("camera", "cxx"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/flutter/lib/cam.dart"),
        Some(("camera", "flutter"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/dart/lib/cam.dart"),
        Some(("camera", "dart"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/web/src/cam.ts"),
        Some(("camera", "web"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/windows/cam.cpp"),
        Some(("camera", "windows"))
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/linux/cam.c"),
        Some(("camera", "linux"))
    );

    // Rust files, non-foreign platforms, third_party, and fixtures are excluded.
    assert_eq!(foreign_leaf_of("packages/modules/camera/web/src/lib.rs"), None);
    assert_eq!(foreign_leaf_of("packages/modules/camera/src/lib.rs"), None);
    assert_eq!(foreign_leaf_of("packages/modules/camera/skia/src/lib.rs"), None);
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/cxx/third_party/vendor.c"),
        None
    );
    assert_eq!(
        foreign_leaf_of("packages/modules/camera/apple/fixtures/sample.swift"),
        None
    );

    // Production LOC counting skips generated, tests, and comments.
    let mut files = BTreeMap::new();
    files.insert(
        "packages/modules/foo/apple/Host.swift".into(),
        "// comment\nlet a = 1\nlet b = 2\n\n".into(),
    );
    files.insert(
        "packages/modules/foo/apple/Host.generated.swift".into(),
        "let g = 1\nlet g2 = 2\n".into(),
    );
    files.insert(
        "packages/modules/foo/apple/Tests/HostTests.swift".into(),
        "let t = 1\nlet t2 = 2\n".into(),
    );
    files.insert(
        "packages/modules/foo/android/src/main/java/io/github/nativeview/foo/generated/Abi.java".into(),
        "class Abi { int x; }\n".into(),
    );
    files.insert(
        "packages/modules/foo/android/src/main/java/io/github/nativeview/foo/Host.java".into(),
        "class Host {\n  int y;\n}\n".into(),
    );
    let list: Vec<String> = files.keys().cloned().collect();
    let measured = measure_module_foreign_leaves_in(&MemTree(files), &RustFileKinds::default(), &list);
    assert_eq!(measured.get(&("foo".into(), "apple".into())), Some(&2));
    assert_eq!(measured.get(&("foo".into(), "android".into())), Some(&3));
}

#[test]
fn module_foreign_leaf_ceilings_enforce_default_growth_slack_and_staleness() {
    let ceilings = &[("alpha", "apple", 400), ("beta", "android", 310)];
    let mk = |rows: &[(&str, &str, usize)]| -> BTreeMap<(String, String), usize> {
        rows.iter()
            .map(|&(m, p, n)| ((m.to_string(), p.to_string()), n))
            .collect()
    };

    // Exact match + unlisted leaf <= 250 pass cleanly.
    let ok = check_module_foreign_leaf_ceilings(
        ceilings,
        &mk(&[
            ("alpha", "apple", 400),
            ("beta", "android", 310),
            ("gamma", "web", MODULE_FOREIGN_LEAF_DEFAULT_CEILING),
        ]),
    );
    assert!(ok.is_empty(), "{ok:#?}");

    // Unlisted leaf > 250 fails.
    let unlisted = check_module_foreign_leaf_ceilings(
        ceilings,
        &mk(&[
            ("alpha", "apple", 400),
            ("beta", "android", 310),
            ("gamma", "web", MODULE_FOREIGN_LEAF_DEFAULT_CEILING + 1),
        ]),
    );
    assert!(
        unlisted
            .iter()
            .any(|v| v.path == "packages/modules/gamma/web" && v.reason.contains("unlisted foreign module leaf")),
        "{unlisted:#?}"
    );

    // Growth past ceiling fails.
    let grew = check_module_foreign_leaf_ceilings(
        ceilings,
        &mk(&[("alpha", "apple", 401), ("beta", "android", 310)]),
    );
    assert!(
        grew.iter().any(|v| v.reason.contains("grew past its ceiling")),
        "{grew:#?}"
    );

    // Dropping below slack fails (demands lowering ceiling).
    let shrunk = check_module_foreign_leaf_ceilings(
        ceilings,
        &mk(&[
            ("alpha", "apple", 400 - MODULE_FOREIGN_LEAF_SLACK - 1),
            ("beta", "android", 310),
        ]),
    );
    assert!(
        shrunk.iter().any(|v| v.reason.contains("lower MODULE_FOREIGN_LEAF_LOC_CEILINGS")),
        "{shrunk:#?}"
    );

    // Dropping <= 250 or vanishing fails as stale.
    let stale = check_module_foreign_leaf_ceilings(
        ceilings,
        &mk(&[("alpha", "apple", MODULE_FOREIGN_LEAF_DEFAULT_CEILING)]),
    );
    assert_eq!(stale.len(), 2, "both <= 250 and missing must fail as stale: {stale:#?}");
    assert!(stale.iter().all(|v| v.reason.contains("stale")));
}

#[test]
fn ui_composes_primitives_catches_bypasses_aliases_comment_cheats_and_shadow_docs() {
    let primitives = vec![
        "packages/framework/primitives/src/widgets/mod.rs".to_string(),
        "packages/framework/primitives/src/widgets/accordion.rs".to_string(),
        "packages/framework/primitives/src/widgets/dialog.rs".to_string(),
        "packages/framework/primitives/src/widgets/radio_group.rs".to_string(),
        "packages/framework/primitives/src/widgets/sheet/mod.rs".to_string(),
        "packages/framework/primitives/src/widgets/forms/combobox/mod.rs".to_string(),
    ];
    let stems = collect_primitive_widget_stems(&primitives);
    assert!(stems.contains("accordion"));
    assert!(stems.contains("dialog"));
    assert!(stems.contains("radio_group"));
    assert!(stems.contains("sheet"));
    assert!(stems.contains("combobox"));
    assert!(!stems.contains("mod"));
    assert!(!stems.contains("forms"));

    // OS-native leaf bindings are excluded.
    assert_eq!(
        ui_component_stem("packages/framework/ui/src/components/inputs/native/checkbox.rs"),
        None
    );
    assert_eq!(
        ui_component_stem("packages/framework/ui/src/components/overlays/sheet/mod.rs"),
        Some("sheet")
    );

    // Comment-only mention cannot satisfy `composes_primitives`.
    assert!(!composes_primitives("//! TODO: compose nativeview_primitives::dialog\npub fn Dialog() {}"));
    assert!(composes_primitives("use nativeview_primitives::dialog as prim;\npub fn Dialog() {}"));

    let ui_files = vec![
        (
            "packages/framework/ui/src/components/overlays/dialog.rs".to_string(),
            "use nativeview_primitives::dialog;\npub fn Dialog() {}".to_string(),
        ),
        (
            "packages/framework/ui/src/components/inputs/radio.rs".to_string(),
            "// mentions nativeview_primitives::radio_group in comment only\npub fn Radio() {}".to_string(),
        ),
        (
            "packages/framework/ui/src/components/layout/disclosure.rs".to_string(),
            "pub fn Disclosure() {}".to_string(),
        ),
    ];
    let docs_files = vec![
        "packages/framework/docs/src/primitives/tabs.rs".to_string(),
        "packages/framework/docs/src/primitives/new_shadow.rs".to_string(),
    ];

    let v = check_ui_composes_primitives_in(
        &primitives,
        &ui_files,
        &docs_files,
        &["packages/framework/ui/src/components/layout/disclosure.rs"],
        &["packages/framework/docs/src/primitives/tabs.rs"],
    );
    assert_eq!(v.len(), 2, "radio bypass + new_shadow doc must fail: {v:#?}");
    assert!(v.iter().any(|x| x.path.ends_with("inputs/radio.rs") && x.reason.contains("radio_group")));
    assert!(v.iter().any(|x| x.path.ends_with("primitives/new_shadow.rs") && x.reason.contains("shadow primitive")));

    // Stale allowlist entries fail immediately once fixed or removed.
    let stale = check_ui_composes_primitives_in(
        &primitives,
        &[(
            "packages/framework/ui/src/components/overlays/dialog.rs".to_string(),
            "use nativeview_primitives::dialog;\npub fn Dialog() {}".to_string(),
        )],
        &[],
        &["packages/framework/ui/src/components/overlays/dialog.rs"],
        &["packages/framework/docs/src/primitives/tabs.rs"],
    );
    assert_eq!(stale.len(), 2, "both stale UI and stale docs entries must fail: {stale:#?}");
    assert!(stale.iter().all(|x| x.reason.contains("stale")));
}

#[test]
fn duplicate_host_runtime_catches_swift_jvm_dart_and_ignores_inner_or_private_core_types() {
    let swift_decls = extract_top_level_types(
        Lang::Swift,
        r#"
        @MainActor public final class SceneReader {
            enum InnerState { case idle }
        }
        public actor SurfaceHost {}
        private struct PrivateCoreHelper {}
        // public class CommentedOut {}
        "#,
    );
    let names: Vec<(&str, bool)> = swift_decls.iter().map(|d| (d.name.as_str(), d.is_private)).collect();
    assert_eq!(
        names,
        vec![
            ("SceneReader", false),
            ("SurfaceHost", false),
            ("PrivateCoreHelper", true),
        ]
    );

    let kt_decls = extract_top_level_types(
        Lang::Kotlin,
        r#"
        enum class BinTag { NULL }
        object EventBridge { class Nested {} }
        val anon = object : Runnable { override fun run() {} }
        "#,
    );
    assert_eq!(
        kt_decls.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
        vec!["BinTag", "EventBridge"]
    );

    let dart_decls = extract_top_level_types(
        Lang::Dart,
        r#"
        sealed class NvTransport {}
        mixin class DirtyRect {}
        class _InternalOnly {}
        "#,
    );
    assert_eq!(
        dart_decls.iter().map(|d| (d.name.as_str(), d.is_private)).collect::<Vec<_>>(),
        vec![
            ("NvTransport", false),
            ("DirtyRect", false),
            ("_InternalOnly", true),
        ]
    );

    let sources = vec![
        (
            "packages/core/host-swift/Sources/NativeViewHost/SceneReader.swift".to_string(),
            "public final class SceneReader {}\nprivate struct CoreOnly {}\n".to_string(),
        ),
        (
            "packages/backends/swiftui/Sources/NativeViewSwiftUI/Dup.swift".to_string(),
            "internal struct SceneReader {}\npublic enum NvBinValueTag {}\nstruct CoreOnly {}\n".to_string(),
        ),
        (
            "packages/core/host-java/src/main/java/io/github/nativeview/host/NvTransport.java".to_string(),
            "public interface NvTransport {}\n".to_string(),
        ),
        (
            "packages/core/host-java/src/main/java/io/github/nativeview/host/FontSettings.java".to_string(),
            "public final class FontSettings {}\n".to_string(),
        ),
        (
            "packages/backends/android/src/main/java/io/github/nativeview/android/NvFontSettings.java".to_string(),
            "final class NvFontSettings {}\n".to_string(),
        ),
        (
            "packages/backends/compose/src/main/kotlin/NvTransport.kt".to_string(),
            "class NvTransport {}\n".to_string(),
        ),
        (
            "packages/core/host-dart/lib/src/reader.dart".to_string(),
            "class SceneReader {}\n".to_string(),
        ),
        (
            "packages/backends/flutter/lib/src/dup.dart".to_string(),
            "class SceneReader {}\n".to_string(),
        ),
    ];

    let v = check_duplicate_host_runtime_in(&sources, &[]);
    assert_eq!(
        v.len(),
        5,
        "Swift (SceneReader + NvBinValueTag) + JVM (NvFontSettings + NvTransport) + Dart duplicates must fail; private CoreOnly ignored: {v:#?}"
    );
    assert!(v.iter().any(|x| x.path.ends_with("Dup.swift") && x.snippet == "SceneReader"));
    assert!(v.iter().any(|x| x.path.ends_with("Dup.swift") && x.snippet == "NvBinValueTag"));
    assert!(v.iter().any(|x| x.path.ends_with("NvFontSettings.java") && x.snippet == "NvFontSettings"));
    assert!(v.iter().any(|x| x.path.ends_with("NvTransport.kt") && x.snippet == "NvTransport"));
    assert!(v.iter().any(|x| x.path.ends_with("dup.dart") && x.snippet == "SceneReader"));

    // Allowlisted entries pass; stale entries fail.
    let allow = &[
        ("packages/backends/android/src/main/java/io/github/nativeview/android/NvFontSettings.java", "NvFontSettings"),
        ("packages/backends/compose/src/main/kotlin/NvTransport.kt", "NvTransport"),
        ("packages/backends/flutter/lib/src/dup.dart", "SceneReader"),
        ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Dup.swift", "NvBinValueTag"),
        ("packages/backends/swiftui/Sources/NativeViewSwiftUI/Dup.swift", "SceneReader"),
    ];
    assert!(check_duplicate_host_runtime_in(&sources, allow).is_empty());

    let stale = check_duplicate_host_runtime_in(&[], allow);
    assert_eq!(stale.len(), 5);
    assert!(stale.iter().all(|x| x.reason.contains("stale DUPLICATE_HOST_RUNTIME_ALLOWLIST")));
}
