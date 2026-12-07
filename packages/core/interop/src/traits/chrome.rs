//! Frameless desktop titlebar geometry, macOS traffic-light / Windows 11 caption safe insets,
//! and zero-allocation `WM_NCHITTEST` / Wayland / AppKit chrome hit-test classification
//! ([`ChromeRect`], [`WindowChromeHit`], [`WindowControlsSide`], [`TitlebarInsets`],
//! [`TitlebarHitTestInput`], [`classify_window_chrome_hit`]).

use nativeview_abi::NvLayoutRect;

use super::types::f32_changed;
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
#[derive(Debug, Clone, Copy, Default)]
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

impl PartialEq for ChromeRect {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        !f32_changed(self.x, other.x)
            && !f32_changed(self.y, other.y)
            && !f32_changed(self.width, other.width)
            && !f32_changed(self.height, other.height)
    }
}

impl From<NvLayoutRect> for ChromeRect {
    #[inline]
    fn from(r: NvLayoutRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

impl From<ChromeRect> for NvLayoutRect {
    #[inline]
    fn from(r: ChromeRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

#[cfg(feature = "window")]
impl From<crate::window::WindowRect> for ChromeRect {
    #[inline]
    fn from(r: crate::window::WindowRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

#[cfg(feature = "window")]
impl From<ChromeRect> for crate::window::WindowRect {
    #[inline]
    fn from(r: ChromeRect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

impl ChromeRect {
    /// Creates a [`ChromeRect`] at `(x, y)` with `(width, height)`.
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// Returns `true` when finite `(px, py)` lies inside `[x, x + width) × [y, y + height)`,
    /// evaluated in `f64` so large coordinates near `f32::MAX` never overflow to `Inf`.
    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px.is_finite()
            && py.is_finite()
            && self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
            && f64::from(px) >= f64::from(self.x)
            && f64::from(px) < f64::from(self.x) + f64::from(self.width)
            && f64::from(py) >= f64::from(self.y)
            && f64::from(py) < f64::from(self.y) + f64::from(self.height)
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
///
/// Horizontal control widths (`left_controls_width` and `right_controls_width`) are strictly
/// **physical** screen-left and screen-right widths in logical dp so hit-testing and CSS padding
/// never confuse physical vs logical edges under RTL mirroring.
#[derive(Debug, Clone, Copy)]
pub struct TitlebarInsets {
    /// Logical height of the titlebar drag region in dp.
    pub height: f32,
    /// Physical left-edge width in logical dp reserved for OS controls (e.g. macOS traffic lights
    /// in LTR, or mirrored Windows/Linux caption controls in RTL).
    pub left_controls_width: f32,
    /// Physical right-edge width in logical dp reserved for OS controls (e.g. Windows/Linux
    /// caption controls in LTR, or mirrored macOS traffic lights in RTL).
    pub right_controls_width: f32,
    /// Logical thickness of the frameless outer resize border in dp.
    pub resize_border: f32,
    /// Logical side occupied by OS window controls (`Leading` on macOS, `Trailing` on Windows/Linux).
    pub controls_side: WindowControlsSide,
}

impl PartialEq for TitlebarInsets {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        !f32_changed(self.height, other.height)
            && !f32_changed(self.left_controls_width, other.left_controls_width)
            && !f32_changed(self.right_controls_width, other.right_controls_width)
            && !f32_changed(self.resize_border, other.resize_border)
            && self.controls_side == other.controls_side
    }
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
        left_controls_width: 0.0,
        right_controls_width: 0.0,
        resize_border: 0.0,
        controls_side: WindowControlsSide::None,
    };

    /// Returns the OS-conventional [`TitlebarInsets`] preset for `os`, placing the OS control
    /// cluster on the appropriate physical left/right edge for `rtl`.
    #[inline]
    pub const fn platform_preset(os: PlatformOs, rtl: bool) -> Self {
        let base = match os {
            PlatformOs::MacOs => Self {
                height: MACOS_TITLEBAR_HEIGHT_DP,
                left_controls_width: MACOS_TRAFFIC_LIGHTS_WIDTH_DP,
                right_controls_width: 0.0,
                resize_border: DEFAULT_RESIZE_BORDER_DP,
                controls_side: WindowControlsSide::Leading,
            },
            PlatformOs::Windows => Self {
                height: WINDOWS_TITLEBAR_HEIGHT_DP,
                left_controls_width: 0.0,
                right_controls_width: WINDOWS_CAPTION_CONTROLS_WIDTH_DP,
                resize_border: DEFAULT_RESIZE_BORDER_DP,
                controls_side: WindowControlsSide::Trailing,
            },
            PlatformOs::Linux => Self {
                height: LINUX_TITLEBAR_HEIGHT_DP,
                left_controls_width: 0.0,
                right_controls_width: 108.0,
                resize_border: DEFAULT_RESIZE_BORDER_DP,
                controls_side: WindowControlsSide::Trailing,
            },
            _ => Self {
                height: 36.0,
                left_controls_width: 0.0,
                right_controls_width: 0.0,
                resize_border: 0.0,
                controls_side: WindowControlsSide::None,
            },
        };
        if rtl {
            Self {
                left_controls_width: base.right_controls_width,
                right_controls_width: base.left_controls_width,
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
            left_controls_width: finite_non_neg(self.left_controls_width),
            right_controls_width: finite_non_neg(self.right_controls_width),
            resize_border: finite_non_neg(self.resize_border),
            controls_side: self.controls_side,
        }
    }

    /// Returns `true` when window controls belong on the physical left edge.
    ///
    /// When asymmetric physical insets are present (`left_controls_width != right_controls_width`),
    /// the larger physical inset directly identifies the control edge (matching host-published or
    /// RTL-mirrored presets even if `Locale` differs); otherwise resolves [`Self::controls_side`]
    /// against `rtl`.
    #[inline]
    pub fn controls_on_left(self, rtl: bool) -> bool {
        let clean = self.sanitized();
        if clean.left_controls_width > clean.right_controls_width {
            return true;
        }
        if clean.right_controls_width > clean.left_controls_width {
            return false;
        }
        match clean.controls_side {
            WindowControlsSide::Leading => !rtl,
            WindowControlsSide::Trailing | WindowControlsSide::None => rtl,
        }
    }

    /// Resolves physical `(padding_left, padding_right)` in logical dp for a titlebar container.
    ///
    /// When `show_custom_controls` is `true`, custom controls render on the physical edge
    /// returned by [`Self::controls_on_left`], replacing that edge's OS-reserved inset with
    /// `controls_edge_pad` (never double-reserving OS + custom controls on Windows RTL or leaving
    /// macOS traffic-light space while rendering duplicate controls on the opposite edge).
    #[inline]
    pub fn resolve_horizontal_padding(
        self,
        rtl: bool,
        show_custom_controls: bool,
        default_edge_pad: f32,
        controls_edge_pad: f32,
    ) -> (f32, f32) {
        let clean = self.sanitized();
        let def_pad = finite_non_neg(default_edge_pad);
        let ctrl_pad = finite_non_neg(controls_edge_pad);
        let on_left = clean.controls_on_left(rtl);
        let pad_left = if show_custom_controls && on_left {
            ctrl_pad
        } else {
            clean.left_controls_width.max(def_pad)
        };
        let pad_right = if show_custom_controls && !on_left {
            ctrl_pad
        } else {
            clean.right_controls_width.max(def_pad)
        };
        (pad_left, pad_right)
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
///
/// Hit-test precedence (highest to lowest):
/// 1. Outer resize borders & corners (when `!is_maximized && is_resizable && resize_border > 0`).
/// 2. [`TitlebarHitTestInput::interactive_exclusions`] -> [`WindowChromeHit::Client`] (ensures
///    open popovers, menus, tabs, or inputs overlapping the titlebar mask caption buttons and
///    drag regions underneath).
/// 3. Explicit custom caption buttons (`CloseButton` > `MaximizeButton` [Windows 11 Snap Layouts
///    `HTMAXBUTTON`] > `MinimizeButton`).
/// 4. Draggable titlebar band excluding OS-reserved physical left/right control clusters.
/// 5. Fallback: [`WindowChromeHit::Client`].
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

    // 2. Interactive exclusions (popovers/menus/tabs/inputs) win BEFORE caption buttons and drag.
    for &excl in input.interactive_exclusions {
        if excl.contains(px, py) {
            return WindowChromeHit::Client;
        }
    }

    // 3. Explicit custom caption controls (Close > Maximize [Snap Layouts] > Minimize).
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

    // 4. Draggable titlebar band excluding OS-reserved physical left/right control clusters.
    if insets.height > 0.0
        && py < insets.height
        && f64::from(px) >= f64::from(insets.left_controls_width)
        && f64::from(px)
            < (f64::from(w) - f64::from(insets.right_controls_width))
                .max(f64::from(insets.left_controls_width))
    {
        return WindowChromeHit::Caption;
    }

    WindowChromeHit::Client
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::TraitStore;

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

    #[test]
    fn chrome_edge_cases_cover_f64_overflow_exclusion_precedence_narrow_window_nan_and_rtl() {
        // 1. ChromeRect::contains evaluated in f64 avoids f32::MAX overflow to Inf.
        let huge = ChromeRect::new(f32::MAX * 0.75, 0.0, f32::MAX * 0.75, 10.0);
        assert!(huge.contains(f32::MAX * 0.9, 5.0));
        assert!(!huge.contains(f32::INFINITY, 5.0));
        assert!(!huge.contains(f32::NAN, 5.0));

        // 2. Conversions between ChromeRect, NvLayoutRect, and WindowRect round-trip losslessly.
        let cr = ChromeRect::new(12.0, 24.0, 120.0, 36.0);
        let lr: NvLayoutRect = cr.into();
        assert_eq!(ChromeRect::from(lr), cr);
        #[cfg(feature = "window")]
        {
            let wr: crate::window::WindowRect = cr.into();
            assert_eq!(ChromeRect::from(wr), cr);
        }

        // 3. interactive_exclusions mask caption buttons underneath (e.g. open popover/menu).
        let popover = ChromeRect::new(880.0, 0.0, 120.0, 200.0);
        let input = TitlebarHitTestInput {
            window_width: 1000.0,
            window_height: 700.0,
            insets: TitlebarInsets::platform_preset(PlatformOs::Windows, false),
            is_maximized: false,
            is_resizable: false,
            minimize_rect: Some(ChromeRect::new(862.0, 0.0, 46.0, 32.0)),
            maximize_rect: Some(ChromeRect::new(908.0, 0.0, 46.0, 32.0)),
            close_rect: Some(ChromeRect::new(954.0, 0.0, 46.0, 32.0)),
            interactive_exclusions: &[popover],
        };
        // is_resizable == false disables outer resize borders.
        assert_eq!(classify_window_chrome_hit(2.0, 2.0, &input), WindowChromeHit::Caption);
        assert_eq!(classify_window_chrome_hit(2.0, 350.0, &input), WindowChromeHit::Client);
        // Popover masks Maximize & Close buttons underneath.
        assert_eq!(classify_window_chrome_hit(920.0, 16.0, &input), WindowChromeHit::Client);
        assert_eq!(classify_window_chrome_hit(970.0, 16.0, &input), WindowChromeHit::Client);
        // Unmasked portion of Minimize button still hits MinimizeButton.
        assert_eq!(classify_window_chrome_hit(870.0, 16.0, &input), WindowChromeHit::MinimizeButton);

        // 4. Narrow window where left + right controls exceed window_width has empty drag band.
        let narrow = TitlebarHitTestInput {
            window_width: 100.0,
            window_height: 60.0,
            insets: TitlebarInsets {
                height: 36.0,
                left_controls_width: 78.0,
                right_controls_width: 78.0,
                resize_border: 6.0,
                controls_side: WindowControlsSide::Leading,
            },
            is_maximized: false,
            is_resizable: true,
            minimize_rect: None,
            maximize_rect: None,
            close_rect: None,
            interactive_exclusions: &[],
        };
        assert_eq!(classify_window_chrome_hit(50.0, 16.0, &narrow), WindowChromeHit::Client);
        // Resize border clamps to min(w*0.25, h*0.25) on tiny windows.
        let tiny = TitlebarHitTestInput { window_width: 12.0, window_height: 12.0, ..narrow };
        assert_eq!(classify_window_chrome_hit(6.0, 6.0, &tiny), WindowChromeHit::Client);
        assert_eq!(classify_window_chrome_hit(1.0, 1.0, &tiny), WindowChromeHit::ResizeTopLeft);

        // 5. TitlebarInsets NaN idempotency in TraitStore::set.
        let mut store = TraitStore::default();
        let nan_insets = TitlebarInsets {
            height: f32::NAN,
            left_controls_width: f32::NAN,
            right_controls_width: 0.0,
            resize_border: f32::NAN,
            controls_side: WindowControlsSide::Leading,
        };
        assert_eq!(nan_insets, nan_insets);
        assert!(store.set::<TitlebarInsets>(nan_insets));
        assert!(!store.set::<TitlebarInsets>(nan_insets));

        // 6. RTL & show_window_controls physical padding resolution (never double-reserves).
        let mac_ltr = TitlebarInsets::platform_preset(PlatformOs::MacOs, false);
        assert!(mac_ltr.controls_on_left(false));
        assert_eq!(mac_ltr.resolve_horizontal_padding(false, false, 8.0, 4.0), (78.0, 8.0));
        assert_eq!(mac_ltr.resolve_horizontal_padding(false, true, 8.0, 4.0), (4.0, 8.0));

        let win_rtl = TitlebarInsets::platform_preset(PlatformOs::Windows, true);
        assert!(win_rtl.controls_on_left(true));
        assert_eq!(win_rtl.resolve_horizontal_padding(true, false, 8.0, 4.0), (138.0, 8.0));
        assert_eq!(win_rtl.resolve_horizontal_padding(true, true, 8.0, 4.0), (4.0, 8.0));

        let win_ltr = TitlebarInsets::platform_preset(PlatformOs::Windows, false);
        assert!(!win_ltr.controls_on_left(false));
        assert_eq!(win_ltr.resolve_horizontal_padding(false, false, 8.0, 4.0), (8.0, 138.0));
        assert_eq!(win_ltr.resolve_horizontal_padding(false, true, 8.0, 4.0), (8.0, 4.0));
    }
}
