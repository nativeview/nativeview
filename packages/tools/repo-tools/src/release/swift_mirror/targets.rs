//! The SwiftPM mirror's target graph and its `Package.swift` rendering.

use crate::util::{fail, Res};

pub const CNV_ABI_HEADERS: &[&str] = &[
    "nv_abi.generated.h",
    "nv_tables.generated.h",
    "nv_runtime_abi.generated.h",
    "nv_wire_c11.generated.h",
];

/// The 33 Wave 1 library products (docs/design/release-pipeline.md §7.2), in product order.
pub const WAVE1_LIBRARY_PRODUCTS: &[&str] = &[
    "CNvAbi",
    "NativeViewHost",
    "NativeViewHostAbi",
    "NativeViewAppleCore",
    "NativeViewSwiftUI",
    "NativeViewAppSceneApple",
    "NativeViewAppleImageCore",
    "NativeViewCameraApple",
    "NativeViewCameraAppleCore",
    "NativeViewChartsApple",
    "NativeViewClipboardApple",
    "NativeViewDateTextApple",
    "NativeViewDesktopMenuApple",
    "NativeViewFilesystemApple",
    "NativeViewGaugeApple",
    "NativeViewHapticsApple",
    "NativeViewImageApple",
    "NativeViewImageSwiftUI",
    "NativeViewLinkingApple",
    "NativeViewLinkingTables",
    "NativeViewMediaFit",
    "NativeViewProgressApple",
    "NativeViewSecureStoreApple",
    "NativeViewSvgApple",
    "NativeViewSvgAppleCore",
    "NativeViewSvgSwiftUI",
    "NativeViewSystemEnvApple",
    "NativeViewTextInputApple",
    "NativeViewTextInputSwiftUI",
    "NativeViewToggleApple",
    "NativeViewWidgetsHostApple",
    "NativeViewWidgetsProviderApple",
    "NativeViewStandardSwift",
];

