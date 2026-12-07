//! Menu builders, portable accelerator presets, tray specs, and live state models for the
//! `nativeview-desktop-menu` showcase.

use nativeview_abi::NvModStatus;
use nativeview_desktop_menu::{
    Accelerator, AcceleratorPlatform, BarEdge, ContextMenuRequest, DesktopMenuCapabilities,
    MenuBuilder, MenuTree, PredefinedMenuRole, TrayAnchorRect, TrayIconFrame, TrayIconSpec,
};

/// Stable item IDs shared between `MenuBuilder` trees and O(1) `MenuItemPatch` operations.
pub const ITEM_FILE_SUBMENU: u32 = 100;
pub const ITEM_FILE_NEW: u32 = 101;
pub const ITEM_FILE_SAVE: u32 = 102;
pub const ITEM_FILE_AUTOSAVE: u32 = 103;
pub const ITEM_FILE_SEP: u32 = 104;
pub const ITEM_FILE_QUIT: u32 = 105;

pub const ITEM_EDIT_SUBMENU: u32 = 200;
pub const ITEM_EDIT_UNDO: u32 = 201;
pub const ITEM_EDIT_REDO: u32 = 202;
pub const ITEM_EDIT_COPY: u32 = 203;
pub const ITEM_EDIT_PASTE: u32 = 204;

pub const ITEM_VIEW_SUBMENU: u32 = 300;
pub const ITEM_VIEW_DENSITY_COMPACT: u32 = 301;
pub const ITEM_VIEW_DENSITY_COMFY: u32 = 302;

pub const ITEM_WIN_FORMAT_SUBMENU: u32 = 400;
pub const ITEM_WIN_ZOOM_IN: u32 = 401;
pub const ITEM_WIN_ZOOM_RESET: u32 = 402;

pub const ITEM_CTX_COPY: u32 = 501;
pub const ITEM_CTX_INSPECT: u32 = 502;
pub const ITEM_CTX_SEP: u32 = 503;
pub const ITEM_CTX_REMOVE: u32 = 504;

pub const ITEM_TRAY_OPEN: u32 = 601;
pub const ITEM_TRAY_SYNC: u32 = 602;
pub const ITEM_TRAY_SEP: u32 = 603;
pub const ITEM_TRAY_QUIT: u32 = 604;

/// Primary tray icon identifier used across `set_tray_icon`, `update_tray_icon`,
/// `get_tray_anchor_rect`, and `remove_tray_icon`.
pub const SHOWCASE_TRAY_ID: u32 = 1;

/// Logical surface ID targeted by `set_window_menu` and `show_context_menu`.
pub const SHOWCASE_WINDOW_SURFACE_ID: u32 = 1;

/// Tray status presets cycled by `update_tray_icon`.
pub const TRAY_TITLE_CYCLE: [(&str, &str, bool); 3] = [
    ("NV Syncing", "NativeView tray — syncing workspace", true),
    ("NV 3 Alerts", "NativeView tray — 3 unread notifications", true),
    ("NV Hidden", "NativeView tray — hidden status icon", false),
];

/// Portable keyboard shortcut preset paired with a synthetic key chord to verify `Accelerator::matches`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceleratorPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub spec: &'static str,
    pub sample_key: &'static str,
    pub sample_shift: bool,
    pub sample_alt: bool,
    pub uses_cmd_or_ctrl: bool,
}

/// Four portable shortcuts exercising `CmdOrCtrl`, `Shift`, `Alt`, function keys, and literal `+`.
pub const ACCELERATOR_PRESETS: [AcceleratorPreset; 4] = [
    AcceleratorPreset {
        test_id: "accel-save",
        label: "Save",
        spec: "CmdOrCtrl+S",
        sample_key: "KeyS",
        sample_shift: false,
        sample_alt: false,
        uses_cmd_or_ctrl: true,
    },
    AcceleratorPreset {
        test_id: "accel-palette",
        label: "Command Palette",
        spec: "CmdOrCtrl+Shift+P",
        sample_key: "p",
        sample_shift: true,
        sample_alt: false,
        uses_cmd_or_ctrl: true,
    },
    AcceleratorPreset {
        test_id: "accel-close",
        label: "Close Window",
        spec: "Alt+F4",
        sample_key: "F4",
        sample_shift: false,
        sample_alt: true,
        uses_cmd_or_ctrl: false,
    },
    AcceleratorPreset {
        test_id: "accel-zoom-in",
        label: "Zoom In",
        spec: "CmdOrCtrl++",
        sample_key: "Plus",
        sample_shift: false,
        sample_alt: false,
        uses_cmd_or_ctrl: true,
    },
];

/// Result of parsing, formatting, and matching an [`AcceleratorPreset`] on a target platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceleratorProbe {
    pub spec: String,
    pub platform: AcceleratorPlatform,
    pub formatted: String,
    pub matched_expected: bool,
    pub rejected_wrong_mod: bool,
}

