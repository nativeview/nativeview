//! Frameless desktop titlebar geometry, macOS traffic-light / Windows 11 caption safe insets,
//! and zero-allocation `WM_NCHITTEST` / Wayland / AppKit chrome hit-test classification
//! ([`ChromeRect`], [`WindowChromeHit`], [`WindowControlsSide`], [`TitlebarInsets`],
//! [`TitlebarHitTestInput`], [`classify_window_chrome_hit`]).

use super::{PlatformOs, TraitKey};

/// Standard macOS unified titlebar height in logical points.
pub const MACOS_TITLEBAR_HEIGHT_DP: f32 = 38.0;
/// Standard macOS traffic-light cluster safe inset width in logical points.
pub const MACOS_TRAFFIC_LIGHTS_WIDTH_DP: f32 = 78.0;
/// Standard Windows 11 titlebar height in logical points.
pub const WINDOWS_TITLEBAR_HEIGHT_DP: f32 = 32.0;
/// Standard Windows 11 Min/Max/Close caption button cluster width (`3 × 46 dp`).
pub const WINDOWS_CAPTION_CONTROLS_WIDTH_DP: f32 = 138.0;
/// Standard Linux / GTK4 HeaderBar height in logical points.
pub const LINUX_TITLEBAR_HEIGHT_DP: f32 = 38.0;
/// Default frameless outer resize hit border thickness in logical points.
pub const DEFAULT_RESIZE_BORDER_DP: f32 = 6.0;

#[inline]
fn finite_non_neg(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { 0.0 }
}

/// Lightweight C-compatible logical rectangle in window coordinates (zero serde/alloc overhead).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChromeRect {
    /// Left X origin in logical dp.
    pub x: f32,
    /// Top Y origin in logical dp.
    pub y: f32,
    /// Width in logical dp.
    pub width: f32,
    /// Height in logical dp.
    pub height: f32,
}

impl ChromeRect {
    /// Creates a [`ChromeRect`] at `(x, y)` with `(width, height)`.
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// Returns `true` when finite `(px, py)` lies inside `[x, x + width) × [y, y + height)`.
    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
            && px >= self.x
            && px < self.x + self.width
            && py >= self.y
            && py < self.y + self.height
    }
}

/// Non-client window chrome hit-test classification returned by [`classify_window_chrome_hit`],
/// mapping directly to Win32 `WM_NCHITTEST` (`HT*`, including `HTMAXBUTTON` for Windows 11 Snap
/// Layouts), macOS `performWindowDragWithEvent:`, and Wayland `xdg_toplevel_move` / `resize`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WindowChromeHit {
    /// Interactive client area (controls, tabs, inputs, body content).
    #[default]
    Client = 0,
    /// Draggable frameless titlebar caption area (starts OS window move / double-click zoom).
    Caption = 1,
    /// Minimize window button (`WM_NCHITTEST` `HTMINBUTTON`).
    MinimizeButton = 2,
    /// Maximize / restore button (`WM_NCHITTEST` `HTMAXBUTTON` -> triggers Windows 11 Snap Layouts).
    MaximizeButton = 3,
    /// Close window button (`WM_NCHITTEST` `HTCLOSE`).
    CloseButton = 4,
    /// Left resize border (`HTLEFT`).
    ResizeLeft = 5,
    /// Right resize border (`HTRIGHT`).
    ResizeRight = 6,
    /// Top resize border (`HTTOP`).
    ResizeTop = 7,
    /// Top-left resize corner (`HTTOPLEFT`).
    ResizeTopLeft = 8,
    /// Top-right resize corner (`HTTOPRIGHT`).
    ResizeTopRight = 9,
    /// Bottom resize border (`HTBOTTOM`).
    ResizeBottom = 10,
    /// Bottom-left resize corner (`HTBOTTOMLEFT`).
    ResizeBottomLeft = 11,
    /// Bottom-right resize corner (`HTBOTTOMRIGHT`).
    ResizeBottomRight = 12,
}

