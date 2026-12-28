//! Data-driven catalog of Direct-FFI OS modules, Direct-only framework/module libraries, and
//! SwiftUI leaves staged into the unified `nativeview-swift` SwiftPM mirror.

use super::spec::{ExtraCopy, Framework};

pub const ALL: &[&str] = &[];
pub const MAC: &[&str] = &[".macOS"];
pub const IOS: &[&str] = &[".iOS"];
pub const WATCH: &[&str] = &[".watchOS"];
pub const IOS_VISION: &[&str] = &[".iOS", ".visionOS"];
pub const IOS_TV_VISION: &[&str] = &[".iOS", ".tvOS", ".visionOS"];
pub const MAC_IOS_VISION: &[&str] = &[".macOS", ".iOS", ".visionOS"];
pub const NON_WATCH: &[&str] = &[".macOS", ".iOS", ".tvOS", ".visionOS"];

pub const APPKIT_UIKIT_VISION: &[Framework] = &[("Foundation", ALL), ("AppKit", MAC), ("UIKit", IOS_VISION)];
pub const QUARTZ_APPKIT_UIKIT: &[Framework] =
    &[("Foundation", ALL), ("QuartzCore", NON_WATCH), ("AppKit", MAC), ("UIKit", IOS_TV_VISION)];

pub const DIRECT_NO_C_AUTO: &[&str] = &["NV_NO_DIRECT_C_CLIENT", "NV_MODULE_AUTOREGISTER"];
pub const DIRECT_NO_C: &[&str] = &["NV_NO_DIRECT_C_CLIENT"];

pub struct OsModule {
    pub dir: &'static str,
    pub pascal: &'static str,
    pub swift_pascal: &'static str,
    pub snake: &'static str,
    pub service_macro: &'static str,
    pub symbol: &'static str,
    pub has_wire: bool,
    pub extra_headers: &'static [&'static str],
    pub policy_module: Option<(&'static str, &'static [&'static str])>,
    pub core_deps: &'static [&'static str],
    pub core_public_headers: bool,
    pub core_extra_copy: &'static [ExtraCopy],
    pub core_header_search: &'static [&'static str],
    pub frameworks: &'static [Framework],
    pub swift_defines: &'static [&'static str],
}

