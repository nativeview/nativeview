//! Target specification types, exported product catalog, and `Package.swift` renderer for the
//! unified NativeView SwiftPM mirror (`nativeview/nativeview-swift`).

use crate::util::{fail, Res};

pub const CNV_ABI_HEADERS: &[&str] = &[
    "nv_abi.generated.h",
    "nv_tables.generated.h",
    "nv_runtime_abi.generated.h",
    "nv_wire_c11.generated.h",
];

pub const CNV_ABI_MODULE_HOST_HEADER: &str = "nv/host/private_api.h";

/// All 118 library products exported by the unified `nativeview-swift` manifest (117 products
/// across all 67 Apple/Swift packages in `packages/{core,backends,framework,modules,packs}` plus
/// the `NvRuntime` binary target product), in deterministic order.
pub const LIBRARY_PRODUCTS: &[&str] = &[
    // Core + runtime binary
    "CNvAbi",
    "NativeViewHost",
    "NativeViewHostAbi",
    "NvRuntime",
    // Backends
    "NativeViewAppleCore",
    "NativeViewAppleSurface",
    "NativeViewApple",
    "NativeViewWatchOS",
    // Framework libraries
    "NativeViewI18nDirect",
    "NativeViewMathDirect",
    "NativeViewMdxDirect",
    "NativeViewQueryDirect",
    "NativeViewRouterDirect",
    "NativeViewSyncDirect",
    "NativeViewVaultDirect",
    // OS Direct-FFI modules
    "AppSceneHybridAbi",
    "NativeViewAppSceneApple",
    "CameraHybridAbi",
    "NativeViewCameraAppleCore",
    "NativeViewCameraApple",
    "NativeViewClipboardApple",
    "DesktopMenuHybridAbi",
    "NativeViewDesktopMenuApple",
    "NativeViewFilesystemApple",
    "NativeViewHapticsApple",
    "NativeViewLinkingTables",
    "NativeViewLinkingApple",
    "NativeViewMediaPickerApple",
    "NativeViewNotificationsApple",
    "NativeViewNotificationsExtensionApple",
    "NativeViewSecureStoreApple",
    "NativeViewShareApple",
    "NativeViewSplashApple",
    "NativeViewSystemEnvApple",
    "VideoHybridAbi",
    "NativeViewVideoAppleCore",
    "NativeViewVideoApple",
    "NativeViewWebAuthApple",
    "WebviewHybridAbi",
    "NativeViewWebViewAppleCore",
    "NativeViewWebViewApple",
    // Direct-only & HybridAbi+Swift modules
    "NativeViewAiApple",
    "NativeViewAppLifecycleApple",
    "NativeViewAudioApple",
    "NativeViewBiometricsApple",
    "NativeViewDragOutApple",
    "NativeViewFontsApple",
    "NativeViewLocationApple",
    "NativeViewNetworkApple",
    "NativeViewPermissionsApple",
    "NativeViewPrintApple",
    "NativeViewSensorsApple",
    "NativeViewWebSocket",
    "NativeViewDocumentExtractDirect",
    "NativeViewGesturesDirect",
    "NativeViewGpuCanvasApple",
    "NativeViewGraphLayoutDirect",
    "NativeViewHttpDirect",
    "NativeViewIconsDirect",
    "NativeViewMotionDirect",
    "NativeViewShortcutsDirect",
    "NativeViewStorageApple",
    "NativeViewStorageDirect",
    "NativeViewTvDirect",
    "NativeViewUpdaterApple",
    "NativeViewUpdaterDirect",
    // SwiftUI Apple + WatchOS leaves
    "NativeViewButtonApple",
    "NativeViewButtonWatchOS",
    "NativeViewChartsApple",
    "NativeViewChartsWatchOS",
    "NativeViewChartsDirect",
    "NativeViewCheckboxApple",
    "NativeViewCheckboxWatchOS",
    "NativeViewContextMenuApple",
    "NativeViewContextMenuWatchOS",
    "NativeViewDateTextApple",
    "NativeViewDateTextWatchOS",
    "NativeViewGaugeApple",
    "NativeViewGaugeWatchOS",
    "NativeViewProgressApple",
    "NativeViewProgressWatchOS",
    "NativeViewSegmentedControlApple",
    "NativeViewSegmentedControlWatchOS",
    "NativeViewSelectApple",
    "NativeViewSelectWatchOS",
    "NativeViewSliderApple",
    "NativeViewSliderWatchOS",
    "NativeViewStepperApple",
    "NativeViewStepperWatchOS",
    "NativeViewTextInputApple",
    "NativeViewTextInputWatchOS",
    "NativeViewTimePickerApple",
    "NativeViewTimePickerWatchOS",
    "NativeViewToggleApple",
    "NativeViewToggleWatchOS",
    // Apple-only SwiftUI leaves
    "NativeViewAdaptivePaintApple",
    "NativeViewColorPickerApple",
    "NativeViewDatePickerApple",
    "NativeViewNativeComponentApple",
    // Specialized visual / media / widgets modules
    "NativeViewAssetsAppleCore",
    "NativeViewAssetsDirect",
    "NativeViewCanvasAppleCore",
    "NativeViewCanvasApple",
    "NativeViewCanvasWatchOS",
    "NativeViewGlassAppleCore",
    "NativeViewGlassApple",
    "NativeViewGlassSwiftUI",
    "NativeViewGlassWatchOS",
    "NativeViewAppleImageCore",
    "NativeViewImageApple",
    "NativeViewImageWatchOS",
    "NativeViewLottieAppleCore",
    "NativeViewLottieApple",
    "NativeViewLottieSwiftUI",
    "NativeViewLottieDirect",
    "NativeViewMediaFit",
    "NativeViewMediaFitDirect",
    "NativeViewParticlesAppleCore",
    "NativeViewParticlesApple",
    "NativeViewShaderApple",
    "NativeViewShaderSwiftUI",
    "NativeViewShaderWatchOS",
    "NativeViewSvgAppleCore",
    "NativeViewSvgApple",
    "NativeViewSvgWatchOS",
    "NativeViewSvgDirect",
    "NativeViewWidgetsSharedApple",
    "NativeViewWidgetsHostApple",
    "NativeViewWidgetsProviderApple",
    "NativeViewWidgetsChronoExperimentalApple",
    // Umbrella pack
    "NativeViewStandardSwift",
];