/// A linked framework, optionally only on some platforms (`.macOS`, `.iOS`).
pub type Framework = (&'static str, &'static [&'static str]);

const MAC: &[&str] = &[".macOS"];
const IOS: &[&str] = &[".iOS"];
const ALL: &[&str] = &[];

/// A C target compiled from module headers (`include/` + a generated `module.modulemap` + `abi.c`).
#[derive(Debug, Clone)]
pub struct CHeaders {
    pub include_rel: String,
    pub headers: Vec<String>,
    pub abi_c: String,
}

#[derive(Debug, Clone, Default)]
pub struct TargetSpec {
    pub name: String,
    pub source_rel: String,
    pub dependencies: Vec<String>,
    pub public_headers_path: Option<&'static str>,
    pub linker_frameworks: Vec<Framework>,
    pub c_headers: Option<CHeaders>,
    pub extra_include_copy: Vec<(&'static str, &'static str)>,
    pub swift_language_mode: Option<&'static str>,
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn target(name: &str, source_rel: &str, deps: &[&str]) -> TargetSpec {
    TargetSpec { name: name.into(), source_rel: source_rel.into(), dependencies: strings(deps), ..Default::default() }
}

fn hybrid_abi(name: &str, module_dir: &str, headers: Vec<String>, symbol: &str, service_macro: &str) -> TargetSpec {
    let abi_c = format!(
        "/* Compiles the generated {name} C ABI header once inside SwiftPM. */\n\
         #include \"nv/generated/nv_abi.generated.h\"\n#include \"{}\"\n\nuint32_t {symbol}(void) {{ return {service_macro}; }}\n",
        headers[0]
    );
    TargetSpec {
        public_headers_path: Some("include"),
        c_headers: Some(CHeaders { include_rel: format!("packages/modules/{module_dir}/cxx/include"), headers, abi_c }),
        ..target(name, &format!("packages/modules/{module_dir}/apple/Sources/{name}"), &["CNvAbi"])
    }
}

struct OsModule {
    dir: &'static str,
    pascal: &'static str,
    snake: &'static str,
    service_macro: &'static str,
    symbol: &'static str,
    core_deps: &'static [&'static str],
    frameworks: &'static [Framework],
    extra_headers: &'static [&'static str],
}

const APPKIT_UIKIT: &[Framework] = &[("Foundation", ALL), ("AppKit", MAC), ("UIKit", IOS)];

/// The 9 Direct-FFI OS modules: HybridAbi + AppleCore + Apple Swift wrapper each.
const OS_MODULES: &[OsModule] = &[
    OsModule {
        dir: "app-scene",
        pascal: "AppScene",
        snake: "app_scene",
        service_macro: "NV_MOD_APP_SCENE_SERVICE_ID",
        symbol: "nv_app_scene_service_id",
        core_deps: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC), ("QuartzCore", MAC)],
        extra_headers: &["nv/app_scene/nv_app_scene_surface_policy.generated.h", "nv/app_scene/policy.h"],
    },
    OsModule {
        dir: "camera",
        pascal: "Camera",
        snake: "camera",
        service_macro: "NV_MOD_CAMERA_SERVICE_ID",
        symbol: "nv_mod_camera_swift_abi_service_id",
        core_deps: &["CameraHybridAbi", "CNvAbi"],
        frameworks: &[
            ("Foundation", ALL),
            ("AVFoundation", ALL),
            ("CoreMedia", ALL),
            ("CoreVideo", ALL),
            ("ImageIO", ALL),
            ("QuartzCore", ALL),
            ("VideoToolbox", ALL),
            ("AppKit", MAC),
            ("UIKit", IOS),
        ],
        extra_headers: &["nv/camera/nv_camera_policy.generated.h"],
    },
    OsModule {
        dir: "clipboard",
        pascal: "Clipboard",
        snake: "clipboard",
        service_macro: "NV_MOD_CLIPBOARD_SERVICE_ID",
        symbol: "nv_mod_clipboard_swift_abi_service_id",
        core_deps: &[],
        frameworks: APPKIT_UIKIT,
        extra_headers: &[],
    },
    OsModule {
        dir: "desktop-menu",
        pascal: "DesktopMenu",
        snake: "desktop_menu",
        service_macro: "NV_MOD_DESKTOP_MENU_SERVICE_ID",
        symbol: "nv_desktop_menu_service_id",
        core_deps: &["DesktopMenuHybridAbi", "CNvAbi"],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC)],
        extra_headers: &["nv/desktop_menu/nv_desktop_menu_core_abi.generated.h"],
    },
    OsModule {
        dir: "filesystem",
        pascal: "Filesystem",
        snake: "filesystem",
        service_macro: "NV_MOD_FILESYSTEM_SERVICE_ID",
        symbol: "nv_mod_filesystem_swift_abi_service_id",
        core_deps: &[],
        frameworks: &[("Foundation", ALL), ("UniformTypeIdentifiers", ALL), ("AppKit", MAC), ("UIKit", IOS)],
        extra_headers: &[],
    },
    OsModule {
        dir: "haptics",
        pascal: "Haptics",
        snake: "haptics",
        service_macro: "NV_MOD_HAPTICS_SERVICE_ID",
        symbol: "nv_mod_haptics_swift_abi_service_id",
        core_deps: &[],
        frameworks: APPKIT_UIKIT,
        extra_headers: &[],
    },
    OsModule {
        dir: "linking",
        pascal: "Linking",
        snake: "linking",
        service_macro: "NV_MOD_LINKING_SERVICE_ID",
        symbol: "nv_mod_linking_swift_abi_service_id",
        core_deps: &[],
        frameworks: APPKIT_UIKIT,
        extra_headers: &[],
    },
    OsModule {
        dir: "secure-store",
        pascal: "SecureStore",
        snake: "secure_store",
        service_macro: "NV_MOD_SECURE_STORE_SERVICE_ID",
        symbol: "nv_mod_secure_store_swift_abi_service_id",
        core_deps: &[],
        frameworks: &[("Foundation", ALL), ("CoreFoundation", ALL), ("Security", ALL)],
        extra_headers: &[],
    },
    OsModule {
        dir: "system-env",
        pascal: "SystemEnv",
        snake: "system_env",
        service_macro: "NV_MOD_SYSTEM_ENV_SERVICE_ID",
        symbol: "nv_mod_system_env_swift_abi_service_id",
        core_deps: &[],
        frameworks: APPKIT_UIKIT,
        extra_headers: &[],
    },
];

