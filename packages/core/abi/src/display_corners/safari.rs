//! Pure-Rust, zero-allocation iPhone & Safari viewport geometry alignment (ported from
//! `Skywt2003/rounded-drawer`'s `iphone-geometry` rules).

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::num::finite_non_neg_f32;

use super::{f32_abs, f32_max, f32_min, DisplayCornerRadii};

/// Detected Safari browser toolbar layout mode on iPhone and foldable iPhone Duo displays.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum SafariToolbarMode {
    /// Non-Safari browser, non-iPhone device, or standalone Home Screen PWA.
    #[default]
    NotApplicable = 0,
    /// Safari detected, but viewport dimensions did not match a calibrated toolbar signature.
    Unknown = 1,
    /// iOS 26+ Compact bottom bar layout.
    Compact = 2,
    /// Standard iPhone Bottom tab bar layout.
    Bottom = 3,
    /// Classic Top address bar layout.
    Top = 4,
    /// Duo inner display single full-width bar layout.
    Single = 5,
    /// Duo inner display separate top tab strip layout.
    Separate = 6,
    /// Duo inner display collapsed left vertical tab rail layout.
    Vertical = 7,
    /// Duo inner display expanded left vertical tab sidebar (`220..=400` px).
    VerticalExpanded = 8,
}

/// Detected foldable iPhone Duo panel and multitasking layout mode.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum FoldableDisplayMode {
    /// Standard non-foldable display or unrecognized foldable state.
    #[default]
    None = 0,
    /// Standalone Home Screen PWA spanning the full Duo cover panel.
    CoverFullWidth = 1,
    /// Safari running on the portrait Duo cover display (`466x678@3`).
    CoverPortrait = 2,
    /// Safari running on the landscape Duo cover display (`678x466@3`).
    CoverLandscape = 3,
    /// Safari running on the portrait Duo inner display (`669x951@3`).
    InnerPortrait = 4,
    /// Safari running on the landscape Duo inner display (`951x669@3`).
    InnerLandscape = 5,
    /// Safari running in a Split View window on the landscape Duo inner display.
    SplitView = 6,
}

/// Screen orientation angle category reported by `screen.orientation.type`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum ScreenOrientationKind {
    /// Orientation API unavailable or unreported.
    #[default]
    Unknown = 0,
    /// Upright portrait orientation (`portrait-primary`).
    PortraitPrimary = 1,
    /// Upside-down portrait orientation (`portrait-secondary`).
    PortraitSecondary = 2,
    /// Primary landscape orientation (`landscape-primary`).
    LandscapePrimary = 3,
    /// Secondary landscape orientation (`landscape-secondary`).
    LandscapeSecondary = 4,
}

impl ScreenOrientationKind {
    /// Parses a W3C `screen.orientation.type` string into [`ScreenOrientationKind`].
    #[inline]
    #[must_use]
    pub fn from_web_type(raw: Option<&str>) -> Self {
        match raw {
            Some("portrait-primary") => Self::PortraitPrimary,
            Some("portrait-secondary") => Self::PortraitSecondary,
            Some("landscape-primary") => Self::LandscapePrimary,
            Some("landscape-secondary") => Self::LandscapeSecondary,
            _ => Self::Unknown,
        }
    }
}

/// Raw browser viewport measurements consumed by [`infer_browser_viewport_alignment`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafariViewportInput<'a> {
    /// Browser `navigator.userAgent` string.
    pub user_agent: &'a str,
    /// `screen.width` in logical CSS pixels.
    pub screen_width: f32,
    /// `screen.height` in logical CSS pixels.
    pub screen_height: f32,
    /// `window.devicePixelRatio`.
    pub dpr: f32,
    /// `navigator.maxTouchPoints`.
    pub max_touch_points: u32,
    /// `true` when the device is in portrait orientation.
    pub portrait: bool,
    /// Reported `screen.orientation.type`.
    pub orientation: ScreenOrientationKind,
    /// Computed `100svh` in CSS pixels.
    pub small_viewport_height: f32,
    /// Computed `100lvh` in CSS pixels.
    pub large_viewport_height: f32,
    /// `window.innerWidth` in CSS pixels.
    pub viewport_width: f32,
    /// `window.innerHeight` in CSS pixels.
    pub viewport_height: f32,
    /// `visualViewport.scale` (defaults to `1.0`).
    pub visual_scale: f32,
    /// `visualViewport.height` in CSS pixels.
    pub visual_viewport_height: f32,
    /// `visualViewport.offsetTop` in CSS pixels.
    pub visual_viewport_offset_top: f32,
    /// `true` when launched as a Home Screen standalone PWA.
    pub standalone: bool,
    /// Value of `matchMedia('(display-mode: browser)').matches`, if known.
    pub browser_mode: Option<bool>,
    /// Computed `env(safe-area-inset-top)` in CSS pixels (`0.0` when unavailable). Callers may
    /// pass the max notch edge inset `max(top, left, right)` so landscape `viewport-fit=cover`
    /// PWAs disambiguate `375x812@3` iPhone X/11 Pro (`44.0` -> `39.0` pt) vs 12/13 mini
    /// (`50.0` -> `44.0` pt).
    pub safe_area_top: f32,
}

