use std::collections::BTreeMap;

use super::words::canon;
use super::{Kind, Stutter, scan_stutter_names};

fn scan_with(files: &[&str], packages: &[(&str, &str)]) -> Vec<Stutter> {
    let files: Vec<String> = files.iter().map(|f| (*f).to_owned()).collect();
    let packages: BTreeMap<String, String> =
        packages.iter().map(|(d, n)| ((*d).to_owned(), (*n).to_owned())).collect();
    scan_stutter_names(&files, &packages)
}

fn scan(files: &[&str]) -> Vec<Stutter> {
    scan_with(files, &[])
}

/// `(path, new_path)` of every violation.
fn renames(files: &[&str]) -> Vec<(String, String)> {
    scan(files).into_iter().map(|s| (s.path, s.new_path)).collect()
}

fn renamed(path: &str) -> Option<String> {
    scan(&[path]).pop().map(|s| s.new_path)
}

fn in_dir(path: &str, name: &str) -> String {
    format!("{}/{name}", path.rsplit_once('/').map_or("", |(dir, _)| dir))
}

#[test]
fn prefix_words_of_the_path_are_stripped() {
    for (path, expected) in [
        ("packages/modules/camera/linux/nv_camera_linux_capture.c", "capture.c"),
        ("hosts/qt-shell/tests/qt_backend_consumer_check.cpp", "backend_consumer_check.cpp"),
        ("examples/studio-workspace/tests/studio_direct_filesystem_tests.rs", "direct_filesystem.rs"),
        // Kebab stems keep their own separators; only the leading run counts.
        ("packages/web/runtime/src/web-runtime-mount-point.ts", "mount-point.ts"),
        ("packages/core/scene/src/scene_reader_scene_cache.rs", "reader_scene_cache.rs"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
    let hit = &scan(&["packages/modules/camera/linux/nv_camera_linux_capture.c"])[0];
    assert_eq!(hit.words, ["nv", "camera", "linux"]);
    assert_eq!(hit.suggestion, "capture.c");
}

#[test]
fn clean_names_pass() {
    assert_eq!(
        renames(&[
            // One-word stems never stutter: a module's own file, entry points, tool files.
            "packages/modules/camera/src/camera.rs",
            "packages/modules/camera/src/lib.rs",
            "packages/modules/camera/build.rs",
            "packages/modules/camera/pubspec.yaml",
            // Repeats inside the stem are fine.
            "packages/modules/camera/linux/capture_linux_frame.c",
            "packages/core/scene/src/reader_scene_cache.rs",
            "packages/modules/camera/apple/CaptureAppleFrame.mm",
            // `window` (GUI) is not `windows` (OS): the platform is never stemmed.
            "packages/modules/camera/windows/window_host.cpp",
            // A test suffix outside a tests directory is a module name, not a stutter.
            "packages/core/scene/src/parity_tests.rs",
        ]),
        []
    );
}

#[test]
fn jvm_and_tool_dictated_names_are_exempt() {
    assert_eq!(
        renames(&[
            // The JVM dictates `<PublicClass>.java` / `.kt`.
            "packages/modules/camera/android/src/main/java/CameraModule.java",
            "packages/modules/camera/android/src/main/kotlin/NvCameraAndroidModule.kt",
            "packages/modules/camera/android/src/main/kotlin/CameraHost.kt",
            // Other CamelCase stems outside C / C++ / ObjC / Swift are tool-dictated names.
            "packages/modules/camera/docs/CameraNotes.md",
            "packages/modules/camera/Cargo.toml",
            "packages/modules/camera/README.md",
            "packages/modules/camera/linux/CMakeLists.txt",
            "packages/modules/camera/apple/Package.swift",
            "packages/modules/camera/.gitignore",
            "packages/modules/camera/src/camera_spec.generated.rs",
            "packages/modules/camera/cxx/include/module.modulemap",
            "packages/modules/camera/dart/analysis_options.yaml",
            "packages/modules/camera/dart/dart_test.yaml",
            "packages/modules/camera/android/gradle/wrapper/gradle-wrapper.properties",
            "packages/modules/camera/android/consumer-rules.pro",
            "packages/modules/camera/python/camera/__init__.py",
            "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec",
            // Shared namespaces need their prefix: Android resources, jar metadata.
            "packages/modules/gauge/android/src/main/res/layout/nv_w_gauge_linear.xml",
            "packages/core/host-java/src/main/resources/META-INF/proguard/nativeview-host-java.pro",
            // ast-grep names its test snapshots.
            "lints/ast-grep/tests/__snapshots__/no-fnv1a-constants-rust-snapshot.yml",
        ]),
        []
    );
}

#[test]
fn dart_library_entry_point_is_exempt() {
    let packages = [("packages/modules/camera/dart", "nativeview_camera_dart")];
    let found = scan_with(
        &[
            "packages/modules/camera/dart/lib/nativeview_camera_dart.dart",
            // Only the `lib/<package>.dart` entry point.
            "packages/modules/camera/dart/lib/src/nativeview_camera_dart.dart",
            "packages/modules/camera/dart/lib/camera_host.dart",
        ],
        &packages,
    );
    let paths: Vec<(&str, &str)> = found.iter().map(|s| (s.path.as_str(), s.new_path.as_str())).collect();
    assert_eq!(
        paths,
        [
            ("packages/modules/camera/dart/lib/camera_host.dart", "packages/modules/camera/dart/lib/host.dart"),
            ("packages/modules/camera/dart/lib/src/nativeview_camera_dart.dart", "packages/modules/camera/dart/lib/src/core.dart"),
        ]
    );
}

#[test]
fn lone_project_prefix_is_a_violation() {
    for (path, expected) in [
        ("packages/core/scene/src/nv_shared_values.rs", "shared_values.rs"),
        ("packages/core/scene/src/nativeview_shared_values.rs", "shared_values.rs"),
    ] {
        let hit = &scan(&[path])[0];
        assert_eq!(hit.new_path, in_dir(path, expected));
        assert_eq!(hit.words.len(), 1, "{hit:?}");
    }
    // A one-word stem keeps its only word.
    assert_eq!(renamed("packages/core/scene/src/nv.rs"), None);
}

#[test]
fn test_suffix_is_stripped_below_tests_directories() {
    for (path, expected) in [
        ("packages/core/scene/tests/parity_tests.rs", "parity.rs"),
        ("packages/core/scene/tests/suite/parity_test.rs", "parity.rs"),
        // SwiftPM `Tests/` counts too.
        ("packages/core/host-swift/Tests/abi/round_trip_tests.c", "round_trip.c"),
        // A `test_` prefix repeats the `tests` directory.
        ("packages/core/scene/tests/test_helpers.rs", "helpers.rs"),
        // The bench role works the same way.
        ("packages/core/codec/benches/codec_frame_bench.rs", "frame.rs"),
        ("packages/core/host-cxx/bench/frame_bench.cpp", "frame.cpp"),
        ("examples/studio-workspace/benches/studio_style_bench.rs", "style.rs"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
    let hit = &scan(&["examples/studio-workspace/tests/studio_direct_filesystem_tests.rs"])[0];
    assert_eq!(hit.words, ["studio", "tests"], "leading words first, the suffix last");
    // A role word only drops below a directory of that role.
    assert_eq!(renamed("packages/core/scene/tests/frame_bench.rs"), None);
}

#[test]
fn every_directory_but_tool_owned_dot_directories_is_scanned() {
    assert!(super::scanned("cxx/os-modules/nv_os_modules_c_api.cpp"));
    assert!(super::scanned("lints/ast-grep/tests/rule-test.yml"));
    assert!(!super::scanned(".github/workflows/ci.yml"));
    assert!(!super::scanned("Cargo.toml"));
    assert_eq!(
        renamed("cxx/os-modules/nv_os_modules_c_api.cpp").as_deref(),
        Some("cxx/os-modules/c_api.cpp")
    );
    assert_eq!(
        renamed("lints/ast-grep/tests/rust-no-word-enum-macro-test.yml").as_deref(),
        Some("lints/ast-grep/tests/rust-no-word-enum-macro.yml")
    );
}

#[test]
fn role_suffix_domain_terms_are_kept() {
    assert_eq!(renamed("hosts/macos-shell/tests/hit_test.mm"), None);
    assert_eq!(
        renamed("hosts/macos-shell/tests/macos_hit_test.mm").as_deref(),
        Some("hosts/macos-shell/tests/hit_test.mm")
    );
    assert_eq!(
        renamed("hosts/macos-shell/tests/layout_test.mm").as_deref(),
        Some("hosts/macos-shell/tests/layout.mm")
    );
    assert_eq!(renamed("hosts/nitro-ui-kit/example/ios/nitro-ui.json"), None);
}

#[test]
fn dart_test_suffix_is_kept() {
    assert_eq!(
        renames(&[
            "packages/flutter/runtime/test/frame_codec_test.dart",
            // A one-word body before `_test` names what it tests.
            "packages/modules/camera/dart/test/camera_test.dart",
        ]),
        []
    );
    for (path, expected) in [
        ("packages/modules/camera/dart/test/camera_capture_test.dart", "capture_test.dart"),
        ("packages/modules/camera/dart/test/nv_camera_test.dart", "camera_test.dart"),
        ("packages/modules/camera/dart/test/camera_dart_test.dart", "core_test.dart"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
}

#[test]
fn synonyms_and_plurals_compare_equal() {
    for (path, expected) in [
        ("packages/modules/camera/windows/win_capture.cpp", "capture.cpp"),
        ("packages/modules/camera/win/windows_capture.cpp", "capture.cpp"),
        ("packages/modules/camera/cxx/cpp_bridge.cpp", "bridge.cpp"),
        ("packages/modules/charts/cxx/include/nv/charts/chart_axis.hpp", "axis.hpp"),
        ("packages/modules/assets/cxx/include/nv/assets/nv_asset_file.hpp", "file.hpp"),
        ("packages/core/policies/src/policy_table.rs", "table.rs"),
        // `NativeView` in a CamelCase directory is the project prefix too.
        ("packages/backends/apple/Sources/NativeViewAppleCore/apple_text.c", "text.c"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
    assert_eq!(canon("tests"), "test");
    assert_eq!(canon("benches"), "bench");
    assert_eq!(canon("boxes"), "box");
    assert_eq!(canon("classes"), "class");
    assert_eq!(canon("policies"), "policy");
    assert_eq!(canon("windows"), "windows");
    assert_eq!(canon("win"), "windows");
    assert_eq!(canon("class"), "class");
    assert_eq!(canon("bus"), "bus");
    assert_eq!(canon("nativeview"), "nv");
}

#[test]
fn owning_package_name_is_context() {
    let packages = [("packages/core/engine", "nativeview-runtime"), ("packages/core/engine/sub", "nativeview-other")];
    let found = scan_with(
        &[
            "packages/core/engine/src/runtime_loop.rs",
            // The nested package owns its files, not the outer one.
            "packages/core/engine/sub/src/runtime_loop.rs",
            "packages/core/engine/sub/src/other_loop.rs",
            // Outside every package.
            "packages/core/runtime_loop.rs",
        ],
        &packages,
    );
    let paths: Vec<&str> = found.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(paths, ["packages/core/engine/src/runtime_loop.rs", "packages/core/engine/sub/src/other_loop.rs"]);
}

#[test]
fn flat_include_headers_move_into_the_namespace() {
    for (path, suggestion) in [
        ("packages/modules/camera/linux/include/nv_camera_linux_core.h", "nv/camera/linux/core.h"),
        ("packages/modules/camera/windows/include/nv_camera_win_core.h", "nv/camera/windows/core.h"),
        ("packages/modules/widgets/include/nv_widgets_scene.h", "nv/widgets/scene.h"),
        ("packages/modules/desktop-menu/include/nv_desktop_menu_core.hpp", "nv/desktop_menu/core.hpp"),
        ("packages/backends/apple/Sources/NativeViewAppleCore/include/nv_apple_text_core.h", "nv/apple/text_core.h"),
        ("packages/modules/accessibility/windows/include/nv_a11y_win.h", "nv/accessibility/windows/a11y.h"),
        // Flat without any repeated word still moves.
        ("hosts/qt-shell/include/bridge.h", "nv/qt_shell/bridge.h"),
    ] {
        let hit = &scan(&[path])[0];
        assert_eq!(hit.kind, Kind::FlatHeader, "{hit:?}");
        assert_eq!(hit.suggestion, suggestion);
        assert_eq!(hit.new_path, in_dir(path, suggestion));
        assert!(hit.violation().reason.contains("`include/nv/<module>/<platform>/` namespace"));
    }
    assert!(scan(&["hosts/qt-shell/include/bridge.h"])[0].words.is_empty());
}

#[test]
fn nested_include_headers_count_only_namespace_directories() {
    let hit = &scan(&["packages/modules/app-scene/cxx/include/nv/app_scene/app_scene_common.hpp"])[0];
    assert_eq!(hit.suggestion, "nv/app_scene/common.hpp");
    assert_eq!(hit.new_path, "packages/modules/app-scene/cxx/include/nv/app_scene/common.hpp");
    assert_eq!(
        renames(&[
            // `core`, `cxx` above `include/` are not part of the include path.
            "packages/core/host-cxx/include/nv/host/api.h",
            "packages/core/host-cxx/include/nv/host/core_resources.hpp",
            "packages/modules/app-scene/cxx/include/nv/app_scene/cxx_reader.hpp",
            // `nv_` is redundant only when the namespace holds `nv`.
            "packages/modules/foo/cxx/include/foo/nv_bar.h",
        ]),
        []
    );
}

#[test]
fn stuttering_header_templates_suggest_the_generated_namespace() {
    for (path, suggestion) in [
        ("packages/core/codegen/templates/c/nv_abi.h", "nv/generated/abi.h"),
        ("packages/core/codegen/templates/c/nv_scene_facts.hpp", "nv/generated/scene_facts.hpp"),
        ("packages/tools/scaffold/templates/linux/linux_core.h.tmpl", "nv/generated/core.h.tmpl"),
    ] {
        let hit = &scan(&[path])[0];
        assert_eq!(hit.kind, Kind::HeaderTemplate, "{hit:?}");
        assert_eq!(hit.suggestion, suggestion);
        assert_eq!(hit.new_path, in_dir(path, suggestion));
        assert!(hit.violation().reason.contains("mirror the `nv/generated/` include namespace"));
    }
    // Clean templates stay; other languages' templates take bare names.
    assert_eq!(renames(&["packages/core/codegen/templates/c/records.h", "packages/tools/scaffold/templates/linux/core.c.tmpl"]), []);
    let dart = &scan(&["packages/core/codegen/templates/dart/nv_runtime_abi.dart"])[0];
    assert_eq!((dart.kind, dart.suggestion.as_str()), (Kind::Name, "runtime_abi.dart"));
}

#[test]
fn fully_stripped_stems_become_core() {
    for (path, expected) in [
        ("packages/modules/camera/linux/nv_camera_linux.c", "core.c"),
        ("packages/core/host-services/tests/host_services_tests.rs", "core.rs"),
        // Leading and trailing runs meet: every word repeats the path.
        ("packages/modules/camera/tests/camera_tests.rs", "core.rs"),
        ("packages/core/codec/benches/codec_bench.rs", "core.rs"),
        // A CamelCase stem falls back to `Core`.
        ("packages/modules/clipboard/windows/NvClipboardWin.hpp", "Core.hpp"),
        ("packages/backends/swiftui/Tests/NativeViewSwiftUITests/NativeViewSwiftUITests.swift", "Core.swift"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
}

#[test]
fn collisions_are_flagged_with_their_suggestion() {
    let found = scan(&[
        // Suggestion `core.c` already exists.
        "packages/modules/camera/linux/core.c",
        "packages/modules/camera/linux/nv_camera_linux_core.c",
        // Two violations suggest the same `capture.c`.
        "packages/modules/camera/linux/camera_capture.c",
        "packages/modules/camera/linux/nv_capture.c",
        // Same name, other extension: no collision.
        "packages/modules/camera/linux/nv_session.h",
        "packages/modules/camera/linux/session.c",
    ]);
    let collisions: Vec<(&str, bool)> = found.iter().map(|s| (s.path.as_str(), s.collision)).collect();
    assert_eq!(
        collisions,
        [
            ("packages/modules/camera/linux/camera_capture.c", true),
            ("packages/modules/camera/linux/nv_camera_linux_core.c", true),
            ("packages/modules/camera/linux/nv_capture.c", true),
            ("packages/modules/camera/linux/nv_session.h", false),
        ]
    );
    let core = &found[1];
    assert_eq!(core.tsv_line(), "packages/modules/camera/linux/nv_camera_linux_core.c\tpackages/modules/camera/linux/core.c\tcollision");
    assert!(core.violation().reason.contains("collides with a sibling"));
    assert_eq!(found[3].tsv_line(), "packages/modules/camera/linux/nv_session.h\tpackages/modules/camera/linux/session.h");
}

#[test]
fn message_names_words_invariant_and_suggestion() {
    let v = scan(&["hosts/qt-shell/tests/qt_backend_consumer_check.cpp"])[0].violation();
    assert_eq!(v.path, "hosts/qt-shell/tests/qt_backend_consumer_check.cpp");
    assert_eq!(v.reason, "name repeats `qt` from its path ([INV:no-stutter-names]); rename to `backend_consumer_check.cpp`");
}

#[test]
fn trailing_path_words_are_stripped() {
    for (path, expected) in [
        ("packages/modules/camera/linux/capture_linux.c", "capture.c"),
        ("packages/core/scene/src/reader_scene.rs", "reader.rs"),
        ("packages/modules/camera/windows/capture_win.cpp", "capture.cpp"),
        // Leading and trailing runs together.
        ("packages/modules/camera/linux/nv_camera_capture_linux.c", "capture.c"),
        ("packages/modules/camera/apple/NvCameraSessionApple.mm", "Session.mm"),
        // Before Dart's kept `_test` suffix.
        ("packages/modules/camera/dart/test/capture_camera_test.dart", "capture_test.dart"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
    let hit = &scan(&["packages/modules/camera/linux/nv_camera_capture_linux.c"])[0];
    assert_eq!(hit.words, ["nv", "camera", "linux"], "dropped words in stem order");
    // A trailing word that ends a domain term stays.
    assert_eq!(renamed("packages/modules/camera/tests/capture_hit_test.rs"), None);
}

#[test]
fn camel_case_stems_strip_leading_and_trailing_words() {
    for (path, expected) in [
        ("packages/modules/camera/linux/NvLinuxCameraHost.hpp", "Host.hpp"),
        ("packages/modules/camera/linux/NvCameraHostLinux.cpp", "Host.cpp"),
        ("packages/backends/windows/NvWinD2DRenderer.cpp", "D2DRenderer.cpp"),
        ("packages/modules/gauge/apple/Tests/NativeViewGaugeAppleTests/NvGaugePaintComponentTests.swift", "PaintComponent.swift"),
        // `NativeView` is the project prefix; acronyms stay one word.
        ("packages/core/host-java/src/main/cpp/NativeViewJNIBridge.cpp", "JNIBridge.cpp"),
        // A framework name is one word: it matches its directory whole.
        ("packages/backends/uikit/NvUIKitSurfaceView.mm", "SurfaceView.mm"),
        ("packages/backends/swiftui/Sources/NativeViewSwiftUI/NvSwiftUIHost.swift", "Host.swift"),
        // Adjacent words match a directory word spelled as one, and drop together.
        ("packages/modules/webview/apple/NvAppleWebViewHost.mm", "Host.mm"),
        ("packages/modules/text-input/linux/text_input_linux_view.c", "view.c"),
        ("packages/modules/datetext/apple/date_text_field.c", "field.c"),
        // Tool-dictated layout directories are no context.
        ("packages/modules/image/apple/Sources/NativeViewImageApple/NvImageSource.swift", "Source.swift"),
        // A lowercase-first camelCase stem keeps the casing of its rest.
        ("packages/modules/camera/linux/cameraFrameQueue.c", "FrameQueue.c"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
    let hit = &scan(&["packages/modules/camera/linux/NvLinuxCameraHost.hpp"])[0];
    assert_eq!(hit.words, ["Nv", "Linux", "Camera"]);
    assert_eq!(hit.violation().reason, "name repeats `Nv`, `Linux`, `Camera` from its path ([INV:no-stutter-names]); rename to `Host.hpp`");
    assert_eq!(
        renames(&[
            // `UI` alone is not `UIKit`, nor `Kit` `AppKit`.
            "packages/modules/ui/NvUIKitSurfaceView.mm",
            "packages/modules/kit/apple/AppKitView.mm",
        ]),
        [("packages/modules/ui/NvUIKitSurfaceView.mm".to_owned(), "packages/modules/ui/UIKitSurfaceView.mm".to_owned())]
    );
}

#[test]
fn camel_tokens_keep_acronyms_and_compounds_whole() {
    use super::words::stem_tokens;
    let words = |stem: &str| -> Vec<(String, String)> {
        stem_tokens(stem, true)
            .unwrap()
            .into_iter()
            .map(|t| (stem[t.start..t.end].to_owned(), t.canon))
            .collect()
    };
    let spelled = |stem: &str| words(stem).into_iter().map(|(w, _)| w).collect::<Vec<_>>();
    assert_eq!(spelled("NvUIKitJNIHost"), ["Nv", "UIKit", "JNI", "Host"]);
    assert_eq!(spelled("NvWinD2DRenderer"), ["Nv", "Win", "D2D", "Renderer"]);
    assert_eq!(spelled("ABIReader"), ["ABI", "Reader"]);
    assert_eq!(spelled("CNvAbiTests"), ["C", "Nv", "Abi", "Tests"]);
    assert_eq!(spelled("Xxh64Tests"), ["Xxh64", "Tests"]);
    assert_eq!(spelled("NvGtkStyleA11y"), ["Nv", "Gtk", "Style", "A11y"]);
    assert_eq!(spelled("NvAppKitSurfaceView"), ["Nv", "AppKit", "Surface", "View"]);
    assert_eq!(spelled("Nv_FooBar"), ["Nv", "Foo", "Bar"]);
    assert_eq!(words("NativeViewSwiftUI"), [("NativeView".to_owned(), "nv".to_owned()), ("SwiftUI".to_owned(), "swiftui".to_owned())]);
    // Without `camel` an uppercase letter exempts the stem; empty words always do.
    assert!(stem_tokens("CameraModule", false).is_none());
    assert!(stem_tokens("__init__", true).is_none());
    // Directories split the same way.
    let mut ctx = std::collections::BTreeSet::new();
    super::words::component_words("NativeViewUIKitHost", &mut ctx);
    assert_eq!(ctx.into_iter().collect::<Vec<_>>(), ["host", "nv", "uikit"]);
}

#[test]
fn category_files_judge_the_class_part() {
    for (path, expected) in [
        ("packages/backends/apple/NvAppleComponentHost+Session.mm", "ComponentHost+Session.mm"),
        ("packages/backends/swiftui/Sources/NativeViewSwiftUI/NvRuntimeSession+Tick.swift", "RuntimeSession+Tick.swift"),
        // The category names a facet: it is never stripped, also when it repeats the path.
        ("packages/backends/apple/NvAppleView+Apple.mm", "View+Apple.mm"),
        ("packages/modules/clipboard/apple/NvClipboard+Pasteboard.m", "Clipboard+Pasteboard.m"),
    ] {
        assert_eq!(renamed(path), Some(in_dir(path, expected)), "{path}");
    }
    assert_eq!(renamed("packages/backends/apple/NSView+Apple.mm"), None);
}

#[test]
fn swift_suggestions_are_unique_in_their_target() {
    const T: &str = "packages/core/host-swift/Sources/NativeViewHost";
    let p = |rel: &str| format!("{T}/{rel}");
    let files = [
        p("Apple/NvAppleSurface.swift"),
        p("Linux/NvLinuxSurface.swift"),
        // A clean name blocks the stripped one; restoring every word keeps the name.
        p("Session.swift"),
        p("Sub/NvSession.swift"),
        // A sibling target is another module.
        "packages/core/host-swift/Sources/NativeViewOther/NvOtherSurface.swift".to_owned(),
        // Same suggestion, other extension: only Swift names share the module.
        p("NvHostFrame.swift"),
        p("Native/frame.c"),
    ];
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    let found: Vec<(String, String, bool)> = scan(&refs).into_iter().map(|s| (s.path, s.new_path, s.collision)).collect();
    assert_eq!(
        found,
        [
            (p("Apple/NvAppleSurface.swift"), p("Apple/AppleSurface.swift"), false),
            (p("Linux/NvLinuxSurface.swift"), p("Linux/LinuxSurface.swift"), false),
            (p("NvHostFrame.swift"), p("Frame.swift"), false),
            (
                "packages/core/host-swift/Sources/NativeViewOther/NvOtherSurface.swift".to_owned(),
                "packages/core/host-swift/Sources/NativeViewOther/Surface.swift".to_owned(),
                false
            ),
        ]
    );
    let apple = scan(&refs).into_iter().find(|s| s.path.ends_with("NvAppleSurface.swift")).unwrap();
    assert_eq!((apple.words, apple.suggestion), (vec!["Nv".to_owned()], "AppleSurface.swift".to_owned()));
}

#[test]
fn swift_duplicates_in_a_target_are_violations() {
    const T: &str = "packages/backends/swiftui/Tests/NativeViewSwiftUITests";
    let found = scan(&[
        &format!("{T}/A/Tick.swift"),
        &format!("{T}/B/Tick.swift"),
        // Duplicate names whose every suggestion collides too keep the shortest, marked.
        &format!("{T}/A/NvSwiftUITestsClock.swift"),
        &format!("{T}/B/NvSwiftUITestsClock.swift"),
        // Another target may reuse the name.
        "packages/backends/swiftui/Sources/NativeViewSwiftUI/Tick.swift",
    ]);
    let rows: Vec<(String, super::Kind, bool, String)> =
        found.iter().map(|s| (s.path.clone(), s.kind, s.collision, s.suggestion.clone())).collect();
    assert_eq!(
        rows,
        [
            (format!("{T}/A/NvSwiftUITestsClock.swift"), Kind::Name, true, "Clock.swift".to_owned()),
            (format!("{T}/A/Tick.swift"), Kind::SwiftDuplicate, true, "Tick.swift".to_owned()),
            (format!("{T}/B/NvSwiftUITestsClock.swift"), Kind::Name, true, "Clock.swift".to_owned()),
            (format!("{T}/B/Tick.swift"), Kind::SwiftDuplicate, true, "Tick.swift".to_owned()),
        ]
    );
    let dup = &found[1];
    assert_eq!(dup.tsv_line(), format!("{T}/A/Tick.swift\t{T}/A/Tick.swift\tcollision"));
    assert!(dup.violation().reason.contains("Swift rejects a file name used twice in a module"));
}