impl WindowChromeHit {
    /// Returns the exact Win32 `WM_NCHITTEST` `LRESULT` constant (`HTCLIENT`, `HTCAPTION`,
    /// `HTMAXBUTTON`, etc.) for this classification.
    #[inline]
    pub const fn to_win32_nchittest(self) -> i32 {
        match self {
            Self::Client => 1,             // HTCLIENT
            Self::Caption => 2,            // HTCAPTION
            Self::MinimizeButton => 8,     // HTMINBUTTON
            Self::MaximizeButton => 9,     // HTMAXBUTTON (Windows 11 Snap Layouts)
            Self::ResizeLeft => 10,        // HTLEFT
            Self::ResizeRight => 11,       // HTRIGHT
            Self::ResizeTop => 12,         // HTTOP
            Self::ResizeTopLeft => 13,     // HTTOPLEFT
            Self::ResizeTopRight => 14,    // HTTOPRIGHT
            Self::ResizeBottom => 15,      // HTBOTTOM
            Self::ResizeBottomLeft => 16,  // HTBOTTOMLEFT
            Self::ResizeBottomRight => 17, // HTBOTTOMRIGHT
            Self::CloseButton => 20,       // HTCLOSE
        }
    }

    /// Returns `true` when this hit lies on an outer resize edge or corner.
    #[inline]
    pub const fn is_resize(self) -> bool {
        matches!(
            self,
            Self::ResizeLeft
                | Self::ResizeRight
                | Self::ResizeTop
                | Self::ResizeTopLeft
                | Self::ResizeTopRight
                | Self::ResizeBottom
                | Self::ResizeBottomLeft
                | Self::ResizeBottomRight
        )
    }

    /// Returns `true` when this hit should initiate an OS window drag gesture.
    #[inline]
    pub const fn is_caption_drag(self) -> bool {
        matches!(self, Self::Caption)
    }
}

/// Which side of the titlebar holds the OS window control buttons.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WindowControlsSide {
    /// Leading edge (left in LTR, right in RTL — macOS traffic lights).
    Leading = 0,
    /// Trailing edge (right in LTR, left in RTL — Windows / Linux).
    #[default]
    Trailing = 1,
    /// No OS-reserved control cluster (custom or fullscreen chrome).
    None = 2,
}

/// Safe inset geometry for a custom frameless titlebar, implementing [`TraitKey`] so native hosts
/// can publish exact macOS traffic-light or Windows 11 caption rects into `ReactiveTraitStore`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitlebarInsets {
    /// Logical height of the titlebar drag region in dp.
    pub height: f32,
    /// Physical left-edge width reserved for OS controls (e.g. macOS traffic lights in LTR,
    /// or mirrored Windows Min/Max/Close in RTL).
    pub leading_controls_width: f32,
    /// Physical right-edge width reserved for OS controls (e.g. Windows Min/Max/Close in LTR,
    /// or mirrored macOS traffic lights in RTL).
    pub trailing_controls_width: f32,
    /// Logical thickness of the frameless outer resize border in dp.
    pub resize_border: f32,
    /// Side occupied by OS window controls.
    pub controls_side: WindowControlsSide,
}

impl Default for TitlebarInsets {
    #[inline]
    fn default() -> Self {
        Self::platform_preset(PlatformOs::current(), false)
    }
}

impl TitlebarInsets {
    /// Zero-inset frameless preset (fullscreen or embedded surface).
    pub const NONE: Self = Self {
        height: 0.0,
        leading_controls_width: 0.0,
        trailing_controls_width: 0.0,
        resize_border: 0.0,
        controls_side: WindowControlsSide::None,
    };