impl SafariViewportInput<'_> {
    /// Fast zero-allocation pre-filter matching genuine iPhone Safari or iPhone Request Desktop
    /// Website (`Macintosh` + `max_touch_points >= 2` + `Version/` + `Safari/`) user agents.
    #[inline]
    #[must_use]
    pub fn is_potential_iphone_safari_ua(ua: &str, max_touch_points: u32) -> bool {
        let b = ua.as_bytes();
        if EXCL_UA_TOKENS.iter().any(|t| find_word_token(b, t, true).is_some()) { return false; }
        (contains_whole_word_ci(b, b"iPhone") && !contains_whole_word_ci(b, b"iPad"))
            || (max_touch_points >= 2 && contains_whole_word_ci(b, b"Macintosh")
                && find_word_token(b, b"Safari/", false).is_some() && find_word_token(b, b"Version/", false).is_some())
    }
}

impl Default for SafariViewportInput<'static> {
    fn default() -> Self {
        Self {
            user_agent: "", screen_width: 0.0, screen_height: 0.0, dpr: 1.0, max_touch_points: 0,
            portrait: true, orientation: ScreenOrientationKind::Unknown, small_viewport_height: 0.0,
            large_viewport_height: 0.0, viewport_width: 0.0, viewport_height: 0.0, visual_scale: 1.0,
            visual_viewport_height: 0.0, visual_viewport_offset_top: 0.0, standalone: false,
            browser_mode: Some(true), safe_area_top: 0.0,
        }
    }
}

/// Calibrated physical screen & Safari toolbar alignment geometry for under-toolbar sheets,
/// concentric display corner matching, and footer alignment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct BrowserViewportAlignment {
    /// Physical hardware corner radii of the matched display (or window in Duo Split View).
    pub display_corners: DisplayCornerRadii,
    /// Effective physical panel width in logical CSS pixels.
    pub screen_width: f32,
    /// Effective physical panel height in logical CSS pixels.
    pub screen_height: f32,
    /// Distance from the top of the physical display to the CSS document origin (`y = 0`).
    pub top_inset: Option<f32>,
    /// Visible bottom edge in document coordinates (`visualViewport.height + offsetTop`).
    pub visible_bottom: Option<f32>,
    /// Reported `100lvh` in CSS pixels when finite.
    pub large_viewport_height: Option<f32>,
    /// Reference expanded-bottom coordinate (`lvh - 40`) in portrait non-Duo Bottom toolbar mode.
    pub compact_expanded_bottom: Option<f32>,
    /// Physical horizontal side inset of Safari's expanded address pill/toolbar, if applicable.
    pub toolbar_side_inset: Option<f32>,
    /// Width of the right-hand Duo cover toolbar rail outside the CSS viewport (`0.0` elsewhere).
    pub right_rail: f32,
    /// Detected Safari toolbar layout mode.
    pub toolbar_mode: SafariToolbarMode,
    /// Detected foldable iPhone Duo display mode.
    pub foldable_mode: FoldableDisplayMode,
    /// `true` when the user agent is genuine Safari.
    pub is_safari: bool,
    /// `true` when running in Home Screen standalone PWA mode.
    pub is_pwa: bool,
    /// `true` when running on a confirmed iPhone (including Request Desktop Website).
    pub is_iphone: bool,
    /// Parsed Safari/iOS major version (`0` when unknown).
    pub ios_major_version: u16,
    /// `true` when `screen_width > screen_height`.
    pub landscape: bool,
    /// `true` when sheets/drawers can safely extend beneath Safari's bottom toolbar.
    pub can_render_under_toolbar: bool,
}

#[inline(always)]
const fn sanitize_opt_non_neg(v: Option<f32>) -> Option<f32> {
    match v { Some(x) if x.is_finite() => Some(finite_non_neg_f32(x)), _ => None }
}

impl BrowserViewportAlignment {
    /// Empty alignment snapshot representing non-Safari / non-calibrated environments.
    pub const NONE: Self = Self {
        display_corners: DisplayCornerRadii::ZERO, screen_width: 0.0, screen_height: 0.0,
        top_inset: None, visible_bottom: None, large_viewport_height: None,
        compact_expanded_bottom: None, toolbar_side_inset: None, right_rail: 0.0,
        toolbar_mode: SafariToolbarMode::NotApplicable, foldable_mode: FoldableDisplayMode::None,
        is_safari: false, is_pwa: false, is_iphone: false, ios_major_version: 0,
        landscape: false, can_render_under_toolbar: false,
    };