/// A linked framework, optionally restricted to specific platforms (`.macOS`, `.iOS`, ...).
pub type Framework = (&'static str, &'static [&'static str]);

/// An extra header directory copy `(repo_rel_src, target_rel_dst, include_hpp)`.
pub type ExtraCopy = (&'static str, &'static str, bool);

/// A Clang module definition emitted into a C target's `include/module.modulemap`.
#[derive(Debug, Clone)]
pub struct ClangModule {
    pub name: String,
    pub headers: Vec<String>,
}

/// A C header-only/ABI target compiled from module headers (`include/` + `module.modulemap` + `abi.c`).
#[derive(Debug, Clone)]
pub struct CHeaders {
    pub include_rel: String,
    pub headers: Vec<String>,
    pub extra_modules: Vec<ClangModule>,
    pub abi_c: String,
}

#[derive(Debug, Clone, Default)]
pub struct TargetSpec {
    pub name: String,
    pub source_rel: String,
    /// Optional selective relative subpaths (files or directories) under `source_rel` to stage
    /// instead of copying the entire `source_rel` directory.
    pub source_entries: Vec<&'static str>,
    pub dependencies: Vec<String>,
    pub public_headers_path: Option<&'static str>,
    pub c_defines: Vec<(&'static str, &'static str)>,
    pub c_header_search_paths: Vec<&'static str>,
    pub cxx_defines: Vec<(&'static str, &'static str)>,
    pub cxx_header_search_paths: Vec<&'static str>,
    pub swift_defines: Vec<&'static str>,
    pub swift_language_mode: Option<&'static str>,
    pub linker_frameworks: Vec<Framework>,
    pub c_headers: Option<CHeaders>,
    pub extra_include_copy: Vec<ExtraCopy>,
    /// Optional replacement `include/module.modulemap` content for a source-based C/ObjC target
    /// whose monorepo modulemap uses `extern module`.
    pub modulemap_override: Option<ClangModule>,
}

fn push_settings(l: &mut Vec<String>, key: &str, entries: Vec<String>, more: bool) {
    if entries.is_empty() {
        return;
    }
    let comma = if more { "," } else { "" };
    if entries.len() == 1 {
        l.push(format!("            {key}: [{}]{comma}", entries[0]));
    } else {
        l.push(format!("            {key}: ["));
        for e in entries {
            l.push(format!("                {e},"));
        }
        l.push(format!("            ]{comma}"));
    }
}

/// Renders the unified Swift 6.0 `Package.swift` manifest for all 118 products and staged targets.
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
    for product in LIBRARY_PRODUCTS {
        if !known.contains(product) {
            return fail(format!("library product '{product}' was not staged"));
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
        let mut c_entries: Vec<String> = s
            .c_defines
            .iter()
            .map(|(k, v)| format!(".define(\"{k}\", to: \"{v}\")"))
            .collect();
        c_entries.extend(s.c_header_search_paths.iter().map(|p| format!(".headerSearchPath(\"{p}\")")));
        let mut cxx_entries: Vec<String> = s
            .cxx_defines
            .iter()
            .map(|(k, v)| format!(".define(\"{k}\", to: \"{v}\")"))
            .collect();
        cxx_entries.extend(s.cxx_header_search_paths.iter().map(|p| format!(".headerSearchPath(\"{p}\")")));
        let mut swift_entries: Vec<String> = s.swift_defines.iter().map(|d| format!(".define(\"{d}\")")).collect();
        if let Some(mode) = s.swift_language_mode {
            swift_entries.push(format!(".swiftLanguageMode({mode})"));
        }
        let has_hdr = s.public_headers_path.is_some();
        let has_c = !c_entries.is_empty();
        let has_cxx = !cxx_entries.is_empty();
        let has_swift = !swift_entries.is_empty();
        let has_fw = !s.linker_frameworks.is_empty();

        let comma = |more: bool| if more { "," } else { "" };
        l.push(format!(
            "            path: \"Sources/{}\"{}",
            s.name,
            comma(has_hdr || has_c || has_cxx || has_swift || has_fw)
        ));
        if let Some(h) = s.public_headers_path {
            l.push(format!("            publicHeadersPath: \"{h}\"{}", comma(has_c || has_cxx || has_swift || has_fw)));
        }
        push_settings(&mut l, "cSettings", c_entries, has_cxx || has_swift || has_fw);
        push_settings(&mut l, "cxxSettings", cxx_entries, has_swift || has_fw);
        push_settings(&mut l, "swiftSettings", swift_entries, has_fw);
        if has_fw {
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
    l.extend(["    ],", "    swiftLanguageModes: [.v6],", "    cxxLanguageStandard: .cxx20", ")", ""].map(String::from));
    Ok(l.join("\n"))
}