const SWIFTUI_LEAF_MODULES: &[(&str, &str)] =
    &[("charts", "Charts"), ("date-text", "DateText"), ("gauge", "Gauge"), ("progress", "Progress"), ("toggle", "Toggle")];

/// Every target of the unified Wave 1 SwiftPM graph except `CNvAbi` and the `NvRuntime` binary.
pub fn target_specs() -> Vec<TargetSpec> {
    let mut specs = vec![
        target("NativeViewHost", "packages/core/host-swift/Sources/NativeViewHost", &[]),
        target(
            "NativeViewHostAbi",
            "packages/core/host-swift/Sources/NativeViewHostAbi",
            &["NativeViewHost", "CNvAbi", "NvRuntime"],
        ),
        TargetSpec {
            public_headers_path: Some("include"),
            linker_frameworks: vec![
                ("Foundation", ALL),
                ("CoreGraphics", ALL),
                ("CoreText", ALL),
                ("AppKit", MAC),
                ("UIKit", IOS),
            ],
            ..target("NativeViewAppleCore", "packages/backends/apple/Sources/NativeViewAppleCore", &["CNvAbi"])
        },
        TargetSpec {
            swift_language_mode: Some(".v5"),
            ..target(
                "NativeViewSwiftUI",
                "packages/backends/swiftui/Sources/NativeViewSwiftUI",
                &["NativeViewAppleCore", "CNvAbi", "NativeViewHost", "NativeViewHostAbi"],
            )
        },
        // Runtime-free Linking tables shared by the Linking module and the WidgetKit provider (keeps
        // the `.appex` free of `NvRuntime` / `NativeViewHostAbi`).
        target("NativeViewLinkingTables", "packages/modules/linking/apple/Sources/NativeViewLinkingTables", &["NativeViewHost"]),
    ];
    for m in OS_MODULES {
        let hybrid = format!("{}HybridAbi", m.pascal);
        let core = format!("NativeView{}AppleCore", m.pascal);
        let swift = format!("NativeView{}Apple", m.pascal);
        let mut headers =
            vec![format!("nv/{}/{}HybridAbi.generated.h", m.snake, m.pascal), format!("nv/{}/{}HybridWire.generated.h", m.snake, m.pascal)];
        headers.extend(strings(m.extra_headers));
        specs.push(hybrid_abi(&hybrid, m.dir, headers, m.symbol, m.service_macro));
        specs.push(TargetSpec {
            linker_frameworks: m.frameworks.to_vec(),
            ..target(&core, &format!("packages/modules/{}/apple/Sources/{core}", m.dir), m.core_deps)
        });
        let mut deps = vec![hybrid, core, "CNvAbi".into(), "NativeViewHost".into(), "NativeViewHostAbi".into()];
        if m.dir == "linking" {
            deps.insert(0, "NativeViewLinkingTables".into());
        }
        specs.push(TargetSpec { dependencies: deps, ..target(&swift, &format!("packages/modules/{}/apple/Sources/{swift}", m.dir), &[]) });
    }
    for (dir, pascal) in SWIFTUI_LEAF_MODULES {
        let apple = format!("NativeView{pascal}Apple");
        let swiftui = format!("NativeView{pascal}SwiftUI");
        specs.push(target(&apple, &format!("packages/modules/{dir}/apple/Sources/{apple}"), &["NativeViewHost"]));
        specs.push(target(
            &swiftui,
            &format!("packages/modules/{dir}/swiftui/Sources/{swiftui}"),
            &[&apple, "NativeViewSwiftUI", "NativeViewHost"],
        ));
    }
    specs.extend([
        TargetSpec {
            public_headers_path: Some("include"),
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL)],
            ..target("NativeViewSvgAppleCore", "packages/modules/svg/apple/Sources/NativeViewSvgAppleCore", &[])
        },
        target("NativeViewSvgApple", "packages/modules/svg/apple/Sources/NativeViewSvgApple", &["NativeViewHost"]),
        target(
            "NativeViewSvgSwiftUI",
            "packages/modules/svg/swiftui/Sources/NativeViewSvgSwiftUI",
            &["NativeViewSvgAppleCore", "NativeViewSvgApple", "NativeViewSwiftUI", "NativeViewHost"],
        ),
        target(
            "NativeViewAdaptivePaintApple",
            "packages/modules/adaptive-paint/apple/Sources/NativeViewAdaptivePaintApple",
            &["NativeViewHost"],
        ),
        target("NativeViewMediaFit", "packages/modules/media-fit/apple/Sources/NativeViewMediaFit", &[]),
        TargetSpec {
            public_headers_path: Some("include"),
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL), ("ImageIO", ALL), ("UIKit", IOS)],
            extra_include_copy: vec![
                ("packages/modules/image/cxx/include/nv", "include/nv"),
                ("packages/modules/assets/cxx/include/nv", "include/nv"),
            ],
            ..target("NativeViewAppleImageCore", "packages/modules/image/apple/Sources/NativeViewAppleImageCore", &["CNvAbi"])
        },
        target(
            "NativeViewImageApple",
            "packages/modules/image/apple/Sources/NativeViewImageApple",
            &["NativeViewHost", "NativeViewMediaFit"],
        ),
        target(
            "NativeViewImageSwiftUI",
            "packages/modules/image/swiftui/Sources/NativeViewImageSwiftUI",
            &["NativeViewAppleImageCore", "NativeViewImageApple", "NativeViewMediaFit", "NativeViewSwiftUI", "NativeViewHost", "CNvAbi"],
        ),
        target("NativeViewTextInputApple", "packages/modules/text-input/apple/Sources/NativeViewTextInputApple", &["NativeViewHost"]),
        target(
            "NativeViewTextInputSwiftUI",
            "packages/modules/text-input/swiftui/Sources/NativeViewTextInputSwiftUI",
            &["NativeViewTextInputApple", "NativeViewSwiftUI", "NativeViewHost", "CNvAbi"],
        ),
        hybrid_abi(
            "WidgetsHybridAbi",
            "widgets",
            vec!["nv/widgets/WidgetsHybridAbi.generated.h".into()],
            "nv_mod_widgets_host_swift_abi_service_id",
            "NV_MOD_WIDGETS_HOST_SERVICE_ID",
        ),
        TargetSpec {
            public_headers_path: Some("include"),
            c_headers: Some(CHeaders {
                include_rel: "packages/modules/widgets/include".into(),
                headers: vec!["nv/widgets/scene.h".into()],
                abi_c: "/* Compiles the widgets scene C header once inside SwiftPM. */\n\
                        #include \"nv/generated/nv_abi.generated.h\"\n#include \"nv/generated/nv_runtime_abi.generated.h\"\n\
                        #include \"nv/widgets/scene.h\"\n\nuint32_t nv_widgets_scene_abi_version(void) { return NV_ABI_VERSION; }\n"
                    .into(),
            }),
            ..target("CNvWidgetsScene", "packages/modules/widgets/apple/Sources/CNvWidgetsScene", &["CNvAbi"])
        },
        target(
            "NativeViewWidgetsHostApple",
            "packages/modules/widgets/apple/Sources/NativeViewWidgetsHostApple",
            &["WidgetsHybridAbi", "CNvAbi", "NativeViewHost", "NativeViewHostAbi"],
        ),
        target(
            "NativeViewWidgetsProviderApple",
            "packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple",
            &[
                "CNvWidgetsScene",
                "CNvAbi",
                "NativeViewHost",
                "NativeViewAdaptivePaintApple",
                "NativeViewLinkingTables",
                "NativeViewMediaFit",
                "NativeViewImageApple",
                "NativeViewSvgApple",
                "NativeViewGaugeApple",
                "NativeViewProgressApple",
                "NativeViewDateTextApple",
                "NativeViewToggleApple",
            ],
        ),
        // Standard pack umbrella (L1 webview, video, canvas, blur excluded).
        target(
            "NativeViewStandardSwift",
            "packages/packs/standard-swift/Sources/NativeViewStandardSwift",
            &[
                "NativeViewSwiftUI",
                "CNvAbi",
                "NativeViewHost",
                "NativeViewHostAbi",
                "NativeViewClipboardApple",
                "NativeViewFilesystemApple",
                "NativeViewSecureStoreApple",
                "NativeViewLinkingApple",
                "NativeViewSystemEnvApple",
                "NativeViewHapticsApple",
                "DesktopMenuHybridAbi",
                "NativeViewDesktopMenuApple",
                "CameraHybridAbi",
                "NativeViewCameraApple",
                "AppSceneHybridAbi",
                "NativeViewAppSceneApple",
                "NativeViewSvgSwiftUI",
                "NativeViewImageSwiftUI",
                "NativeViewToggleSwiftUI",
                "NativeViewGaugeSwiftUI",
                "NativeViewProgressSwiftUI",
                "NativeViewDateTextSwiftUI",
                "NativeViewChartsSwiftUI",
                "NativeViewTextInputSwiftUI",
            ],
        ),
    ]);
    specs
}

