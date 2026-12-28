//! Target graph construction for the unified `nativeview-swift` SwiftPM mirror across all 67
//! Apple/Swift packages in `packages/{core,backends,framework,modules,packs}`.

use super::catalog::{
    ALL, APPLE_ONLY_LEAVES, DIRECT_MODULES, IOS, IOS_TV_VISION, MAC, NON_WATCH, OS_MODULES,
    QUARTZ_APPKIT_UIKIT, SWIFTUI_LEAF_MODULES,
};
use super::spec::{CHeaders, ClangModule, TargetSpec};

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn target(name: &str, source_rel: &str, deps: &[&str]) -> TargetSpec {
    TargetSpec { name: name.into(), source_rel: source_rel.into(), dependencies: strings(deps), ..Default::default() }
}

fn hybrid_abi(
    name: &str,
    pkg_base: &str,
    headers: Vec<String>,
    extra_modules: Vec<ClangModule>,
    symbol: &str,
    service_macro: &str,
) -> TargetSpec {
    let abi_c = format!(
        "/* Compiles the generated {name} C ABI header once inside SwiftPM. */\n\
         #include \"nv/generated/nv_abi.generated.h\"\n#include \"{}\"\n\nuint32_t {symbol}(void) {{ return {service_macro}; }}\n",
        headers[0]
    );
    TargetSpec {
        public_headers_path: Some("include"),
        c_headers: Some(CHeaders {
            include_rel: format!("{pkg_base}/cxx/include"),
            headers,
            extra_modules,
            abi_c,
        }),
        ..target(name, &format!("{pkg_base}/apple/Sources/{name}"), &["CNvAbi"])
    }
}

fn policy_mod(name: &str, snake: &str, extra: &[&str]) -> ClangModule {
    let mut headers = vec![format!("nv/{snake}/nv_{snake}_policy.generated.h")];
    headers.extend(extra.iter().map(|h| format!("nv/{snake}/{h}")));
    ClangModule { name: name.into(), headers }
}