    /// Returns the OS-conventional [`TitlebarInsets`] preset for `os`, mirroring leading/trailing
    /// insets automatically when `rtl` is `true`.
    #[inline]
    pub const fn platform_preset(os: PlatformOs, rtl: bool) -> Self {
        let base = match os {
            PlatformOs::MacOs => Self {
                height: MACOS_TITLEBAR_HEIGHT_DP,
                leading_controls_width: MACOS_TRAFFIC_LIGHTS_WIDTH_DP,
                trailing_controls_width: 0.0,
                resize_border: DEFAULT_RESIZE_BORDER_DP,
                controls_side: WindowControlsSide::Leading,
            },
            PlatformOs::Windows => Self {
                height: WINDOWS_TITLEBAR_HEIGHT_DP,
                leading_controls_width: 0.0,
                trailing_controls_width: WINDOWS_CAPTION_CONTROLS_WIDTH_DP,
                resize_border: DEFAULT_RESIZE_BORDER_DP,
                controls_side: WindowControlsSide::Trailing,
            },
            PlatformOs::Linux => Self {
                height: LINUX_TITLEBAR_HEIGHT_DP,
                leading_controls_width: 0.0,
                trailing_controls_width: 108.0,
                resize_border: DEFAULT_RESIZE_BORDER_DP,
                controls_side: WindowControlsSide::Trailing,
            },
            _ => Self {
                height: 36.0,
                leading_controls_width: 0.0,
                trailing_controls_width: 0.0,
                resize_border: 0.0,
                controls_side: WindowControlsSide::None,
            },
        };
        if rtl {
            Self {
                leading_controls_width: base.trailing_controls_width,
                trailing_controls_width: base.leading_controls_width,
                ..base
            }
        } else {
            base
        }
    }

    /// Returns a sanitized copy with finite non-negative dimensions.
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            height: finite_non_neg(self.height),
            leading_controls_width: finite_non_neg(self.leading_controls_width),
            trailing_controls_width: finite_non_neg(self.trailing_controls_width),
            resize_border: finite_non_neg(self.resize_border),
            controls_side: self.controls_side,
        }
    }
}

impl TraitKey for TitlebarInsets {
    type Value = TitlebarInsets;

    #[inline]
    fn default_value() -> Self::Value {
        TitlebarInsets::default()
    }
}

/// Complete hit-test query for [`classify_window_chrome_hit`] (zero heap allocations).
#[derive(Debug, Clone, Copy)]
pub struct TitlebarHitTestInput<'a> {
    /// Window width in logical dp.
    pub window_width: f32,
    /// Window height in logical dp.
    pub window_height: f32,
    /// Active titlebar & resize border geometry.
    pub insets: TitlebarInsets,
    /// Whether the window is currently maximized or fullscreen (disables outer resize borders).
    pub is_maximized: bool,
    /// Whether user window resizing is enabled.
    pub is_resizable: bool,
    /// Optional custom minimize button rect (client coordinates).
    pub minimize_rect: Option<ChromeRect>,
    /// Optional custom maximize/restore button rect (returns [`WindowChromeHit::MaximizeButton`]
    /// -> Win32 `HTMAXBUTTON` for native Windows 11 Snap Layouts).
    pub maximize_rect: Option<ChromeRect>,
    /// Optional custom close button rect.
    pub close_rect: Option<ChromeRect>,
    /// Interactive child rectangles inside the titlebar (tabs, buttons, search bars) that must
    /// remain [`WindowChromeHit::Client`] and never initiate window drag.
    pub interactive_exclusions: &'a [ChromeRect],
}