/// All 16 Direct-FFI OS modules (`HybridAbi` + `AppleCore` + `Apple` Swift wrapper).
pub const OS_MODULES: &[OsModule] = &[
    OsModule {
        dir: "app-scene", pascal: "AppScene", swift_pascal: "AppScene", snake: "app_scene",
        service_macro: "NV_MOD_APP_SCENE_SERVICE_ID", symbol: "nv_app_scene_service_id",
        has_wire: true,
        extra_headers: &[
            "nv/app_scene/nv_app_scene_policy.generated.h",
            "nv/app_scene/nv_app_scene_surface_policy.generated.h",
            "nv/app_scene/policy.h",
        ],
        policy_module: None, core_deps: &[], core_public_headers: false, core_extra_copy: &[],
        core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC), ("QuartzCore", MAC)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "camera", pascal: "Camera", swift_pascal: "Camera", snake: "camera",
        service_macro: "NV_MOD_CAMERA_SERVICE_ID", symbol: "nv_mod_camera_swift_abi_service_id",
        has_wire: true, extra_headers: &[],
        policy_module: Some(("CameraPolicyAbi", &["nv_camera_barcode_policy.generated.h"])),
        core_deps: &["CameraHybridAbi", "CNvAbi"], core_public_headers: false, core_extra_copy: &[],
        core_header_search: &[],
        frameworks: &[
            ("Foundation", ALL), ("AVFoundation", NON_WATCH), ("CoreMedia", ALL), ("CoreVideo", ALL),
            ("ImageIO", ALL), ("QuartzCore", NON_WATCH), ("VideoToolbox", NON_WATCH),
            ("AppKit", MAC), ("UIKit", IOS_TV_VISION),
        ],
        swift_defines: &[],
    },
    OsModule {
        dir: "clipboard", pascal: "Clipboard", swift_pascal: "Clipboard", snake: "clipboard",
        service_macro: "NV_MOD_CLIPBOARD_SERVICE_ID", symbol: "nv_mod_clipboard_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &["CNvAbi"],
        core_public_headers: false, core_extra_copy: &[], core_header_search: &[],
        frameworks: APPKIT_UIKIT_VISION, swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "desktop-menu", pascal: "DesktopMenu", swift_pascal: "DesktopMenu", snake: "desktop_menu",
        service_macro: "NV_MOD_DESKTOP_MENU_SERVICE_ID", symbol: "nv_desktop_menu_service_id",
        has_wire: true, extra_headers: &["nv/desktop_menu/nv_desktop_menu_core_abi.generated.h"],
        policy_module: None, core_deps: &["DesktopMenuHybridAbi", "CNvAbi"], core_public_headers: false,
        core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "filesystem", pascal: "Filesystem", swift_pascal: "Filesystem", snake: "filesystem",
        service_macro: "NV_MOD_FILESYSTEM_SERVICE_ID", symbol: "nv_mod_filesystem_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &["CNvAbi"],
        core_public_headers: false, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("UniformTypeIdentifiers", ALL), ("AppKit", MAC), ("UIKit", IOS_TV_VISION)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "haptics", pascal: "Haptics", swift_pascal: "Haptics", snake: "haptics",
        service_macro: "NV_MOD_HAPTICS_SERVICE_ID", symbol: "nv_mod_haptics_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: false, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC), ("UIKit", IOS), ("WatchKit", WATCH)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "linking", pascal: "Linking", swift_pascal: "Linking", snake: "linking",
        service_macro: "NV_MOD_LINKING_SERVICE_ID", symbol: "nv_mod_linking_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: false, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC), ("UIKit", IOS_TV_VISION), ("StoreKit", IOS)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "media-picker", pascal: "MediaPicker", swift_pascal: "MediaPicker", snake: "media_picker",
        service_macro: "NV_MOD_MEDIA_PICKER_SERVICE_ID", symbol: "nv_mod_media_picker_swift_abi_service_id",
        has_wire: false, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: false,
        core_extra_copy: &[("packages/modules/media-picker/cxx/include/nv", "cxx_include/nv", false)],
        core_header_search: &["cxx_include"],
        frameworks: &[
            ("Foundation", ALL), ("ImageIO", ALL), ("UniformTypeIdentifiers", ALL),
            ("PhotosUI", IOS), ("UIKit", IOS), ("AppKit", MAC),
        ],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "notifications", pascal: "Notifications", swift_pascal: "Notifications", snake: "notifications",
        service_macro: "NV_MOD_NOTIFICATIONS_SERVICE_ID", symbol: "nv_mod_notifications_swift_abi_service_id",
        has_wire: true, extra_headers: &[],
        policy_module: Some(("NotificationsPolicy", &["validation.h"])),
        core_deps: &["CNvAbi", "NotificationsHybridAbi"], core_public_headers: false,
        core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("UserNotifications", ALL)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "secure-store", pascal: "SecureStore", swift_pascal: "SecureStore", snake: "secure_store",
        service_macro: "NV_MOD_SECURE_STORE_SERVICE_ID", symbol: "nv_mod_secure_store_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: false, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("CoreFoundation", ALL), ("Security", ALL)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "share", pascal: "Share", swift_pascal: "Share", snake: "share",
        service_macro: "NV_MOD_SHARE_SERVICE_ID", symbol: "nv_mod_share_swift_abi_service_id",
        has_wire: true, extra_headers: &[],
        policy_module: Some(("SharePolicy", &["validation.h", "attachment.h"])),
        core_deps: &["CNvAbi", "ShareHybridAbi"], core_public_headers: false,
        core_extra_copy: &[], core_header_search: &[],
        frameworks: APPKIT_UIKIT_VISION, swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "splash", pascal: "Splash", swift_pascal: "Splash", snake: "splash",
        service_macro: "NV_MOD_SPLASH_SERVICE_ID", symbol: "nv_mod_splash_swift_abi_service_id",
        has_wire: false, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: false,
        core_extra_copy: &[("packages/modules/splash/cxx/include/nv", "cxx_include/nv", false)],
        core_header_search: &["cxx_include"],
        frameworks: QUARTZ_APPKIT_UIKIT, swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "system-env", pascal: "SystemEnv", swift_pascal: "SystemEnv", snake: "system_env",
        service_macro: "NV_MOD_SYSTEM_ENV_SERVICE_ID", symbol: "nv_mod_system_env_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: false, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC), ("UIKit", IOS_TV_VISION), ("WatchKit", WATCH)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "video", pascal: "Video", swift_pascal: "Video", snake: "video",
        service_macro: "NV_MOD_VIDEO_SERVICE_ID", symbol: "nv_video_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: true, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[
            ("Foundation", ALL), ("AVFoundation", NON_WATCH), ("CoreMedia", NON_WATCH),
            ("QuartzCore", NON_WATCH), ("AppKit", MAC), ("UIKit", IOS_TV_VISION),
        ],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "web-auth", pascal: "WebAuth", swift_pascal: "WebAuth", snake: "web_auth",
        service_macro: "NV_MOD_WEB_AUTH_SERVICE_ID", symbol: "nv_mod_web_auth_swift_abi_service_id",
        has_wire: true, extra_headers: &[],
        policy_module: Some(("WebAuthPolicy", &["validation.h"])),
        core_deps: &["CNvAbi", "WebAuthHybridAbi"], core_public_headers: false,
        core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AuthenticationServices", ALL), ("AppKit", MAC), ("UIKit", IOS_VISION)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
    OsModule {
        dir: "webview", pascal: "Webview", swift_pascal: "WebView", snake: "webview",
        service_macro: "NV_MOD_WEB_VIEW_SERVICE_ID", symbol: "nv_mod_webview_swift_abi_service_id",
        has_wire: true, extra_headers: &[], policy_module: None, core_deps: &[],
        core_public_headers: true, core_extra_copy: &[], core_header_search: &[],
        frameworks: &[("Foundation", ALL), ("AppKit", MAC), ("UIKit", IOS_TV_VISION), ("WebKit", MAC_IOS_VISION)],
        swift_defines: &["NV_MODULE_AUTOREGISTER"],
    },
];