/// Builds every staged target in the unified SwiftPM graph (excluding `CNvAbi` and `NvRuntime`).
pub fn target_specs() -> Vec<TargetSpec> {
    let mut specs = vec![
        target("NativeViewHost", "packages/core/host-swift/Sources/NativeViewHost", &[]),
        // Runtime-free ABI wrapper target so WidgetKit `.appex` extensions can import
        // `NativeViewHostAbi` without linking `NvRuntime`.
        target("NativeViewHostAbi", "packages/core/host-swift/Sources/NativeViewHostAbi", &["NativeViewHost", "CNvAbi"]),
        TargetSpec {
            public_headers_path: Some("include"),
            c_defines: vec![("NV_ALLOW_PRIVATE_APIS", "0")],
            linker_frameworks: vec![
                ("Foundation", ALL),
                ("CoreGraphics", ALL),
                ("CoreText", ALL),
                ("AppKit", MAC),
                ("UIKit", IOS_TV_VISION),
            ],
            ..target("NativeViewAppleCore", "packages/backends/apple/Sources/NativeViewAppleCore", &["CNvAbi"])
        },
        TargetSpec {
            source_entries: vec![
                "include",
                "scene",
                "component",
                "appkit/LabelField.mm",
                "appkit/SelectionEditorInternal.h",
                "appkit/SurfaceView.mm",
                "appkit/SurfaceView+DragDrop.mm",
                "appkit/SurfaceViewInternal.h",
                "uikit/SurfaceView.mm",
            ],
            public_headers_path: Some("include"),
            c_defines: vec![("NV_APPLE_RUNTIME_DLSYM", "1"), ("NV_ALLOW_PRIVATE_APIS", "0")],
            c_header_search_paths: vec!["."],
            cxx_defines: vec![("NV_APPLE_RUNTIME_DLSYM", "1"), ("NV_ALLOW_PRIVATE_APIS", "0")],
            cxx_header_search_paths: vec!["."],
            linker_frameworks: vec![
                ("Foundation", ALL),
                ("QuartzCore", ALL),
                ("CoreGraphics", ALL),
                ("CoreText", ALL),
                ("ImageIO", ALL),
                ("AppKit", MAC),
                ("UIKit", IOS_TV_VISION),
            ],
            ..target("NativeViewAppleSurface", "packages/backends/apple", &["NativeViewAppleCore", "CNvAbi"])
        },
        target(
            "NativeViewApple",
            "packages/backends/apple/Sources/NativeViewApple",
            &["NativeViewAppleSurface", "CNvAbi", "NativeViewHost", "NvRuntime"],
        ),
        TargetSpec {
            swift_language_mode: Some(".v5"),
            ..target(
                "NativeViewWatchOS",
                "packages/backends/watchos/Sources/NativeViewWatchOS",
                &["NativeViewAppleCore", "CNvAbi", "NativeViewHost", "NativeViewHostAbi", "NvRuntime"],
            )
        },
        target("NativeViewLinkingTables", "packages/modules/linking/apple/Sources/NativeViewLinkingTables", &["NativeViewHost"]),
        target("NativeViewMediaFit", "packages/modules/media-fit/apple/Sources/NativeViewMediaFit", &[]),
    ];

    for (dir, pascal) in APPLE_ONLY_LEAVES {
        let name = format!("NativeView{pascal}Apple");
        specs.push(target(&name, &format!("packages/modules/{dir}/apple/Sources/{name}"), &["NativeViewHost"]));
    }

    for m in OS_MODULES {
        let hybrid = format!("{}HybridAbi", m.pascal);
        let core = format!("NativeView{}AppleCore", m.swift_pascal);
        let swift = format!("NativeView{}Apple", m.swift_pascal);
        let mut headers = vec![format!("nv/{}/{}HybridAbi.generated.h", m.snake, m.pascal)];
        if m.has_wire {
            headers.push(format!("nv/{}/{}HybridWire.generated.h", m.snake, m.pascal));
        }
        headers.extend(strings(m.extra_headers));
        let extra_modules = match m.policy_module {
            Some((pm, extras)) => vec![policy_mod(pm, m.snake, extras)],
            None => Vec::new(),
        };
        specs.push(hybrid_abi(
            &hybrid,
            &format!("packages/modules/{}", m.dir),
            headers,
            extra_modules,
            m.symbol,
            m.service_macro,
        ));
        specs.push(TargetSpec {
            public_headers_path: m.core_public_headers.then_some("include"),
            c_header_search_paths: m.core_header_search.to_vec(),
            extra_include_copy: m.core_extra_copy.to_vec(),
            linker_frameworks: m.frameworks.to_vec(),
            ..target(&core, &format!("packages/modules/{}/apple/Sources/{core}", m.dir), m.core_deps)
        });
        let mut deps = vec![hybrid, core, "CNvAbi".into(), "NativeViewHost".into(), "NativeViewHostAbi".into()];
        if m.dir == "linking" {
            deps.insert(0, "NativeViewLinkingTables".into());
        }
        specs.push(TargetSpec {
            dependencies: deps,
            swift_defines: m.swift_defines.to_vec(),
            ..target(&swift, &format!("packages/modules/{}/apple/Sources/{swift}", m.dir), &[])
        });
    }

    // Notification Service Extension `.appex` product (Foundation + UserNotifications only).
    specs.push(TargetSpec {
        linker_frameworks: vec![("Foundation", ALL), ("UserNotifications", ALL)],
        ..target(
            "NativeViewNotificationsExtensionApple",
            "packages/modules/notifications/apple/Sources/NativeViewNotificationsExtensionApple",
            &[],
        )
    });

    for m in DIRECT_MODULES {
        let mut deps = Vec::new();
        if m.has_hybrid_abi {
            let hybrid = format!("{}HybridAbi", m.pascal);
            let mut headers = vec![format!("nv/{}/{}HybridAbi.generated.h", m.snake, m.pascal)];
            if m.has_wire {
                headers.push(format!("nv/{}/{}HybridWire.generated.h", m.snake, m.pascal));
            }
            specs.push(hybrid_abi(&hybrid, m.pkg_base, headers, Vec::new(), m.symbol, m.service_macro));
            deps.push(hybrid);
        }
        deps.extend(strings(m.extra_deps));
        deps.extend(strings(&["CNvAbi", "NativeViewHost", "NativeViewHostAbi"]));
        specs.push(TargetSpec {
            dependencies: deps,
            swift_defines: m.swift_defines.to_vec(),
            linker_frameworks: m.frameworks.to_vec(),
            ..target(m.target_name, &format!("{}/apple/Sources/{}", m.pkg_base, m.target_name), &[])
        });
    }

    for (dir, pascal, extra_watch_deps) in SWIFTUI_LEAF_MODULES {
        let apple = format!("NativeView{pascal}Apple");
        let watchos = format!("NativeView{pascal}WatchOS");
        specs.push(target(&apple, &format!("packages/modules/{dir}/apple/Sources/{apple}"), &["NativeViewHost"]));
        let mut wdeps = vec![apple, "NativeViewWatchOS".into(), "NativeViewHost".into()];
        wdeps.extend(strings(extra_watch_deps));
        specs.push(TargetSpec {
            dependencies: wdeps,
            ..target(&watchos, &format!("packages/modules/{dir}/watchos/Sources/{watchos}"), &[])
        });
    }

    specs.extend(specialized_targets());
    specs
}

