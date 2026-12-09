//! Single-source `#[derive(NvAbi)]` C-ABI descriptors shared by `nativeview-desktop-menu`'s
//! Rust native wrapper and its Apple Objective-C, Win32 C11, and Linux C11 cores.
//!
//! Rendered by `cargo xtask codegen abi` into
//! `packages/modules/desktop-menu/cxx/include/nv/desktop_menu/nv_desktop_menu_core_abi.generated.h`.

use nativeview_abi::schema::{AbiFileDescriptor, AbiRecordDescriptor, NvStructSchema};
use nativeview_abi::NvAbi;

/// Platform capability advertisement returned by Apple/Win32/Linux C cores (8 bytes, `align = 1`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 8)]
pub struct NvDmCCapabilities {
    /// Whether the OS supports an application-wide menu bar (macOS).
    #[nativeview_abi(offset = 0)]
    pub has_app_menu_bar: u8,
    /// Whether the OS supports per-window menu bars (Windows, GTK, Qt).
    #[nativeview_abi(offset = 1)]
    pub has_window_menu_bar: u8,
    /// Whether the OS supports native popup context menus.
    #[nativeview_abi(offset = 2)]
    pub has_native_context_menu: u8,
    /// Whether the OS supports system tray / status bar icons.
    #[nativeview_abi(offset = 3)]
    pub has_system_tray: u8,
    /// Whether the OS supports text titles beside tray icons (macOS).
    #[nativeview_abi(offset = 4)]
    pub has_tray_title: u8,
    /// Whether the OS can report tray icon anchor rects.
    #[nativeview_abi(offset = 5)]
    pub has_tray_anchor_rect: u8,
    /// Whether the OS distinguishes left/right/middle/double tray clicks.
    #[nativeview_abi(offset = 6)]
    pub has_tray_split_clicks: u8,
    /// Reserved byte (always `0`).
    #[nativeview_abi(offset = 7)]
    pub reserved: u8,
}

/// Tray icon anchor geometry in top-left logical screen coordinates (28 bytes, `align = 4`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 28)]
pub struct NvDmCTrayAnchorRect {
    /// Top-left X in logical screen coordinates.
    #[nativeview_abi(offset = 0)]
    pub x: f32,
    /// Top-left Y in logical screen coordinates.
    #[nativeview_abi(offset = 4)]
    pub y: f32,
    /// Logical width.
    #[nativeview_abi(offset = 8)]
    pub width: f32,
    /// Logical height.
    #[nativeview_abi(offset = 12)]
    pub height: f32,
    /// Backing display scale factor.
    #[nativeview_abi(offset = 16)]
    pub scale_factor: f32,
    /// Platform display identifier (`0` when unknown).
    #[nativeview_abi(offset = 20)]
    pub display_id: u32,
    /// `NV_DM_BAR_EDGE_*` screen edge discriminant.
    #[nativeview_abi(offset = 24)]
    pub bar_edge: u8,
    /// Non-zero when coordinates are exact OS bounds rather than fallback.
    #[nativeview_abi(offset = 25)]
    pub is_exact: u8,
    /// Reserved byte (always `0`).
    #[nativeview_abi(offset = 26)]
    pub reserved0: u8,
    /// Reserved byte (always `0`).
    #[nativeview_abi(offset = 27)]
    pub reserved1: u8,
}

/// Borrowed RGBA8888 tray icon bitmap frame for one scale factor.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 32)]
pub struct NvDmCTrayFrameView {
    /// Pixel width (`1..=256`).
    #[nativeview_abi(offset = 0)]
    pub width: u32,
    /// Pixel height (`1..=256`).
    #[nativeview_abi(offset = 4)]
    pub height: u32,
    /// Backing scale multiplied by `100` (`0` = auto, or `50..=1000`).
    #[nativeview_abi(offset = 8)]
    pub scale_x100: u16,
    /// Borrowed RGBA8888 pixel bytes (`width * height * 4`).
    #[nativeview_abi(offset64 = 16)]
    pub rgba: *const u8,
    /// Byte length of `rgba`.
    #[nativeview_abi(offset64 = 24)]
    pub rgba_len: usize,
}