impl AcceleratorProbe {
    /// Evaluates `preset` on `platform` via `Accelerator::parse`, `format_for_platform`, and `matches`.
    #[must_use]
    pub fn evaluate(preset: AcceleratorPreset, platform: AcceleratorPlatform) -> Self {
        let Some(accel) = Accelerator::parse(preset.spec) else {
            return Self {
                spec: preset.spec.to_owned(),
                platform,
                formatted: "(invalid)".to_owned(),
                matched_expected: false,
                rejected_wrong_mod: false,
            };
        };
        let formatted = accel.format_for_platform(platform);
        let expected_ctrl = preset.uses_cmd_or_ctrl && !platform.is_macos();
        let expected_meta = preset.uses_cmd_or_ctrl && platform.is_macos();
        let matched_expected = accel.matches(
            preset.sample_key,
            expected_ctrl,
            preset.sample_shift,
            preset.sample_alt,
            expected_meta,
            platform,
        );
        let rejected_wrong_mod = !accel.matches(
            preset.sample_key,
            !expected_ctrl,
            preset.sample_shift,
            preset.sample_alt,
            !expected_meta,
            platform,
        );
        Self {
            spec: preset.spec.to_owned(),
            platform,
            formatted,
            matched_expected,
            rejected_wrong_mod,
        }
    }
}

/// Cycles `AcceleratorPlatform` deterministically (`MacOs -> Windows -> Linux -> MacOs`).
#[must_use]
pub const fn next_accelerator_platform(platform: AcceleratorPlatform) -> AcceleratorPlatform {
    match platform {
        AcceleratorPlatform::MacOs => AcceleratorPlatform::Windows,
        AcceleratorPlatform::Windows => AcceleratorPlatform::Linux,
        AcceleratorPlatform::Linux => AcceleratorPlatform::MacOs,
    }
}

/// Human-readable label for [`AcceleratorPlatform`].
#[must_use]
pub const fn platform_name(platform: AcceleratorPlatform) -> &'static str {
    match platform {
        AcceleratorPlatform::MacOs => "macOS",
        AcceleratorPlatform::Windows => "Windows",
        AcceleratorPlatform::Linux => "Linux",
    }
}

/// Builds the validated application menu bar DAG via [`MenuBuilder`] / [`MenuTree`].
pub fn build_app_menu_tree(autosave_checked: bool, save_enabled: bool) -> Result<MenuTree, NvModStatus> {
    MenuBuilder::with_capacity(16)
        .submenu(ITEM_FILE_SUBMENU, "File", |b| {
            b.action(ITEM_FILE_NEW, "New Workspace", "CmdOrCtrl+N")
                .action_enabled(ITEM_FILE_SAVE, "Save", "CmdOrCtrl+S", save_enabled)
                .checkbox(
                    ITEM_FILE_AUTOSAVE,
                    "Auto-Save",
                    "CmdOrCtrl+Shift+S",
                    autosave_checked,
                )
                .separator(ITEM_FILE_SEP)
                .predefined(ITEM_FILE_QUIT, PredefinedMenuRole::Quit)
        })
        .submenu(ITEM_EDIT_SUBMENU, "Edit", |b| {
            b.predefined(ITEM_EDIT_UNDO, PredefinedMenuRole::Undo)
                .predefined(ITEM_EDIT_REDO, PredefinedMenuRole::Redo)
                .predefined(ITEM_EDIT_COPY, PredefinedMenuRole::Copy)
                .predefined(ITEM_EDIT_PASTE, PredefinedMenuRole::Paste)
        })
        .submenu(ITEM_VIEW_SUBMENU, "View", |b| {
            b.radio(ITEM_VIEW_DENSITY_COMPACT, "Compact Density", "", 1, true)
                .radio(ITEM_VIEW_DENSITY_COMFY, "Comfortable Density", "", 1, false)
        })
        .build()
}

/// Builds a validated per-window menu bar DAG via [`MenuBuilder`] / [`MenuTree`].
pub fn build_window_menu_tree() -> Result<MenuTree, NvModStatus> {
    MenuBuilder::with_capacity(4)
        .submenu(ITEM_WIN_FORMAT_SUBMENU, "Window", |b| {
            b.action(ITEM_WIN_ZOOM_IN, "Zoom In", "CmdOrCtrl++")
                .action(ITEM_WIN_ZOOM_RESET, "Actual Size", "CmdOrCtrl+0")
        })
        .build()
}

/// Builds a validated popup context menu request positioned at `(x, y)`.
pub fn build_context_menu_request(
    request_id: u64,
    x: f32,
    y: f32,
) -> Result<ContextMenuRequest, NvModStatus> {
    let items = MenuBuilder::with_capacity(4)
        .action(ITEM_CTX_COPY, "Copy Node", "CmdOrCtrl+C")
        .action(ITEM_CTX_INSPECT, "Inspect Layout", "CmdOrCtrl+Shift+I")
        .separator(ITEM_CTX_SEP)
        .action(ITEM_CTX_REMOVE, "Remove", "Delete")
        .build_items()?;
    Ok(ContextMenuRequest {
        request_id,
        surface_id: SHOWCASE_WINDOW_SURFACE_ID,
        x,
        y,
        items,
    })
}