pub struct DirectModule {
    pub pkg_base: &'static str,
    pub pascal: &'static str,
    pub snake: &'static str,
    pub target_name: &'static str,
    pub has_hybrid_abi: bool,
    pub has_wire: bool,
    pub service_macro: &'static str,
    pub symbol: &'static str,
    pub extra_deps: &'static [&'static str],
    pub swift_defines: &'static [&'static str],
    pub frameworks: &'static [Framework],
}

/// Framework & capability Direct-FFI Swift modules without an Objective-C AppleCore target.
pub const DIRECT_MODULES: &[DirectModule] = &[
    // 7 framework libraries
    DirectModule {
        pkg_base: "packages/framework/i18n", pascal: "I18n", snake: "i18n", target_name: "NativeViewI18nDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_I18N_SERVICE_ID",
        symbol: "nv_mod_i18n_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/framework/math", pascal: "Math", snake: "math", target_name: "NativeViewMathDirect",
        has_hybrid_abi: false, has_wire: false, service_macro: "", symbol: "",
        extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/framework/mdx", pascal: "Mdx", snake: "mdx", target_name: "NativeViewMdxDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_MDX_SERVICE_ID",
        symbol: "nv_mod_mdx_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/framework/query", pascal: "Query", snake: "query", target_name: "NativeViewQueryDirect",
        has_hybrid_abi: false, has_wire: false, service_macro: "", symbol: "",
        extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/framework/router", pascal: "Router", snake: "router", target_name: "NativeViewRouterDirect",
        has_hybrid_abi: false, has_wire: false, service_macro: "", symbol: "",
        extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/framework/sync", pascal: "Sync", snake: "sync", target_name: "NativeViewSyncDirect",
        has_hybrid_abi: false, has_wire: false, service_macro: "", symbol: "",
        extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/framework/vault", pascal: "Vault", snake: "vault", target_name: "NativeViewVaultDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_VAULT_SERVICE_ID",
        symbol: "nv_mod_vault_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    // Capability Direct / HybridAbi-only modules
    DirectModule {
        pkg_base: "packages/modules/ai", pascal: "Ai", snake: "ai", target_name: "NativeViewAiApple",
        has_hybrid_abi: true, has_wire: false, service_macro: "NV_MOD_AI_SERVICE_ID",
        symbol: "nv_mod_ai_swift_abi_service_id", extra_deps: &[], swift_defines: &["NV_MODULE_AUTOREGISTER"], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/app-lifecycle", pascal: "AppLifecycle", snake: "app_lifecycle",
        target_name: "NativeViewAppLifecycleApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_APP_LIFECYCLE_SERVICE_ID", symbol: "nv_mod_app_lifecycle_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/audio", pascal: "Audio", snake: "audio",
        target_name: "NativeViewAudioApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_AUDIO_SERVICE_ID", symbol: "nv_mod_audio_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/biometrics", pascal: "Biometrics", snake: "biometrics",
        target_name: "NativeViewBiometricsApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_BIOMETRICS_SERVICE_ID", symbol: "nv_mod_biometrics_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/drag-out", pascal: "DragOut", snake: "drag_out",
        target_name: "NativeViewDragOutApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_DRAG_OUT_SERVICE_ID", symbol: "nv_mod_drag_out_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/fonts", pascal: "Fonts", snake: "fonts",
        target_name: "NativeViewFontsApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_FONTS_SERVICE_ID", symbol: "nv_mod_fonts_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/location", pascal: "Location", snake: "location",
        target_name: "NativeViewLocationApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_LOCATION_SERVICE_ID", symbol: "nv_mod_location_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/network", pascal: "Network", snake: "network",
        target_name: "NativeViewNetworkApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_NETWORK_SERVICE_ID", symbol: "nv_mod_network_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/permissions", pascal: "Permissions", snake: "permissions",
        target_name: "NativeViewPermissionsApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_PERMISSIONS_SERVICE_ID", symbol: "nv_mod_permissions_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/print", pascal: "Print", snake: "print",
        target_name: "NativeViewPrintApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_PRINT_SERVICE_ID", symbol: "nv_mod_print_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/sensors", pascal: "Sensors", snake: "sensors",
        target_name: "NativeViewSensorsApple", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_SENSORS_SERVICE_ID", symbol: "nv_mod_sensors_swift_abi_service_id",
        extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/websocket", pascal: "WebSocket", snake: "websocket",
        target_name: "NativeViewWebSocket", has_hybrid_abi: false, has_wire: false,
        service_macro: "", symbol: "", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/assets", pascal: "Assets", snake: "assets", target_name: "NativeViewAssetsDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_ASSETS_SERVICE_ID",
        symbol: "nv_mod_assets_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/charts", pascal: "Charts", snake: "charts", target_name: "NativeViewChartsDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_CHARTS_SERVICE_ID",
        symbol: "nv_mod_charts_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/document-extract", pascal: "DocumentExtract", snake: "document_extract",
        target_name: "NativeViewDocumentExtractDirect", has_hybrid_abi: false, has_wire: false,
        service_macro: "", symbol: "", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/gestures", pascal: "Gestures", snake: "gestures", target_name: "NativeViewGesturesDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_GESTURES_SERVICE_ID",
        symbol: "nv_mod_gestures_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/gpu-canvas", pascal: "GpuCanvas", snake: "gpu_canvas", target_name: "NativeViewGpuCanvasApple",
        has_hybrid_abi: true, has_wire: false, service_macro: "NV_MOD_GPU_SURFACE_SERVICE_ID",
        symbol: "nv_mod_gpu_surface_swift_abi_service_id", extra_deps: &[], swift_defines: &[], frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/graph-layout", pascal: "GraphLayout", snake: "graph_layout",
        target_name: "NativeViewGraphLayoutDirect", has_hybrid_abi: true, has_wire: true,
        service_macro: "NV_MOD_GRAPH_LAYOUT_SERVICE_ID", symbol: "nv_mod_graph_layout_swift_abi_service_id",
        extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/http", pascal: "Http", snake: "http", target_name: "NativeViewHttpDirect",
        has_hybrid_abi: false, has_wire: false, service_macro: "", symbol: "", extra_deps: &[],
        swift_defines: DIRECT_NO_C_AUTO,
        frameworks: &[("Foundation", ALL), ("Security", ALL), ("WebKit", MAC_IOS_VISION)],
    },
    DirectModule {
        pkg_base: "packages/modules/icons", pascal: "Icons", snake: "icons", target_name: "NativeViewIconsDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_ICONS_SERVICE_ID",
        symbol: "nv_mod_icons_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/lottie", pascal: "Lottie", snake: "lottie", target_name: "NativeViewLottieDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_LOTTIE_SERVICE_ID",
        symbol: "nv_mod_lottie_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/media-fit", pascal: "MediaFit", snake: "media_fit", target_name: "NativeViewMediaFitDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_MEDIA_FIT_SERVICE_ID",
        symbol: "nv_mod_media_fit_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/motion", pascal: "Motion", snake: "motion", target_name: "NativeViewMotionDirect",
        has_hybrid_abi: true, has_wire: false, service_macro: "NV_MOD_MOTION_SERVICE_ID",
        symbol: "nv_mod_motion_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/shortcuts", pascal: "Shortcuts", snake: "shortcuts", target_name: "NativeViewShortcutsDirect",
        has_hybrid_abi: true, has_wire: false, service_macro: "NV_MOD_SHORTCUTS_SERVICE_ID",
        symbol: "nv_mod_shortcuts_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/storage", pascal: "Storage", snake: "storage", target_name: "NativeViewStorageDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_STORAGE_SERVICE_ID",
        symbol: "nv_mod_storage_swift_abi_service_id", extra_deps: &["NativeViewStorageApple"],
        swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/svg", pascal: "Svg", snake: "svg", target_name: "NativeViewSvgDirect",
        has_hybrid_abi: true, has_wire: true, service_macro: "NV_MOD_SVG_SERVICE_ID",
        symbol: "nv_mod_svg_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C_AUTO, frameworks: &[],
    },
    DirectModule {
        pkg_base: "packages/modules/tv", pascal: "Tv", snake: "tv", target_name: "NativeViewTvDirect",
        has_hybrid_abi: true, has_wire: false, service_macro: "NV_MOD_TV_SERVICE_ID",
        symbol: "nv_mod_tv_swift_abi_service_id", extra_deps: &[], swift_defines: DIRECT_NO_C, frameworks: &[],
    },
];

/// SwiftUI leaf modules with both `Apple` and `WatchOS` targets: `(dir, pascal, extra_watchos_deps)`.
pub const SWIFTUI_LEAF_MODULES: &[(&str, &str, &[&str])] = &[
    ("button", "Button", &["NativeViewHostAbi", "CNvAbi"]),
    ("charts", "Charts", &[]),
    ("checkbox", "Checkbox", &["NativeViewHostAbi"]),
    ("context-menu", "ContextMenu", &[]),
    ("date-text", "DateText", &[]),
    ("gauge", "Gauge", &[]),
    ("progress", "Progress", &["NativeViewHostAbi"]),
    ("segmented-control", "SegmentedControl", &["NativeViewHostAbi"]),
    ("select", "Select", &["NativeViewHostAbi"]),
    ("slider", "Slider", &["NativeViewHostAbi"]),
    ("stepper", "Stepper", &["NativeViewHostAbi"]),
    ("text-input", "TextInput", &["CNvAbi"]),
    ("time-picker", "TimePicker", &["NativeViewHostAbi"]),
    ("toggle", "Toggle", &["NativeViewHostAbi"]),
];

/// Pure SwiftUI Apple-only leaf modules (no WatchOS target).
pub const APPLE_ONLY_LEAVES: &[(&str, &str)] = &[
    ("adaptive-paint", "AdaptivePaint"),
    ("color-picker", "ColorPicker"),
    ("date-picker", "DatePicker"),
    ("native-component", "NativeComponent"),
    ("storage", "Storage"),
];