/// Borrowed partial update for an existing system tray icon.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 40)]
pub struct NvDmCTrayPatchView {
    /// Non-zero tray icon identifier.
    #[nativeview_abi(offset = 0)]
    pub tray_id: u32,
    /// Non-zero when `title`/`title_len` should be applied.
    #[nativeview_abi(offset = 4)]
    pub has_title: u8,
    /// Non-zero when `tooltip`/`tooltip_len` should be applied.
    #[nativeview_abi(offset = 5)]
    pub has_tooltip: u8,
    /// Non-zero when `visible` should be applied.
    #[nativeview_abi(offset = 6)]
    pub has_visible: u8,
    /// New visibility flag (`0` = hidden, `1` = visible).
    #[nativeview_abi(offset = 7)]
    pub visible: u8,
    /// Borrowed UTF-8 title bytes (non-NUL).
    #[nativeview_abi(offset = 8)]
    pub title: *const u8,
    /// Byte length of `title`.
    #[nativeview_abi(offset64 = 16)]
    pub title_len: usize,
    /// Borrowed UTF-8 tooltip bytes (non-NUL).
    #[nativeview_abi(offset64 = 24)]
    pub tooltip: *const u8,
    /// Byte length of `tooltip`.
    #[nativeview_abi(offset64 = 32)]
    pub tooltip_len: usize,
}

/// Borrowed flat parent-indexed desktop menu item descriptor.
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 48)]
pub struct NvDmCItemView {
    /// Unique non-zero item identifier within its menu.
    #[nativeview_abi(offset = 0)]
    pub id: u32,
    /// Parent submenu `id` (`0` for root-level items).
    #[nativeview_abi(offset = 4)]
    pub parent_id: u32,
    /// `NV_DM_KIND_*` (`1..=6`).
    #[nativeview_abi(offset = 8)]
    pub kind: u8,
    /// `NV_DM_ROLE_*` (`0..=15`).
    #[nativeview_abi(offset = 9)]
    pub role: u8,
    /// Non-zero when the item is enabled.
    #[nativeview_abi(offset = 10)]
    pub enabled: u8,
    /// Non-zero when a checkbox/radio item is checked.
    #[nativeview_abi(offset = 11)]
    pub checked: u8,
    /// Radio group identifier (`0` for non-radio items).
    #[nativeview_abi(offset = 12)]
    pub radio_group: u16,
    /// Borrowed UTF-8 display label bytes (non-NUL).
    #[nativeview_abi(offset = 16)]
    pub label: *const u8,
    /// Byte length of `label`.
    #[nativeview_abi(offset64 = 24)]
    pub label_len: usize,
    /// Borrowed UTF-8 accelerator specification bytes (non-NUL).
    #[nativeview_abi(offset64 = 32)]
    pub accelerator: *const u8,
    /// Byte length of `accelerator`.
    #[nativeview_abi(offset64 = 40)]
    pub accelerator_len: usize,
}

/// Single-source `#[derive(NvAbi)]` descriptor rendered by `cargo xtask codegen abi` into
/// `packages/modules/desktop-menu/cxx/include/nv/desktop_menu/nv_desktop_menu_core_abi.generated.h`.
pub const DESKTOP_MENU_CORE_ABI_DESC: AbiFileDescriptor = AbiFileDescriptor {
    namespace: Some("NvDesktopMenuCoreAbi"),
    consts: &[],
    aliases: &[],
    callbacks: &[],
    enums: &[],
    records: &[
        AbiRecordDescriptor::Struct(<NvDmCCapabilities as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvDmCTrayAnchorRect as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvDmCTrayFrameView as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvDmCTrayPatchView as NvStructSchema>::SCHEMA),
        AbiRecordDescriptor::Struct(<NvDmCItemView as NvStructSchema>::SCHEMA),
    ],
    vtables: &[],
};