/// Builds a monochrome 4×4 RGBA8 template [`TrayIconFrame`] plus a validated tray menu [`TrayIconSpec`].
pub fn build_tray_icon_spec() -> Result<TrayIconSpec, NvModStatus> {
    // 4x4 monochrome template glyph (alpha mask border).
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for y in 0..4u8 {
        for x in 0..4u8 {
            let alpha = if x == 0 || x == 3 || y == 0 || y == 3 {
                0xFF
            } else {
                0x40
            };
            rgba.extend_from_slice(&[0xFF, 0xFF, 0xFF, alpha]);
        }
    }
    let menu_items = MenuBuilder::with_capacity(4)
        .action(ITEM_TRAY_OPEN, "Open Showcase", "")
        .action(ITEM_TRAY_SYNC, "Sync Now", "CmdOrCtrl+R")
        .separator(ITEM_TRAY_SEP)
        .predefined(ITEM_TRAY_QUIT, PredefinedMenuRole::Quit)
        .build_items()?;
    Ok(TrayIconSpec {
        tray_id: SHOWCASE_TRAY_ID,
        title: "NV Ready".to_owned(),
        tooltip: "NativeView Desktop Menu Showcase".to_owned(),
        accessible_label: "NativeView status icon".to_owned(),
        icon_frames: vec![TrayIconFrame {
            width: 4,
            height: 4,
            scale_x100: 200,
            rgba,
        }],
        is_template: true,
        visible: true,
        menu_on_left_click: false,
        menu_items,
    })
}

/// Formats [`DesktopMenuCapabilities`] into a concise single-line summary.
#[must_use]
pub fn format_capabilities(caps: DesktopMenuCapabilities) -> String {
    format!(
        "Caps: app_bar={} win_bar={} ctx={} tray={} title={} anchor={} split={}",
        yes_no(caps.has_app_menu_bar),
        yes_no(caps.has_window_menu_bar),
        yes_no(caps.has_native_context_menu),
        yes_no(caps.has_system_tray),
        yes_no(caps.has_tray_title),
        yes_no(caps.has_tray_anchor_rect),
        yes_no(caps.has_tray_split_clicks),
    )
}

/// Formats an optional [`TrayAnchorRect`] readout.
#[must_use]
pub fn format_anchor_rect(anchor: Option<TrayAnchorRect>) -> String {
    let Some(rect) = anchor else {
        return "Anchor: (none)".to_owned();
    };
    let edge = match rect.bar_edge {
        BarEdge::Unknown => "Unknown",
        BarEdge::Top => "Top",
        BarEdge::Bottom => "Bottom",
        BarEdge::Left => "Left",
        BarEdge::Right => "Right",
    };
    format!(
        "Anchor: ({:.0}, {:.0}) {:.0}x{:.0} @{:.1}x edge={edge} exact={}",
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        rect.scale_factor,
        yes_no(rect.is_exact),
    )
}

const fn yes_no(flag: bool) -> &'static str {
    if flag { "yes" } else { "no" }
}

/// Live UI state snapshot for [`crate::app::DesktopMenuShowcaseApp`].
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopMenuShowcaseState {
    pub capabilities: Option<DesktopMenuCapabilities>,
    pub app_menu_items: usize,
    pub window_menu_items: usize,
    pub autosave_checked: bool,
    pub save_enabled: bool,
    pub context_requests_sent: u64,
    pub tray_installed: bool,
    pub tray_visible: bool,
    pub tray_title: String,
    pub tray_cycle_idx: usize,
    pub tray_anchor: Option<TrayAnchorRect>,
    pub accel_preset_idx: usize,
    pub accel_platform: AcceleratorPlatform,
    pub accel_probe: AcceleratorProbe,
    pub last_op: String,
    pub status_line: String,
    pub has_error: bool,
}

impl Default for DesktopMenuShowcaseState {
    fn default() -> Self {
        let platform = AcceleratorPlatform::MacOs;
        let probe = AcceleratorProbe::evaluate(ACCELERATOR_PRESETS[0], platform);
        Self {
            capabilities: None,
            app_menu_items: 0,
            window_menu_items: 0,
            autosave_checked: true,
            save_enabled: true,
            context_requests_sent: 0,
            tray_installed: false,
            tray_visible: false,
            tray_title: "(not installed)".to_owned(),
            tray_cycle_idx: 0,
            tray_anchor: None,
            accel_preset_idx: 0,
            accel_platform: platform,
            accel_probe: probe,
            last_op: "Ready".to_owned(),
            status_line: "Status: OK".to_owned(),
            has_error: false,
        }
    }
}
