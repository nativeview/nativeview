//! Single-source C ABI types and constants for the `nv_wm_*` window manager, flyout placement,
//! and toggle-debounce entry points (`[INV:single-source-generated-abi]`,
//! `[INV:window-manager-single-source]`).

use nativeview_abi_macros::{NvAbi, ReprEnum};

/// Status codes returned by `nv_wm_*` entry points.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvAbi, ReprEnum)]
#[nativeview_abi(c_prefix = "NV_WM_")]
#[repr_enum(fallback = Panic)]
pub enum NvWmStatus {
    Ok = 0,
    NotFound = 1,
    AlreadyExists = 2,
    ParentNotFound = 3,
    InvalidArg = 4,
    BlockedByModal = 5,
    NotClosePending = 6,
    AlreadyClosed = 7,
    Panic = 8,
}

nativeview_abi_macros::abi_consts! {
    pub(super) const WM_CONSTS;

    /// `NvWmOpenDesc::presentation_kind`: headless controller surface (no OS window).
    pub const NV_WM_PRES_HEADLESS: u8 = 1;
    /// `NvWmOpenDesc::presentation_kind`: primary application window.
    pub const NV_WM_PRES_PRIMARY: u8 = 2;
    /// `NvWmOpenDesc::presentation_kind`: secondary / child window.
    pub const NV_WM_PRES_SECONDARY: u8 = 3;
    /// `NvWmOpenDesc::presentation_kind`: non-activating floating utility panel.
    pub const NV_WM_PRES_FLOATING_PANEL: u8 = 4;
    /// `NvWmOpenDesc::presentation_kind`: picture-in-picture overlay window.
    pub const NV_WM_PRES_PIP: u8 = 5;
    /// `NvWmOpenDesc::presentation_kind`: parent-attached modal sheet.
    pub const NV_WM_PRES_SHEET: u8 = 6;
    /// `NvWmOpenDesc::presentation_kind`: anchored popover / flyout.
    pub const NV_WM_PRES_ANCHORED_FLYOUT: u8 = 7;

    /// `NvWmOpenDesc::anchor_kind`: no flyout anchor.
    pub const NV_WM_ANCHOR_NONE: u8 = 0;
    /// `NvWmOpenDesc::anchor_kind`: anchored to an OS status-bar / tray item.
    pub const NV_WM_ANCHOR_STATUS_ITEM: u8 = 1;
    /// `NvWmOpenDesc::anchor_kind`: anchored to a rect inside another surface.
    pub const NV_WM_ANCHOR_SURFACE_RECT: u8 = 2;
    /// `NvWmOpenDesc::anchor_kind`: anchored to a logical screen rect.
    pub const NV_WM_ANCHOR_SCREEN_RECT: u8 = 3;

    /// `NvWmEvent::kind`: window opened.
    pub const NV_WM_EVENT_OPENED: u8 = 1;
    /// `NvWmEvent::kind`: window close requested (awaiting `respond_close_request`).
    pub const NV_WM_EVENT_CLOSE_REQUESTED: u8 = 2;
    /// `NvWmEvent::kind`: window closed.
    pub const NV_WM_EVENT_CLOSED: u8 = 3;
    /// `NvWmEvent::kind`: window focus changed (`state != 0` = focused).
    pub const NV_WM_EVENT_FOCUSED: u8 = 4;
    /// `NvWmEvent::kind`: window moved (`x`, `y`).
    pub const NV_WM_EVENT_MOVED: u8 = 5;
    /// `NvWmEvent::kind`: window resized (`width`, `height`, `scale_factor`).
    pub const NV_WM_EVENT_RESIZED: u8 = 6;
    /// `NvWmEvent::kind`: window state changed.
    pub const NV_WM_EVENT_STATE_CHANGED: u8 = 7;
    /// `NvWmEvent::kind`: scene state changed (including `Hibernated`).
    pub const NV_WM_EVENT_SCENE_STATE_CHANGED: u8 = 8;
}