    /// Sanitizes every numeric field (clamping negative/`-0.0` to `+0.0` and turning non-finite
    /// optional measurements into `None`) while preserving invariants.
    #[inline] #[must_use]
    pub const fn sanitized(self) -> Self {
        let top_inset = sanitize_opt_non_neg(self.top_inset);
        Self {
            display_corners: self.display_corners.sanitized(), screen_width: finite_non_neg_f32(self.screen_width),
            screen_height: finite_non_neg_f32(self.screen_height), top_inset,
            visible_bottom: sanitize_opt_non_neg(self.visible_bottom),
            large_viewport_height: sanitize_opt_non_neg(self.large_viewport_height),
            compact_expanded_bottom: sanitize_opt_non_neg(self.compact_expanded_bottom),
            toolbar_side_inset: sanitize_opt_non_neg(self.toolbar_side_inset),
            right_rail: finite_non_neg_f32(self.right_rail),
            can_render_under_toolbar: self.can_render_under_toolbar && top_inset.is_some(), ..self
        }
    }

    /// Physical screen bottom coordinate in document space (`(screen_height - top_inset).max(0.0)`)
    /// when `can_render_under_toolbar` is `true` and `top_inset` is known.
    #[inline] #[must_use]
    pub const fn screen_bottom(&self) -> Option<f32> {
        if !self.can_render_under_toolbar { return None; }
        match self.top_inset {
            Some(t) if t.is_finite() => Some(finite_non_neg_f32(finite_non_neg_f32(self.screen_height) - finite_non_neg_f32(t))),
            _ => None,
        }
    }

    /// Extra toolbar height added to a sheet in portrait non-Duo `Bottom` toolbar mode:
    /// `max(0.0, compact_expanded_bottom - visible_bottom + safe_bottom)`.
    #[inline] #[must_use]
    pub const fn extra_toolbar_height(&self, safe_bottom: f32) -> f32 {
        if !self.can_render_under_toolbar || self.landscape
            || !matches!(self.toolbar_mode, SafariToolbarMode::Bottom)
            || !matches!(self.foldable_mode, FoldableDisplayMode::None) { return 0.0; }
        match (self.compact_expanded_bottom, self.visible_bottom) {
            (Some(c), Some(v)) if c.is_finite() && v.is_finite() => {
                finite_non_neg_f32(finite_non_neg_f32(c) - finite_non_neg_f32(v) + finite_non_neg_f32(safe_bottom))
            }
            _ => 0.0,
        }
    }

    /// Bottom inset for a drawer/sheet footer aligned above Safari's visible bottom toolbar,
    /// preserving the `24.0` px margin on Duo `CoverFullWidth` or unaligned viewports.
    #[inline] #[must_use]
    pub const fn footer_bottom_inset(&self, drawer_inset: f32, safe_bottom: f32) -> f32 {
        let (Some(sb), Some(vb)) = (self.screen_bottom(), self.visible_bottom) else { return 24.0 };
        if !vb.is_finite() { return 24.0; }
        let base = sb - finite_non_neg_f32(drawer_inset) - finite_non_neg_f32(vb);
        if matches!(self.foldable_mode, FoldableDisplayMode::CoverFullWidth) {
            f32_max(24.0, finite_non_neg_f32(base))
        } else {
            finite_non_neg_f32(base + finite_non_neg_f32(safe_bottom))
        }
    }

    /// `(left, right)` horizontal insets for a drawer/sheet footer matching Safari's toolbar pill
    /// width (`max(0.0, toolbar_side_inset - drawer_inset)`) plus `right_rail` on Duo cover portrait.
    #[inline] #[must_use]
    pub const fn footer_horizontal_insets(&self, drawer_inset: f32) -> (f32, f32) {
        if !self.can_render_under_toolbar { return (24.0, 24.0); }
        let side = match self.toolbar_side_inset { Some(s) if s.is_finite() => finite_non_neg_f32(s), _ => 32.0 };
        let left = finite_non_neg_f32(side - finite_non_neg_f32(drawer_inset));
        let rail = if matches!(self.foldable_mode, FoldableDisplayMode::CoverPortrait) { finite_non_neg_f32(self.right_rail) } else { 0.0 };
        (left, left + rail)
    }