fn specialized_targets() -> Vec<TargetSpec> {
    vec![
        // Assets AppleCore
        TargetSpec {
            public_headers_path: Some("include"),
            c_defines: vec![("NV_ALLOW_PRIVATE_APIS", "0")],
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL), ("CoreText", ALL)],
            ..target("NativeViewAssetsAppleCore", "packages/modules/assets/apple/Sources/NativeViewAssetsAppleCore", &[])
        },
        // Canvas
        TargetSpec {
            public_headers_path: Some("include"),
            c_defines: vec![("NV_ALLOW_PRIVATE_APIS", "0")],
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL)],
            ..target("NativeViewCanvasAppleCore", "packages/modules/canvas/apple/Sources/NativeViewCanvasAppleCore", &["CNvAbi"])
        },
        target(
            "NativeViewCanvasApple",
            "packages/modules/canvas/apple/Sources/NativeViewCanvasApple",
            &["NativeViewCanvasAppleCore", "NativeViewHost"],
        ),
        target(
            "NativeViewCanvasWatchOS",
            "packages/modules/canvas/watchos/Sources/NativeViewCanvasWatchOS",
            &["NativeViewCanvasAppleCore", "NativeViewCanvasApple", "NativeViewWatchOS", "NativeViewHost"],
        ),
        // Glass
        TargetSpec {
            public_headers_path: Some("include"),
            c_header_search_paths: vec!["cxx_include"],
            extra_include_copy: vec![("packages/modules/glass/cxx/include/nv", "cxx_include/nv", false)],
            linker_frameworks: QUARTZ_APPKIT_UIKIT.to_vec(),
            ..target("NativeViewGlassAppleCore", "packages/modules/glass/apple/Sources/NativeViewGlassAppleCore", &[])
        },
        target(
            "NativeViewGlassApple",
            "packages/modules/glass/apple/Sources/NativeViewGlassApple",
            &["NativeViewGlassAppleCore", "NativeViewHost"],
        ),
        target(
            "NativeViewGlassSwiftUI",
            "packages/modules/glass/swiftui/Sources/NativeViewGlassSwiftUI",
            &["NativeViewGlassApple", "NativeViewGlassAppleCore", "NativeViewHost"],
        ),
        target(
            "NativeViewGlassWatchOS",
            "packages/modules/glass/watchos/Sources/NativeViewGlassWatchOS",
            &["NativeViewGlassApple", "NativeViewGlassAppleCore", "NativeViewGlassSwiftUI", "NativeViewWatchOS", "NativeViewHost", "CNvAbi"],
        ),
        // Image
        TargetSpec {
            public_headers_path: Some("include"),
            c_header_search_paths: vec!["cxx_include"],
            extra_include_copy: vec![
                ("packages/modules/image/cxx/include/nv", "cxx_include/nv", false),
                ("packages/modules/assets/cxx/include/nv", "cxx_include/nv", false),
            ],
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL), ("ImageIO", ALL), ("UIKit", IOS_TV_VISION)],
            ..target("NativeViewAppleImageCore", "packages/modules/image/apple/Sources/NativeViewAppleImageCore", &["CNvAbi"])
        },
        target(
            "NativeViewImageApple",
            "packages/modules/image/apple/Sources/NativeViewImageApple",
            &["NativeViewHost", "NativeViewMediaFit"],
        ),
        target(
            "NativeViewImageWatchOS",
            "packages/modules/image/watchos/Sources/NativeViewImageWatchOS",
            &[
                "NativeViewAppleImageCore", "NativeViewImageApple", "NativeViewMediaFit",
                "NativeViewWatchOS", "NativeViewHost", "NativeViewHostAbi", "CNvAbi",
            ],
        ),
        // Lottie (ObjC++ core + SwiftUI + Direct)
        TargetSpec {
            public_headers_path: Some("include"),
            cxx_header_search_paths: vec!["cxx_include"],
            extra_include_copy: vec![("packages/modules/lottie/cxx/include/nv", "cxx_include/nv", true)],
            linker_frameworks: vec![
                ("Foundation", ALL), ("CoreGraphics", ALL), ("QuartzCore", NON_WATCH),
                ("CoreVideo", MAC), ("AppKit", MAC), ("UIKit", IOS_TV_VISION),
            ],
            ..target("NativeViewLottieAppleCore", "packages/modules/lottie/apple/Sources/NativeViewLottieAppleCore", &["CNvAbi"])
        },
        target(
            "NativeViewLottieApple",
            "packages/modules/lottie/apple/Sources/NativeViewLottieApple",
            &["NativeViewLottieAppleCore", "NativeViewLottieDirect", "NativeViewHost"],
        ),
        target(
            "NativeViewLottieSwiftUI",
            "packages/modules/lottie/swiftui/Sources/NativeViewLottieSwiftUI",
            &["NativeViewLottieApple", "NativeViewLottieAppleCore", "NativeViewLottieDirect", "NativeViewWatchOS", "NativeViewHost", "CNvAbi"],
        ),
        // Particles
        TargetSpec {
            public_headers_path: Some("include"),
            linker_frameworks: QUARTZ_APPKIT_UIKIT.to_vec(),
            ..target("NativeViewParticlesAppleCore", "packages/modules/particles/apple/Sources/NativeViewParticlesAppleCore", &[])
        },
        target(
            "NativeViewParticlesApple",
            "packages/modules/particles/apple/Sources/NativeViewParticlesApple",
            &["NativeViewParticlesAppleCore", "NativeViewHost"],
        ),
        // Shader
        TargetSpec {
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL), ("Metal", NON_WATCH)],
            ..target("NativeViewShaderApple", "packages/modules/shader/apple/Sources/NativeViewShaderApple", &["NativeViewHost", "CNvAbi"])
        },
        target(
            "NativeViewShaderSwiftUI",
            "packages/modules/shader/swiftui/Sources/NativeViewShaderSwiftUI",
            &["NativeViewShaderApple", "NativeViewHost"],
        ),
        target(
            "NativeViewShaderWatchOS",
            "packages/modules/shader/watchos/Sources/NativeViewShaderWatchOS",
            &["NativeViewShaderApple", "NativeViewWatchOS", "NativeViewHost", "CNvAbi"],
        ),
        // SVG (ObjC++ core + SwiftUI + WatchOS)
        TargetSpec {
            public_headers_path: Some("include"),
            cxx_header_search_paths: vec!["cxx_include"],
            extra_include_copy: vec![("packages/modules/svg/cxx/include/nv", "cxx_include/nv", true)],
            linker_frameworks: vec![("Foundation", ALL), ("CoreGraphics", ALL), ("CoreImage", NON_WATCH)],
            ..target("NativeViewSvgAppleCore", "packages/modules/svg/apple/Sources/NativeViewSvgAppleCore", &["CNvAbi"])
        },
        target(
            "NativeViewSvgApple",
            "packages/modules/svg/apple/Sources/NativeViewSvgApple",
            &["NativeViewSvgAppleCore", "NativeViewSvgDirect", "NativeViewHost"],
        ),
        target(
            "NativeViewSvgWatchOS",
            "packages/modules/svg/watchos/Sources/NativeViewSvgWatchOS",
            &["NativeViewSvgAppleCore", "NativeViewSvgApple", "NativeViewWatchOS", "NativeViewHost"],
        ),
        // Widgets + experimental chrono-archive
        hybrid_abi(
            "WidgetsHybridAbi",
            "packages/modules/widgets",
            vec!["nv/widgets/WidgetsHybridAbi.generated.h".into()],
            Vec::new(),
            "nv_mod_widgets_host_swift_abi_service_id",
            "NV_MOD_WIDGETS_HOST_SERVICE_ID",
        ),
        TargetSpec {
            public_headers_path: Some("include"),
            c_headers: Some(CHeaders {
                include_rel: "packages/modules/widgets/include".into(),
                headers: vec!["nv/widgets/scene.h".into()],
                extra_modules: Vec::new(),
                abi_c: "/* Compiles the widgets scene C header once inside SwiftPM. */\n\
                        #include \"nv/generated/nv_abi.generated.h\"\n#include \"nv/generated/nv_runtime_abi.generated.h\"\n\
                        #include \"nv/widgets/scene.h\"\n\nuint32_t nv_widgets_scene_abi_version(void) { return NV_ABI_VERSION; }\n"
                    .into(),
            }),
            ..target("CNvWidgetsScene", "packages/modules/widgets/apple/Sources/CNvWidgetsScene", &["CNvAbi"])
        },
        target("NativeViewWidgetsSharedApple", "packages/modules/widgets/apple/Sources/NativeViewWidgetsSharedApple", &["NativeViewHost"]),
        TargetSpec {
            swift_defines: vec!["NV_MODULE_AUTOREGISTER"],
            ..target(
                "NativeViewWidgetsHostApple",
                "packages/modules/widgets/apple/Sources/NativeViewWidgetsHostApple",
                &["NativeViewWidgetsSharedApple", "WidgetsHybridAbi", "CNvAbi", "NativeViewHost", "NativeViewHostAbi", "NvRuntime"],
            )
        },
        target(
            "NativeViewWidgetsProviderApple",
            "packages/modules/widgets/apple/Sources/NativeViewWidgetsProviderApple",
            &[
                "NativeViewWidgetsSharedApple", "CNvWidgetsScene", "CNvAbi", "NativeViewHost", "NativeViewHostAbi",
                "NativeViewAdaptivePaintApple", "NativeViewGlassApple", "NativeViewLinkingTables", "NativeViewMediaFit",
                "NativeViewImageApple", "NativeViewSvgApple", "NativeViewGaugeApple", "NativeViewProgressApple",
                "NativeViewDateTextApple", "NativeViewToggleApple",
            ],
        ),
        TargetSpec {
            public_headers_path: Some("include"),
            extra_include_copy: vec![("packages/modules/widgets/chrono-archive/include/nv", "include/nv", false)],
            modulemap_override: Some(ClangModule {
                name: "CNvChronoInterceptor".into(),
                headers: vec!["nv/widgets/chrono_archive/interceptor.h".into()],
            }),
            ..target(
                "CNvChronoInterceptor",
                "packages/modules/widgets/chrono-archive/apple/Sources/CNvChronoInterceptor",
                &["CNvAbi"],
            )
        },
        TargetSpec {
            swift_defines: vec!["NV_WIDGETS_CHRONO_EXPERIMENTAL"],
            ..target(
                "NativeViewWidgetsChronoExperimentalApple",
                "packages/modules/widgets/chrono-archive/apple/Sources/NativeViewWidgetsChronoExperimentalApple",
                &["CNvChronoInterceptor"],
            )
        },
        // Updater (policy C headers + Apple host + Direct-FFI Swift client)
        TargetSpec {
            public_headers_path: Some("include"),
            c_headers: Some(CHeaders {
                include_rel: "packages/modules/updater/cxx/include".into(),
                headers: vec![
                    "nv/updater/nv_updater_policy.generated.h".into(),
                    "nv/updater/policy.h".into(),
                ],
                extra_modules: Vec::new(),
                abi_c: "/* Compiles CNvUpdaterPolicy headers once inside SwiftPM. */\n\
                        #include \"nv/updater/policy.h\"\n\
                        typedef int nv_updater_policy_abi_anchor_t;\n"
                    .into(),
            }),
            ..target("CNvUpdaterPolicy", "packages/modules/updater/apple/Sources/CNvUpdaterPolicy", &[])
        },
        TargetSpec {
            linker_frameworks: vec![
                ("Foundation", ALL),
                ("AppKit", MAC),
                ("UIKit", IOS),
                ("StoreKit", IOS),
            ],
            ..target(
                "NativeViewUpdaterApple",
                "packages/modules/updater/apple/Sources/NativeViewUpdaterApple",
                &["CNvUpdaterPolicy"],
            )
        },
        TargetSpec {
            swift_defines: vec!["NV_NO_DIRECT_C_CLIENT"],
            linker_frameworks: vec![("Foundation", ALL)],
            ..target(
                "NativeViewUpdaterDirect",
                "packages/modules/updater/apple/Sources/NativeViewUpdaterDirect",
                &["NativeViewUpdaterApple", "CNvAbi", "NativeViewHost", "NativeViewHostAbi"],
            )
        },
        // Standard pack umbrella (all 10 OS modules + all 19 WatchOS visual leaves + NvRuntime).
        target(
            "NativeViewStandardSwift",
            "packages/packs/standard-swift/Sources/NativeViewStandardSwift",
            &[
                "NativeViewWatchOS", "CNvAbi", "NativeViewHost", "NativeViewHostAbi", "NvRuntime",
                "NativeViewClipboardApple", "NativeViewFilesystemApple", "NativeViewSecureStoreApple",
                "NativeViewLinkingApple", "NativeViewSystemEnvApple", "NativeViewHapticsApple",
                "NativeViewNotificationsApple", "DesktopMenuHybridAbi", "NativeViewDesktopMenuApple",
                "CameraHybridAbi", "NativeViewCameraApple", "AppSceneHybridAbi", "NativeViewAppSceneApple",
                "NativeViewSvgWatchOS", "NativeViewImageWatchOS", "NativeViewCanvasWatchOS", "NativeViewShaderWatchOS",
                "NativeViewToggleWatchOS", "NativeViewGaugeWatchOS", "NativeViewProgressWatchOS",
                "NativeViewCheckboxWatchOS", "NativeViewSliderWatchOS", "NativeViewSelectWatchOS",
                "NativeViewTimePickerWatchOS", "NativeViewStepperWatchOS", "NativeViewSegmentedControlWatchOS",
                "NativeViewDateTextWatchOS", "NativeViewChartsWatchOS", "NativeViewTextInputWatchOS",
                "NativeViewButtonWatchOS", "NativeViewGlassWatchOS", "NativeViewContextMenuWatchOS",
            ],
        ),
    ]
}