/// 16-byte POD logical rectangle shared across `nv_wm_*` entry points.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 16)]
pub struct NvWmRect {
    #[nativeview_abi(offset = 0)]
    pub x: f32,
    #[nativeview_abi(offset = 4)]
    pub y: f32,
    #[nativeview_abi(offset = 8)]
    pub width: f32,
    #[nativeview_abi(offset = 12)]
    pub height: f32,
}

/// 76-byte fixed-layout POD descriptor passed to `nv_wm_open_window`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 76)]
pub struct NvWmOpenDesc {
    #[nativeview_abi(offset = 0)]
    pub presentation_kind: u8,
    #[nativeview_abi(offset = 1)]
    pub modal: u8,
    #[nativeview_abi(offset = 2)]
    pub always_on_top: u8,
    #[nativeview_abi(offset = 3)]
    pub follow_active_space: u8,
    #[nativeview_abi(offset = 4)]
    pub parent_surface_id: u32,
    #[nativeview_abi(offset = 8)]
    pub flags: u32,
    #[nativeview_abi(offset = 12)]
    pub state: u8,
    #[nativeview_abi(offset = 13)]
    pub anchor_kind: u8,
    #[nativeview_abi(offset = 14)]
    pub preferred_edge: u8,
    #[nativeview_abi(offset = 15)]
    pub chrome: u8,
    #[nativeview_abi(offset = 16)]
    pub sizing: u8,
    #[nativeview_abi(offset = 17)]
    pub dismiss: u8,
    #[nativeview_abi(offset = 18)]
    pub material: u8,
    #[nativeview_abi(offset = 19)]
    pub has_anchor_rect: u8,
    #[nativeview_abi(offset = 20)]
    pub anchor_id: u32,
    #[nativeview_abi(offset = 24)]
    pub bounds: NvWmRect,
    #[nativeview_abi(offset = 40)]
    pub anchor_rect: NvWmRect,
    #[nativeview_abi(offset = 56)]
    pub has_min_size: u8,
    #[nativeview_abi(offset = 57)]
    pub has_max_size: u8,
    #[nativeview_abi(offset = 58)]
    pub _reserved: [u8; 2],
    #[nativeview_abi(offset = 60)]
    pub min_width: f32,
    #[nativeview_abi(offset = 64)]
    pub min_height: f32,
    #[nativeview_abi(offset = 68)]
    pub max_width: f32,
    #[nativeview_abi(offset = 72)]
    pub max_height: f32,
}

/// 28-byte fixed-layout POD lifecycle event drained by `nv_wm_drain_events`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 28)]
pub struct NvWmEvent {
    #[nativeview_abi(offset = 0)]
    pub kind: u8,
    #[nativeview_abi(offset = 1)]
    pub state: u8,
    #[nativeview_abi(offset = 2)]
    pub _reserved: [u8; 2],
    #[nativeview_abi(offset = 4)]
    pub surface_id: u32,
    #[nativeview_abi(offset = 8)]
    pub x: f32,
    #[nativeview_abi(offset = 12)]
    pub y: f32,
    #[nativeview_abi(offset = 16)]
    pub width: f32,
    #[nativeview_abi(offset = 20)]
    pub height: f32,
    #[nativeview_abi(offset = 24)]
    pub scale_factor: f32,
}

/// 40-byte fixed-layout POD toggle-close debounce state shared across `nv_wm_toggle_debounce_*`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 40)]
pub struct NvWmToggleDebounce {
    #[nativeview_abi(offset = 0)]
    pub last_dismissed_ns: u64,
    #[nativeview_abi(offset = 8)]
    pub window_ns: u64,
    #[nativeview_abi(offset = 16)]
    pub anchor_rect: NvWmRect,
    #[nativeview_abi(offset = 32)]
    pub has_dismissal: u8,
    #[nativeview_abi(offset = 33)]
    pub has_anchor_rect: u8,
    #[nativeview_abi(offset = 34)]
    pub _reserved: [u8; 6],
}