    /// Resolves hardware display corner radii from calibrated Safari/iPhone viewport alignment,
    /// falling back to [`DisplayCornerRadii::from_iphone_screen`] only in standalone/fullscreen
    /// PWA mode when `notch_inset > 0.0`. Returns [`DisplayCornerRadii::ZERO`] for desktop,
    /// non-Safari browsers, iOS < 26 Safari, landscape Safari, and pinch-zoomed viewports.
    #[inline] #[must_use]
    pub const fn resolve_display_corners(
        self, screen_w: f32, screen_h: f32, dpr: f32, notch_inset: f32, standalone_fullscreen: bool,
    ) -> DisplayCornerRadii {
        if !self.can_render_under_toolbar && !standalone_fullscreen { return DisplayCornerRadii::ZERO; }
        let corners = self.display_corners.sanitized();
        if !corners.is_zero() { return corners; }
        if !standalone_fullscreen || !notch_inset.is_finite() || notch_inset <= 0.0
            || (self.is_iphone && !matches!(self.toolbar_mode, SafariToolbarMode::NotApplicable | SafariToolbarMode::Unknown))
        {
            return DisplayCornerRadii::ZERO;
        }
        match DisplayCornerRadii::from_iphone_screen(screen_w, screen_h, dpr, notch_inset) {
            Some(c) => c,
            None => DisplayCornerRadii::ZERO,
        }
    }
}

#[inline(always)] fn is_word_byte(b: u8) -> bool { b.is_ascii_alphanumeric() || b == b'_' }
#[inline(always)] fn near(v: f32, expected: f32) -> bool { v.is_finite() && f32_abs(v - expected) <= 2.0 }
#[inline(always)] fn near_exact(v: f32, expected: f32) -> bool { v.is_finite() && f32_abs(v - expected) <= 0.5 }

fn find_word_token(h: &[u8], needle: &[u8], ci: bool) -> Option<usize> {
    if needle.is_empty() || h.len() < needle.len() { return None; }
    (0..=h.len() - needle.len()).find(|&i| (i == 0 || !is_word_byte(h[i - 1]))
        && if ci { h[i..i + needle.len()].eq_ignore_ascii_case(needle) } else { &h[i..i + needle.len()] == needle })
}

fn contains_whole_word_ci(h: &[u8], w: &[u8]) -> bool {
    !w.is_empty() && h.len() >= w.len() && (0..=h.len() - w.len()).any(|i| (i == 0 || !is_word_byte(h[i - 1]))
        && (i + w.len() == h.len() || !is_word_byte(h[i + w.len()])) && h[i..i + w.len()].eq_ignore_ascii_case(w))
}

fn parse_u16_prefix(b: &[u8]) -> Option<(u16, usize)> {
    let (mut val, mut i) = (0u16, 0);
    while i < b.len() && b[i].is_ascii_digit() { val = val.saturating_mul(10).saturating_add(u16::from(b[i] - b'0')); i += 1; }
    (i > 0).then_some((val, i))
}

const EXCL_UA_TOKENS: [&[u8]; 12] = [
    b"CriOS/", b"FxiOS/", b"EdgiOS/", b"OPiOS/", b"Chrome/", b"Chromium/",
    b"Edg/", b"OPR/", b"DuckDuckGo/", b"GSA/", b"YaBrowser/", b"Firefox/",
];

fn is_safari_ua(ua: &str) -> bool {
    let b = ua.as_bytes();
    find_word_token(b, b"Safari/", false).is_some() && find_word_token(b, b"Version/", false).is_some()
        && !EXCL_UA_TOKENS.iter().any(|t| find_word_token(b, t, true).is_some())
}

fn mobile_safari_major_version(ua: &str) -> Option<u16> {
    let (b, mut pos) = (ua.as_bytes(), 0);
    while pos < b.len() {
        let start = pos + find_word_token(&b[pos..], b"Version/", false)? + 8;
        pos = start;
        let Some((major, d)) = parse_u16_prefix(&b[start..]) else { continue };
        let i = start + d + b[start + d..].iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
        let Some(rest) = b[i..].strip_prefix(b" Mobile/") else { continue };
        let non_ws = rest.iter().take_while(|c| !c.is_ascii_whitespace()).count();
        if non_ws > 0 && rest[non_ws..].starts_with(b" Safari/") { return Some(major); }
    }
    None
}

fn desktop_mode_safari_major_version(ua: &str, max_touch_points: u32) -> Option<u16> {
    if max_touch_points < 2 { return None; }
    let rest = ua.as_bytes().strip_prefix(b"Mozilla/5.0 (Macintosh; Intel Mac OS X ")?;
    let i = rest.iter().take_while(|c| c.is_ascii_digit() || **c == b'_').count();
    let rest = (i > 0).then(|| rest[i..].strip_prefix(b") AppleWebKit/")).flatten()?;
    let j = rest.iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
    let rest = (j > 0).then(|| rest[j..].strip_prefix(b" (KHTML, like Gecko) Version/")).flatten()?;
    let (major, d) = parse_u16_prefix(rest)?;
    let k = d + rest[d..].iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
    let tail = rest[k..].strip_prefix(b" Safari/")?;
    (!tail.is_empty() && tail.iter().all(|c| c.is_ascii_digit() || *c == b'.')).then_some(major)
}