/// The unified Swift 6.0 manifest: 33 library products, `NvRuntime` binary target, `CNvAbi`, and
/// every staged target.
pub fn render_package_swift(url: &str, checksum: &str, specs: &[TargetSpec]) -> Res<String> {
    let known: Vec<&str> = ["CNvAbi", "NvRuntime"].into_iter().chain(specs.iter().map(|s| s.name.as_str())).collect();
    let mut l: Vec<String> = [
        "// swift-tools-version: 6.0",
        "import PackageDescription",
        "",
        "let package = Package(",
        "    name: \"NativeView\",",
        "    platforms: [.iOS(.v16), .macOS(.v13)],",
        "    products: [",
    ]
    .map(String::from)
    .to_vec();
    for product in WAVE1_LIBRARY_PRODUCTS {
        if !known.contains(product) {
            return fail(format!("Wave 1 library product '{product}' was not staged"));
        }
        l.push(format!("        .library(name: \"{product}\", targets: [\"{product}\"]),"));
    }
    l.extend(
        [
            "    ],",
            "    targets: [",
            "        .binaryTarget(",
            "            name: \"NvRuntime\",",
            &format!("            url: \"{url}\","),
            &format!("            checksum: \"{checksum}\""),
            "        ),",
            "        .target(",
            "            name: \"CNvAbi\",",
            "            path: \"Sources/CNvAbi\",",
            "            publicHeadersPath: \"include\"",
            "        ),",
        ]
        .map(String::from),
    );
    for s in specs {
        let missing: Vec<&str> = s.dependencies.iter().map(String::as_str).filter(|d| !known.contains(d)).collect();
        if !missing.is_empty() {
            return fail(format!("target '{}' depends on unstaged target(s): {}", s.name, missing.join(", ")));
        }
        l.push("        .target(".into());
        l.push(format!("            name: \"{}\",", s.name));
        let quoted: Vec<String> = s.dependencies.iter().map(|d| format!("\"{d}\"")).collect();
        match quoted.len() {
            0 => {}
            1..=3 => l.push(format!("            dependencies: [{}],", quoted.join(", "))),
            _ => {
                l.push("            dependencies: [".into());
                l.extend(quoted.iter().map(|d| format!("                {d},")));
                l.push("            ],".into());
            }
        }
        let fw = !s.linker_frameworks.is_empty();
        let comma = |more: bool| if more { "," } else { "" };
        l.push(format!(
            "            path: \"Sources/{}\"{}",
            s.name,
            comma(s.public_headers_path.is_some() || s.swift_language_mode.is_some() || fw)
        ));
        if let Some(h) = s.public_headers_path {
            l.push(format!("            publicHeadersPath: \"{h}\"{}", comma(s.swift_language_mode.is_some() || fw)));
        }
        if let Some(mode) = s.swift_language_mode {
            l.push(format!("            swiftSettings: [.swiftLanguageMode({mode})]{}", comma(fw)));
        }
        if fw {
            l.push("            linkerSettings: [".into());
            for (name, platforms) in &s.linker_frameworks {
                if platforms.is_empty() {
                    l.push(format!("                .linkedFramework(\"{name}\"),"));
                } else {
                    l.push(format!("                .linkedFramework(\"{name}\", .when(platforms: [{}])),", platforms.join(", ")));
                }
            }
            l.push("            ]".into());
        }
        l.push("        ),".into());
    }
    l.extend(["    ],", "    swiftLanguageModes: [.v6]", ")", ""].map(String::from));
    Ok(l.join("\n"))
}
