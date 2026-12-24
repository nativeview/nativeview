//! What a host hands over before the first frame: the inputs of the first-frame cache key
//! ([`NvFrame0Environment`]) and the macOS Hyper-Fast Launch C ABI (`nv/host/platform/macos_fast_launch.h`): the boot
//! configuration a backend hands `nv_macos_fast_launch_begin` and the window geometry it plans.
//!
//! Implemented once in C11 (`packages/core/host-cxx/apple/fast_launch.m`) and called from both
//! the AppKit host (`hosts/macos-shell`) and the Skia desktop backend.

use nativeview_abi_macros::NvAbi;

use crate::value::{NvMapEntry, NvStrSlice};

/// What a cached first frame depends on, as the OS reports it. `NvRuntimeApi::frame0_key` turns it
/// into the key of `save_frame0_file`, `boot_frame0_file` and `boot_frame0_bytes`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
pub struct NvFrame0Environment {
    /// Path of the app's executable or `cdylib`.
    pub binary_path: NvStrSlice,
    /// The app's version, build number included.
    pub app_version: NvStrSlice,
    /// Language and region as the OS names them.
    pub locale: NvStrSlice,
    /// Props the app starts with (null when there are none).
    pub launch_props: *const NvMapEntry,
    /// Number of `launch_props`.
    pub launch_prop_count: u32,
    /// Width of the surface in points.
    pub viewport_width: f32,
    /// Height of the surface in points.
    pub viewport_height: f32,
    /// Scale of the display.
    pub scale_factor: f32,
    /// The user's text size (`1.0` = default).
    pub text_scale: f32,
    /// `NV_COLOR_SCHEME_*`.
    pub color_scheme: u8,
    /// `NV_LAYOUT_DIR_*` the user interface runs in, which may differ from that of the language.
    pub layout_direction: u8,
    /// Reserved (`0`).
    pub reserved: u16,
}

/// Key of a cached first frame (see [`NvFrame0Environment`]).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvFrame0Key {
    /// Identity of the app build.
    #[nativeview_abi(offset = 0)]
    pub app_build_id: u64,
    /// Hash of the environment.
    #[nativeview_abi(offset = 8)]
    pub env_hash: u64,
}

/// Window geometry planned by `nv_macos_fast_launch_planned_rect` (Cocoa points, bottom-left
/// origin), identical on every data model (`align(8)`).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 104)]
pub struct NvMacosFastLaunchRect {
    /// Content-rect origin X.
    #[nativeview_abi(offset = 0)]
    pub content_x: f64,
    /// Content-rect origin Y.
    #[nativeview_abi(offset = 8)]
    pub content_y: f64,
    /// Content-rect width.
    #[nativeview_abi(offset = 16)]
    pub content_w: f64,
    /// Content-rect height.
    #[nativeview_abi(offset = 24)]
    pub content_h: f64,
    /// Window-frame origin X.
    #[nativeview_abi(offset = 32)]
    pub frame_x: f64,
    /// Window-frame origin Y.
    #[nativeview_abi(offset = 40)]
    pub frame_y: f64,
    /// Window-frame width.
    #[nativeview_abi(offset = 48)]
    pub frame_w: f64,
    /// Window-frame height.
    #[nativeview_abi(offset = 56)]
    pub frame_h: f64,
    /// SkyLight pre-window origin X.
    #[nativeview_abi(offset = 64)]
    pub skylight_x: f64,
    /// SkyLight pre-window origin Y.
    #[nativeview_abi(offset = 72)]
    pub skylight_y: f64,
    /// Native titlebar height.
    #[nativeview_abi(offset = 80)]
    pub titlebar_h: f64,
    /// Backing scale of the target display.
    #[nativeview_abi(offset = 88)]
    pub display_scale: f64,
    /// `1` when the plan is usable, else `0`.
    #[nativeview_abi(offset = 96)]
    pub valid: u8,
    /// `1` while the SkyLight pre-window is on screen.
    #[nativeview_abi(offset = 97)]
    pub skylight_active: u8,
    /// `1` when the pre-window painted a cached Frame-0 snapshot.
    #[nativeview_abi(offset = 98)]
    pub snapshot_hit: u8,
    /// `1` when the resolved appearance is dark.
    #[nativeview_abi(offset = 99)]
    pub dark_mode: u8,
}

/// Boot configuration passed to `nv_macos_fast_launch_begin`.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
pub struct NvMacosFastLaunchConfig {
    /// Requested content width in points.
    #[nativeview_abi(offset = 0)]
    pub content_width: i32,
    /// Requested content height in points.
    #[nativeview_abi(offset = 4)]
    pub content_height: i32,
    /// `1` disables every fast-launch phase.
    #[nativeview_abi(offset = 8)]
    pub disable_fast_launch: u8,
    /// `1` for headless runs (no pre-window).
    #[nativeview_abi(offset = 9)]
    pub headless: u8,
    /// `NvMacosFastLaunchTheme` override.
    #[nativeview_abi(offset = 10)]
    pub theme: u8,
    /// `NvMacosFastLaunchPixelFormat` of `initial_pixels`.
    #[nativeview_abi(offset = 11)]
    pub initial_pixel_format: u8,
    /// NUL-terminated UTF-8 Frame-0 path, or null.
    pub frame0_path: *const u8,
    /// App build identity keying the cached snapshot.
    pub app_build_id: u64,
    /// Environment hash keying the cached snapshot.
    pub env_hash: u64,
    /// Optional inline Frame-0 pixels (`initial_pixels_bpr * initial_pixels_h` bytes), or null.
    pub initial_pixels: *const u8,
    /// Width of `initial_pixels` in pixels.
    pub initial_pixels_w: u32,
    /// Height of `initial_pixels` in pixels.
    pub initial_pixels_h: u32,
    /// Row stride of `initial_pixels` in bytes.
    pub initial_pixels_bpr: u32,
    /// Process start timestamp (`CLOCK_UPTIME_RAW` ns) for launch tracing.
    pub process_start_ns: u64,
}