fn screen_key(w: f32, h: f32, dpr: f32) -> Option<(i32, i32, i32)> {
    if !w.is_finite() || !h.is_finite() || !dpr.is_finite() || w <= 0.0 || h <= 0.0 || dpr <= 0.0 { return None; }
    let (short, long) = (f32_min(w, h), f32_max(w, h));
    let (si, li, di) = ((short + 0.5) as i32, (long + 0.5) as i32, (dpr + 0.5) as i32);
    (f32_abs(short - si as f32) <= 0.5 && f32_abs(long - li as f32) <= 0.5 && f32_abs(dpr - di as f32) <= 0.05).then_some((si, li, di))
}

fn is_tall_bottom(k: (i32, i32, i32)) -> bool { matches!(k, (393, 852, 3) | (402, 874, 3) | (420, 912, 3) | (430, 932, 3) | (440, 956, 3)) }

fn compact_top_inset(k: (i32, i32, i32), lvh: f32) -> Option<f32> {
    Some(match k {
        (375, 667, 2) => 20.0, (375, 812, 3) => if near(lvh, 710.0) { 44.0 } else { 50.0 },
        (390, 844, 3) | (428, 926, 3) => 47.0, (393, 852, 3) | (430, 932, 3) => 59.0,
        (402, 874, 3) | (440, 956, 3) => 62.0, (414, 896, 2) => 48.0, (414, 896, 3) => 44.0, (420, 912, 3) => 68.0,
        _ => return None,
    })
}

fn infer_standard_mode(k: (i32, i32, i32), top: f32, inp: SafariViewportInput<'_>) -> SafariToolbarMode {
    let (short, long, svh, lvh) = (k.0 as f32, k.1 as f32, inp.small_viewport_height, inp.large_viewport_height);
    if inp.standalone || inp.browser_mode == Some(false) || !inp.visual_scale.is_finite()
        || f32_abs(inp.visual_scale - 1.0) > 0.01 || !inp.viewport_width.is_finite()
        || f32_abs(inp.viewport_width - short) > 1.0 || !svh.is_finite() || !lvh.is_finite() || svh <= 0.0
    { return SafariToolbarMode::Unknown; }
    let delta = if is_tall_bottom(k) { 100.0 } else { 94.0 };
    let origins: &[f32] = if k == (375, 812, 3) { &[44.0, 50.0] } else { &[top] };
    let (mut c, mut b, mut t) = (false, false, false);
    for &o in origins {
        let bl = long - o - 58.0;
        if near(lvh, bl) { c |= near(svh, bl - 40.0); b |= near(svh, bl - delta); }
        t |= near(lvh, long) && near(svh, long - o - 152.0);
    }
    match (c, b, t) {
        (true, false, false) => SafariToolbarMode::Compact, (false, true, false) => SafariToolbarMode::Bottom,
        (false, false, true) => SafariToolbarMode::Top, _ => SafariToolbarMode::Unknown,
    }
}

fn pwa_top_inset(k: (i32, i32, i32), sb: f32, inp: SafariViewportInput<'_>) -> Option<f32> {
    let (short, long, vh, lvh, svh) = (k.0 as f32, k.1 as f32, inp.viewport_height, inp.large_viewport_height, inp.small_viewport_height);
    if !inp.visual_scale.is_finite() || f32_abs(inp.visual_scale - 1.0) > 0.01 || !near_exact(inp.viewport_width, short)
        || !vh.is_finite() || vh <= 0.0 || !(near_exact(lvh, long) || near_exact(lvh, vh))
        || !(near_exact(svh, lvh) || near_exact(svh, vh)) { return None; }
    let top = long - vh;
    (near_exact(top, 0.0) || near_exact(top, sb) || (k == (375, 812, 3) && near_exact(top, 44.0))).then_some(finite_non_neg_f32(top))
}

struct DuoMatch { mode: FoldableDisplayMode, w: f32, h: f32, bar: SafariToolbarMode, top: Option<f32> }