/// Classifies a window-local pointer coordinate `(px, py)` into a [`WindowChromeHit`] with zero
/// heap allocations.
pub fn classify_window_chrome_hit(
    px: f32,
    py: f32,
    input: &TitlebarHitTestInput<'_>,
) -> WindowChromeHit {
    if !px.is_finite() || !py.is_finite() {
        return WindowChromeHit::Client;
    }
    let w = finite_non_neg(input.window_width);
    let h = finite_non_neg(input.window_height);
    if w <= 0.0 || h <= 0.0 || px < 0.0 || py < 0.0 || px >= w || py >= h {
        return WindowChromeHit::Client;
    }
    let insets = input.insets.sanitized();

    // 1. Outer resize border & corners when normal + resizable.
    if !input.is_maximized && input.is_resizable && insets.resize_border > 0.0 {
        let b = insets.resize_border.min(w * 0.25).min(h * 0.25);
        let left = px < b;
        let right = px >= w - b;
        let top = py < b;
        let bottom = py >= h - b;
        match (left, right, top, bottom) {
            (true, _, true, _) => return WindowChromeHit::ResizeTopLeft,
            (_, true, true, _) => return WindowChromeHit::ResizeTopRight,
            (true, _, _, true) => return WindowChromeHit::ResizeBottomLeft,
            (_, true, _, true) => return WindowChromeHit::ResizeBottomRight,
            (true, _, _, _) => return WindowChromeHit::ResizeLeft,
            (_, true, _, _) => return WindowChromeHit::ResizeRight,
            (_, _, true, _) => return WindowChromeHit::ResizeTop,
            (_, _, _, true) => return WindowChromeHit::ResizeBottom,
            _ => {}
        }
    }

    // 2. Explicit custom caption controls (Close > Maximize [Snap Layouts] > Minimize).
    if let Some(r) = input.close_rect
        && r.contains(px, py)
    {
        return WindowChromeHit::CloseButton;
    }
    if let Some(r) = input.maximize_rect
        && r.contains(px, py)
    {
        return WindowChromeHit::MaximizeButton;
    }
    if let Some(r) = input.minimize_rect
        && r.contains(px, py)
    {
        return WindowChromeHit::MinimizeButton;
    }

    // 3. Interactive controls embedded inside the titlebar always win as Client.
    for &excl in input.interactive_exclusions {
        if excl.contains(px, py) {
            return WindowChromeHit::Client;
        }
    }

    // 4. Draggable titlebar band excluding OS-reserved system control clusters.
    if insets.height > 0.0
        && py < insets.height
        && px >= insets.leading_controls_width
        && px < (w - insets.trailing_controls_width).max(insets.leading_controls_width)
    {
        return WindowChromeHit::Caption;
    }

    WindowChromeHit::Client
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_window_chrome_hit_covers_resize_snap_layouts_exclusions_and_maximized() {
        let win_insets = TitlebarInsets::platform_preset(PlatformOs::Windows, false);
        let max_btn = ChromeRect::new(908.0, 0.0, 46.0, 32.0);
        let close_btn = ChromeRect::new(954.0, 0.0, 46.0, 32.0);
        let search_bar = ChromeRect::new(300.0, 4.0, 260.0, 24.0);
        let input = TitlebarHitTestInput {
            window_width: 1000.0,
            window_height: 700.0,
            insets: win_insets,
            is_maximized: false,
            is_resizable: true,
            minimize_rect: Some(ChromeRect::new(862.0, 0.0, 46.0, 32.0)),
            maximize_rect: Some(max_btn),
            close_rect: Some(close_btn),
            interactive_exclusions: &[search_bar],
        };

        assert_eq!(classify_window_chrome_hit(2.0, 2.0, &input), WindowChromeHit::ResizeTopLeft);
        assert_eq!(classify_window_chrome_hit(998.0, 2.0, &input), WindowChromeHit::ResizeTopRight);
        assert_eq!(classify_window_chrome_hit(2.0, 698.0, &input), WindowChromeHit::ResizeBottomLeft);
        assert_eq!(classify_window_chrome_hit(998.0, 698.0, &input), WindowChromeHit::ResizeBottomRight);
        assert_eq!(classify_window_chrome_hit(2.0, 350.0, &input), WindowChromeHit::ResizeLeft);
        assert_eq!(classify_window_chrome_hit(500.0, 2.0, &input), WindowChromeHit::ResizeTop);
        let max_hit = classify_window_chrome_hit(920.0, 16.0, &input);
        assert_eq!(max_hit, WindowChromeHit::MaximizeButton);
        assert_eq!(max_hit.to_win32_nchittest(), 9);
        assert_eq!(classify_window_chrome_hit(400.0, 16.0, &input), WindowChromeHit::Client);
        assert_eq!(classify_window_chrome_hit(120.0, 16.0, &input), WindowChromeHit::Caption);
        assert_eq!(classify_window_chrome_hit(120.0, 80.0, &input), WindowChromeHit::Client);
        let max_input = TitlebarHitTestInput { is_maximized: true, ..input };
        assert_eq!(classify_window_chrome_hit(998.0, 2.0, &max_input), WindowChromeHit::CloseButton);
        assert_eq!(classify_window_chrome_hit(120.0, 2.0, &max_input), WindowChromeHit::Caption);
        assert_eq!(classify_window_chrome_hit(f32::NAN, 10.0, &input), WindowChromeHit::Client);
    }
}
