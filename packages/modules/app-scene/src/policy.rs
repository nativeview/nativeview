//! Single-source policy constants for `app-scene` (`[INV:host-policy-single-source]`).
//!
//! Registered in `packages/tools/cli/src/policy_registry.rs` so `nv codegen abi` renders
//! identical constants into host languages with zero hand-copied values.

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Multi-surface flyout geometry, tray debounce, and tray icon caps (`nativeview_app_scene::policy`).
    pub policy APP_SCENE_POLICY = "app-scene" in PolicyHome::Module("app-scene"), consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/modules/app-scene/cxx/include/" },
    ];
    /// Minimum gap in logical pixels between an anchored flyout and display work-area edges.
    pub const FLYOUT_SCREEN_MARGIN_PX: u32 = 8;
    /// Default gap in logical pixels between an anchored flyout and its status-item or anchor rect.
    pub const FLYOUT_ANCHOR_GAP_PX: u32 = 6;
    /// Default debounce window (milliseconds) suppressing outside-click dismiss + status-item reopen bounce.
    pub const TRAY_TOGGLE_DEBOUNCE_MS: u64 = 200;
    /// Maximum number of rasterized icon frames accepted per status item.
    pub const MAX_TRAY_ICON_FRAMES: usize = 4;
    /// Maximum width/height in pixels of a single rasterized tray icon frame.
    pub const MAX_TRAY_ICON_DIM_PX: u32 = 256;
}

nativeview_abi::nv_policy! {
    /// Cross-host ingress validation limits for `app-scene` surfaces (`nativeview_app_scene::policy`).
    pub policy APP_SCENE_SURFACE_POLICY = "app-scene-surface" in PolicyHome::Module("app-scene"), consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/modules/app-scene/cxx/include/" },
        PolicyConsumer { lang: PolicyLang::Kotlin, path: "packages/modules/app-scene/android/src/main/kotlin/" },
    ];
    /// Maximum UTF-8 byte length of a logical `surface_key`.
    pub const MAX_SURFACE_KEY_BYTES: usize = 128;
    /// Maximum UTF-8 byte length of a window/surface title.
    pub const MAX_WINDOW_TITLE_BYTES: usize = 16_384;
    /// Maximum UTF-8 byte length for an app badge string.
    pub const MAX_APP_BADGE_BYTES: usize = 64;
    /// Maximum initial props payload accepted on a single `open_surface` call (1 MiB).
    pub const MAX_INITIAL_PROPS_BYTES: usize = 1024 * 1024;
    /// Bitmask of all valid `WindowFlags` bits accepted by `open_surface`.
    pub const VALID_WINDOW_FLAGS_MASK: u32 = 0x1FF;
}

const _: () = {
    assert!(
        FLYOUT_SCREEN_MARGIN_PX as f32 == nativeview_interop::DEFAULT_FLYOUT_SCREEN_MARGIN_PX
    );
    assert!(
        FLYOUT_ANCHOR_GAP_PX as f32 == nativeview_interop::DEFAULT_FLYOUT_ANCHOR_GAP_PX
    );
    assert!(TRAY_TOGGLE_DEBOUNCE_MS == nativeview_interop::DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS);
    assert!(VALID_WINDOW_FLAGS_MASK == nativeview_interop::WindowFlags::ALL.bits());
};