fn infer_duo_layout(inp: SafariViewportInput<'_>) -> Option<DuoMatch> {
    if !inp.dpr.is_finite() || f32_abs(inp.dpr - 3.0) > 0.05
        || !inp.visual_scale.is_finite() || f32_abs(inp.visual_scale - 1.0) > 0.01
    {
        return None;
    }
    let key = screen_key(inp.screen_width, inp.screen_height, inp.dpr)?;
    if key != (466, 678, 3) && key != (669, 951, 3) { return None; }
    let (vw, svh, lvh) = (inp.viewport_width, inp.small_viewport_height, inp.large_viewport_height);
    let sig = |w, s, l| near(vw, w) && near(svh, s) && near(lvh, l);
    let hit = |mode, w, h, bar, top| Some(DuoMatch { mode, w, h, bar, top });
    let land_ori = matches!(inp.orientation, ScreenOrientationKind::LandscapePrimary | ScreenOrientationKind::LandscapeSecondary);
    if inp.standalone {
        if sig(466.0, 678.0, 678.0) && near_exact(inp.viewport_height, 678.0) {
            return hit(FoldableDisplayMode::CoverFullWidth, 466.0, 678.0, SafariToolbarMode::NotApplicable, Some(0.0));
        }
        if sig(678.0, 466.0, 466.0) && near_exact(inp.viewport_height, 466.0) {
            return hit(FoldableDisplayMode::CoverFullWidth, 678.0, 466.0, SafariToolbarMode::NotApplicable, land_ori.then_some(0.0));
        }
        return None;
    }
    if inp.browser_mode == Some(false) { return None; }
    let off = if inp.visual_viewport_offset_top.is_finite() { inp.visual_viewport_offset_top } else { 0.0 };
    let top_origin = |h: f32| {
        let (vis, bottom) = (inp.visual_viewport_height, inp.visual_viewport_height + off);
        (vis.is_finite() && bottom >= svh - 2.0 && bottom <= f32_min(h, lvh) + 2.0).then_some(finite_non_neg_f32(h - bottom))
    };
    if sig(382.0, 580.0, 618.0) { return hit(FoldableDisplayMode::CoverPortrait, 466.0, 678.0, SafariToolbarMode::Bottom, Some(0.0)); }
    if sig(382.0, 590.0, 678.0) { return hit(FoldableDisplayMode::CoverPortrait, 466.0, 678.0, SafariToolbarMode::Top, top_origin(678.0)); }
    let (cb, ct) = (sig(594.0, 368.0, 406.0), sig(594.0, 378.0, 466.0));
    if cb || ct {
        let top = if land_ori { if ct { top_origin(466.0) } else { Some(0.0) } } else { None };
        return hit(FoldableDisplayMode::CoverLandscape, 678.0, 466.0, if ct { SafariToolbarMode::Top } else { SafariToolbarMode::Bottom }, top);
    }
    if sig(669.0, 819.0, 902.0) { return hit(FoldableDisplayMode::InnerPortrait, 669.0, 951.0, SafariToolbarMode::Separate, top_origin(951.0)); }
    if sig(585.0, 867.0, 902.0) { return hit(FoldableDisplayMode::InnerPortrait, 669.0, 951.0, SafariToolbarMode::Vertical, top_origin(951.0)); }
    if sig(669.0, 867.0, 902.0) { return hit(FoldableDisplayMode::InnerPortrait, 669.0, 951.0, SafariToolbarMode::Single, top_origin(951.0)); }
    if sig(951.0, 537.0, 620.0) { return hit(FoldableDisplayMode::InnerLandscape, 951.0, 669.0, SafariToolbarMode::Separate, top_origin(669.0)); }
    if sig(867.0, 585.0, 620.0) { return hit(FoldableDisplayMode::InnerLandscape, 951.0, 669.0, SafariToolbarMode::Vertical, top_origin(669.0)); }
    if vw.is_finite() && (220.0..=400.0).contains(&(951.0 - vw)) && near(svh, 585.0) && near(lvh, 620.0) {
        return hit(FoldableDisplayMode::InnerLandscape, 951.0, 669.0, SafariToolbarMode::VerticalExpanded, top_origin(669.0));
    }
    if sig(951.0, 585.0, 620.0) { return hit(FoldableDisplayMode::InnerLandscape, 951.0, 669.0, SafariToolbarMode::Single, top_origin(669.0)); }
    if sig(385.0, 581.0, 669.0) { return hit(FoldableDisplayMode::SplitView, 951.0, 669.0, SafariToolbarMode::Top, top_origin(669.0)); }
    if sig(385.0, 571.0, 609.0) {
        let vis = inp.visual_viewport_height;
        let ok = near(off, 0.0) && vis.is_finite() && vis >= svh - 2.0 && vis <= lvh + 2.0;
        return hit(FoldableDisplayMode::SplitView, 951.0, 669.0, SafariToolbarMode::Bottom, ok.then_some(0.0));
    }
    None
}

