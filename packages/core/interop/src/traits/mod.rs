//! Unified Extensible Environment & `TraitKey` System.
//!
//! Combines SwiftUI `EnvironmentValues`, Jetpack Compose `CompositionLocal`, and CSS
//! `@media`/`@container` queries into a binary, zero-allocation fast-path trait engine:
//! - 23 built-in traits live directly inside a compact `Copy` [`BuiltinTraits`] struct (`O(1)`
//!   field access, zero hashing/boxing).
//! - User-defined [`TraitKey`]s live in a persistent copy-on-write `TypeId` overlay map.
//! - [`TraitStore`] tracks per-trait `u64` revision counters with breakpoint-only viewport updates
//!   so 1px window drags within the same [`SizeClass`]/[`ViewportOrientation`] never trigger re-renders.

mod builtin;
mod chrome;
mod display;
mod environment;
mod host;
mod keys;
mod platform;
#[cfg(feature = "reactive")]
pub mod reactive;
mod resolver;
mod store;
mod types;
mod window;

pub use builtin::{BuiltinTraitSlot, BuiltinTraits, TraitKey, BUILTIN_TRAIT_COUNT};
pub use chrome::{
    classify_window_chrome_hit, ChromeRect, TitlebarHitTestInput, TitlebarInsets, WindowChromeHit,
    WindowControlsSide, DEFAULT_RESIZE_BORDER_DP, LINUX_TITLEBAR_HEIGHT_DP,
    MACOS_TITLEBAR_HEIGHT_DP, MACOS_TRAFFIC_LIGHTS_WIDTH_DP, WINDOWS_CAPTION_CONTROLS_WIDTH_DP,
    WINDOWS_TITLEBAR_HEIGHT_DP,
};
pub use display::{
    display_frame_budget_us, sanitize_hdr_headroom, sanitize_refresh_rate_hz, DisplayCapabilities,
    DisplayColorGamut, DisplayHdrHeadroom, DisplayRefreshRate,
};
pub use environment::{TraitEnvironment, TraitOverrides};
#[cfg(feature = "reactive")]
pub use reactive::{
    dispatch_window_events, provide_root_trait_store, try_use_trait, use_environment,
    use_trait, use_trait_store, use_trait_with_source, ReactiveTraitStore, TraitScopeContext,
};
pub use host::RealizedTables;
pub use resolver::TraitResolver;
pub use store::{TraitStore, ViewportChangeMask};
pub use window::{
    decode_color_scheme_payload, decode_display_corners_payload, decode_display_cutout_payload,
    decode_high_contrast_payload, decode_host_environment_payload, decode_keyboard_insets_payload,
    decode_pointer_kind_payload, decode_printing_payload, decode_reduced_motion_payload,
    decode_safe_area_insets_payload, decode_text_scale_payload, dispatch_window_records,
    WindowEventSink, WindowTraitDispatch,
};
pub use types::{
    clear_runtime_platform_os, effective_bottom_inset, infer_browser_viewport_alignment,
    scoped_runtime_platform_os, set_runtime_platform_os, BrowserViewportAlignment, CanHover,
    ColorScheme, ContainerSize, DeviceFormFactor, DeviceTier, DisplayCornerRadii, DisplayCutout,
    DisplayCutoutEdge, DisplayCutoutFlags, DisplayCutoutKind, FoldableDisplayMode,
    HasHardwareKeyboard, HighContrast, HostToolkit, KeyboardInsetFlags, KeyboardInsets, Locale,
    NvDisplayCutoutRect, PlatformOs, PointerKind, Printing, ReducedMotion, RuntimePlatformOsGuard,
    SafariToolbarMode, SafariViewportInput, SafeAreaEdges, SafeAreaInsets, ScaleFactor,
    ScreenOrientationKind, SizeClass, TextScale, UiDensity, VerticalSizeClass, ViewportOrientation,
};