/// Infers calibrated [`BrowserViewportAlignment`] from browser viewport metrics with zero heap
/// allocations.
#[must_use]
pub fn infer_browser_viewport_alignment(input: SafariViewportInput<'_>) -> BrowserViewportAlignment {
    let (is_pwa, is_safari, ua_b) = (input.standalone, is_safari_ua(input.user_agent), input.user_agent.as_bytes());
    let rep_ver = if is_safari {
        mobile_safari_major_version(input.user_agent).unwrap_or(0)
    } else {
        find_word_token(ua_b, b"iPhone OS ", true).and_then(|i| parse_u16_prefix(&ua_b[i + 10..]).map(|(v, _)| v)).unwrap_or(0)
    };
    let rep_iphone = contains_whole_word_ci(ua_b, b"iPhone") && !contains_whole_word_ci(ua_b, b"iPad");
    let desk_ver = if is_safari && !rep_iphone { desktop_mode_safari_major_version(input.user_agent, input.max_touch_points).unwrap_or(0) } else { 0 };
    let desk_cand = desk_ver >= 26;
    let duo = (is_safari && ((rep_iphone && rep_ver >= 27) || desk_ver >= 27)).then(|| infer_duo_layout(input)).flatten();

    let non_duo_landscape = matches!(input.orientation, ScreenOrientationKind::LandscapePrimary | ScreenOrientationKind::LandscapeSecondary)
        || (!matches!(input.orientation, ScreenOrientationKind::PortraitPrimary | ScreenOrientationKind::PortraitSecondary) && !input.portrait);
    let cand_key = screen_key(input.screen_width, input.screen_height, input.dpr);
    let cand_ver = if desk_cand { desk_ver } else { rep_ver };
    let known_iphone_key = cand_key.is_some_and(|k| compact_top_inset(k, input.large_viewport_height).is_some());
    let std_origin = (is_safari && duo.is_none() && (rep_iphone || desk_cand) && !non_duo_landscape && cand_ver >= 26)
        .then(|| cand_key.and_then(|k| compact_top_inset(k, input.large_viewport_height)))
        .flatten();
    let std_mode = if is_safari && duo.is_none() {
        cand_key.zip(std_origin).map_or(SafariToolbarMode::Unknown, |(k, o)| infer_standard_mode(k, o, input))
    } else {
        SafariToolbarMode::NotApplicable
    };
    let is_std = matches!(std_mode, SafariToolbarMode::Compact | SafariToolbarMode::Bottom | SafariToolbarMode::Top);
    let pwa_top = (is_pwa && is_safari && duo.is_none())
        .then(|| cand_key.zip(std_origin).and_then(|(k, sb)| pwa_top_inset(k, sb, input)))
        .flatten();
    let has_safe_top = input.safe_area_top.is_finite() && input.safe_area_top > 0.0;
    let desk_pwa = is_pwa && desk_cand && known_iphone_key && (pwa_top.is_some() || has_safe_top);
    let desk_iphone = desk_cand && (duo.is_some() || is_std || desk_pwa);
    let is_iphone = duo.is_some() || desk_iphone || rep_iphone;
    let ios_major_version = if desk_iphone { desk_ver } else { rep_ver };
    if !is_iphone || (!is_safari && !is_pwa) {
        return BrowserViewportAlignment { is_safari, is_pwa, is_iphone, ios_major_version, ..BrowserViewportAlignment::NONE };
    }

    let foldable_mode = duo.as_ref().map_or(FoldableDisplayMode::None, |d| d.mode);
    let (screen_width, screen_height, landscape) = if let Some(ref d) = duo {
        (d.w, d.h, d.w > d.h)
    } else {
        let (raw_w, raw_h) = (finite_non_neg_f32(input.screen_width), finite_non_neg_f32(input.screen_height));
        if non_duo_landscape { (f32_max(raw_w, raw_h), f32_min(raw_w, raw_h), true) }
        else { (f32_min(raw_w, raw_h), f32_max(raw_w, raw_h), false) }
    };
    let toolbar_mode = if is_pwa { SafariToolbarMode::NotApplicable }
        else if let Some(ref d) = duo { d.bar }
        else if is_iphone && is_safari { std_mode }
        else { SafariToolbarMode::NotApplicable };

    let top_inset = if let Some(ref d) = duo {
        d.top
    } else if is_pwa && is_safari && is_iphone {
        pwa_top
    } else if is_std && is_iphone {
        cand_key.zip(std_origin).map(|(k, origin)| {
            if !matches!(std_mode, SafariToolbarMode::Top) { return origin; }
            let long = k.1 as f32;
            let o = if k == (375, 812, 3) && near(input.small_viewport_height, long - 44.0 - 152.0) { 44.0 } else { origin };
            let exp = long - o - 152.0;
            let vis = if input.visual_viewport_height.is_finite() { input.visual_viewport_height } else { exp };
            o + 60.0 - 16.0 * f32_max(0.0, f32_min(1.0, (vis - exp) / 108.0))
        })
    } else {
        None
    };

    let mirrored = matches!(input.orientation, ScreenOrientationKind::LandscapePrimary);
    let (display_corners, matched) = match foldable_mode {
        FoldableDisplayMode::SplitView => (DisplayCornerRadii::iphone_duo_split_view(), true),
        FoldableDisplayMode::CoverLandscape => (DisplayCornerRadii::iphone_duo_cover(true, mirrored), true),
        FoldableDisplayMode::CoverFullWidth => (DisplayCornerRadii::iphone_duo_cover(landscape, landscape && mirrored), true),
        FoldableDisplayMode::CoverPortrait => (DisplayCornerRadii::iphone_duo_cover(false, false), true),
        FoldableDisplayMode::InnerPortrait | FoldableDisplayMode::InnerLandscape => (DisplayCornerRadii::iphone_duo_inner(), true),
        FoldableDisplayMode::None => {
            let hint = if cand_key == Some((375, 812, 3)) {
                if is_pwa && has_safe_top {
                    if input.safe_area_top > super::IPHONE_MINI_SPEC[2] as f32 { 50.0 } else { 44.0 }
                } else {
                    let is_11p = top_inset.is_some_and(|t| near_exact(t, 44.0))
                        || (matches!(std_mode, SafariToolbarMode::Top) && near(input.small_viewport_height, 812.0 - 44.0 - 152.0))
                        || (std_origin == Some(44.0) && !is_pwa);
                    if is_11p { 44.0 } else { 50.0 }
                }
            } else {
                top_inset.unwrap_or(0.0)
            };
            DisplayCornerRadii::from_iphone_screen(screen_width, screen_height, input.dpr, hint)
                .map_or((DisplayCornerRadii::ZERO, false), |c| (c, true))
        }
    };

    let toolbar_side_inset = if matches!(foldable_mode, FoldableDisplayMode::SplitView | FoldableDisplayMode::CoverPortrait)
        && matches!(toolbar_mode, SafariToolbarMode::Bottom)
    { Some(24.0) } else if matches!(foldable_mode, FoldableDisplayMode::CoverLandscape) && matches!(toolbar_mode, SafariToolbarMode::Bottom) {
        Some(172.0)
    } else if duo.is_none() && is_std && is_iphone {
        match toolbar_mode {
            SafariToolbarMode::Compact => Some(34.0),
            SafariToolbarMode::Top => Some(28.0),
            SafariToolbarMode::Bottom => Some(if cand_key.is_some_and(is_tall_bottom) { 30.0 } else { 24.0 }),
            _ => None,
        }
    } else { None };
    let compact_expanded_bottom = (duo.is_none() && matches!(toolbar_mode, SafariToolbarMode::Bottom) && input.large_viewport_height.is_finite())
        .then(|| finite_non_neg_f32(input.large_viewport_height - 40.0));
    let visible_bottom = if matches!(foldable_mode, FoldableDisplayMode::CoverFullWidth)
        && !(input.visual_viewport_height.is_finite() && input.visual_viewport_height > 0.0)
    { Some(screen_height) } else if input.visual_viewport_height.is_finite() {
        let off = if input.visual_viewport_offset_top.is_finite() { input.visual_viewport_offset_top } else { 0.0 };
        Some(finite_non_neg_f32(input.visual_viewport_height + off))
    } else { None };
    let large_viewport_height = (input.large_viewport_height.is_finite() && input.large_viewport_height >= 0.0).then_some(input.large_viewport_height);
    let right_rail = if !is_pwa && top_inset.is_some() && matches!(foldable_mode, FoldableDisplayMode::CoverPortrait) {
        finite_non_neg_f32(screen_width - finite_non_neg_f32(input.viewport_width))
    } else { 0.0 };
    let can_render_under_toolbar = is_iphone && is_safari && ios_major_version >= 26 && top_inset.is_some()
        && matched && !matches!(foldable_mode, FoldableDisplayMode::CoverLandscape)
        && !(matches!(foldable_mode, FoldableDisplayMode::CoverFullWidth) && landscape);

    BrowserViewportAlignment {
        display_corners, screen_width, screen_height, top_inset, visible_bottom, large_viewport_height,
        compact_expanded_bottom, toolbar_side_inset, right_rail, toolbar_mode, foldable_mode,
        is_safari, is_pwa, is_iphone, ios_major_version, landscape, can_render_under_toolbar,
    }
    .sanitized()
}

#[cfg(test)]
#[path = "safari_tests.rs"]
mod tests;
