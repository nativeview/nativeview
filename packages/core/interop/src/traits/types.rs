//! Built-in environment value types (`PlatformOs`, `DeviceFormFactor`, `HostToolkit`, `SizeClass`,
//! `ContainerSize`, `Orientation`, `PointerKind`, `ColorScheme`, `UiDensity`, `Locale`) and
//! primitive marker keys.

use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};

pub use crate::surface::{SafeAreaEdges, SafeAreaInsets};
pub use nativeview_tables::keyboard::{
    effective_bottom_inset, keyboard_insets_from_visual_viewport, KeyboardInsetFlags,
    KeyboardInsets, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX,
};

#[inline]
pub(crate) fn f32_changed(old: f32, new: f32) -> bool {
    if old.is_nan() && new.is_nan() {
        false
    } else {
        old != new
    }
}

/// Operating system running the active NV host.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum PlatformOs {
    /// Apple macOS desktop.
    MacOs = 0,
    /// Apple iOS / iPadOS.
    Ios = 1,
    /// Microsoft Windows desktop.
    Windows = 2,
    /// Google Android mobile / tablet.
    Android = 3,
    /// Linux desktop / embedded.
    Linux = 4,
    /// Web browser (WASM).
    Web = 5,
    /// Unrecognized or headless host OS.
    #[default]
    Unknown = 6,
    /// Apple tvOS.
    TvOs = 7,
    /// Apple watchOS.
    WatchOs = 8,
    /// Apple visionOS spatial OS.
    VisionOs = 9,
    /// Android TV / Google TV.
    AndroidTv = 10,
}

/// Sentinel indicating no runtime [`PlatformOs`] override is installed.
const RUNTIME_PLATFORM_OS_UNSET: u8 = u8::MAX;

static RUNTIME_PLATFORM_OS: AtomicU8 = AtomicU8::new(RUNTIME_PLATFORM_OS_UNSET);

/// Installs a process-wide runtime host [`PlatformOs`] override (used by non-browser WASM guests
/// so a single `.wasm` binary reports the real host OS via [`PlatformOs::runtime`]).
#[inline]
pub fn set_runtime_platform_os(os: PlatformOs) {
    RUNTIME_PLATFORM_OS.store(os.as_u8(), Ordering::Release);
}

/// Clears any runtime [`PlatformOs`] override installed via [`set_runtime_platform_os`],
/// reverting [`PlatformOs::runtime`] to [`PlatformOs::current`].
#[inline]
pub fn clear_runtime_platform_os() {
    RUNTIME_PLATFORM_OS.store(RUNTIME_PLATFORM_OS_UNSET, Ordering::Release);
}

impl PlatformOs {
    /// Returns the runtime host OS override set via [`set_runtime_platform_os`], or falls back
    /// to the compile-time target [`Self::current`] when unset.
    #[inline]
    pub fn runtime() -> Self {
        let raw = RUNTIME_PLATFORM_OS.load(Ordering::Acquire);
        if raw == RUNTIME_PLATFORM_OS_UNSET {
            Self::current()
        } else {
            Self::try_from_u8(raw).unwrap_or_else(Self::current)
        }
    }

    /// Detects the compile-time target OS.
    pub const fn current() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::Web
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "macos"))]
        {
            Self::MacOs
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "ios"))]
        {
            Self::Ios
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "tvos"))]
        {
            Self::TvOs
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "watchos"))]
        {
            Self::WatchOs
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "visionos"))]
        {
            Self::VisionOs
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
        {
            Self::Windows
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "android"))]
        {
            Self::Android
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "linux"))]
        {
            Self::Linux
        }
        #[cfg(not(any(
            target_arch = "wasm32",
            target_os = "macos",
            target_os = "ios",
            target_os = "tvos",
            target_os = "watchos",
            target_os = "visionos",
            target_os = "windows",
            target_os = "android",
            target_os = "linux"
        )))]
        {
            Self::Unknown
        }
    }

    /// Returns `true` on any Apple OS (`macOS`, `iOS`, `tvOS`, `watchOS`, `visionOS`).
    #[inline]
    pub const fn is_apple(self) -> bool {
        matches!(
            self,
            Self::MacOs | Self::Ios | Self::TvOs | Self::WatchOs | Self::VisionOs
        )
    }

    /// Returns `true` on mobile operating systems (`iOS`, `Android`).
    #[inline]
    pub const fn is_mobile(self) -> bool {
        matches!(self, Self::Ios | Self::Android)
    }

    /// Returns `true` on desktop operating systems (`macOS`, `Windows`, `Linux`).
    #[inline]
    pub const fn is_desktop(self) -> bool {
        matches!(self, Self::MacOs | Self::Windows | Self::Linux)
    }

    /// Returns `true` on television operating systems (`tvOS`, `AndroidTv`).
    #[inline]
    pub const fn is_tv(self) -> bool {
        matches!(self, Self::TvOs | Self::AndroidTv)
    }

    /// Returns `true` on wearable operating systems (`watchOS`).
    #[inline]
    pub const fn is_watch(self) -> bool {
        matches!(self, Self::WatchOs)
    }

    /// Returns `true` on spatial/XR operating systems (`visionOS`).
    #[inline]
    pub const fn is_spatial(self) -> bool {
        matches!(self, Self::VisionOs)
    }

    /// Returns the default physical device form factor associated with this OS.
    #[inline]
    pub const fn default_form_factor(&self) -> DeviceFormFactor {
        match self {
            Self::Ios | Self::Android => DeviceFormFactor::Phone,
            Self::MacOs | Self::Windows | Self::Linux | Self::Web | Self::Unknown => {
                DeviceFormFactor::Desktop
            }
            Self::TvOs | Self::AndroidTv => DeviceFormFactor::Tv,
            Self::WatchOs => DeviceFormFactor::Watch,
            Self::VisionOs => DeviceFormFactor::Spatial,
        }
    }
}

/// Physical device form factor running the active NV surface.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DeviceFormFactor {
    /// Handheld phone form factor.
    Phone = 0,
    /// Tablet / foldable form factor.
    Tablet = 1,
    /// Desktop / laptop form factor.
    #[default]
    Desktop = 2,
    /// Living-room 10-foot television display.
    Tv = 3,
    /// Wrist-worn watch display.
    Watch = 4,
    /// Spatial computing / XR headset.
    Spatial = 5,
}

/// Native rendering or embedding host toolkit backing the surface.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HostToolkit {
    /// Native View Engine GPU Skia renderer.
    Skia = 0,
    /// macOS AppKit host.
    AppKit = 1,
    /// iOS / tvOS UIKit host.
    UiKit = 2,
    /// Windows Win32 host.
    Win32 = 3,
    /// Windows WinUI / Fabric host.
    WinUiFabric = 4,
    /// Android Jetpack Compose host.
    AndroidCompose = 5,
    /// Android classic View system host.
    AndroidViews = 6,
    /// Qt Widgets / Quick host.
    Qt = 7,
    /// GTK4 Linux host.
    Gtk = 8,
    /// Apple SwiftUI host.
    SwiftUi = 9,
    /// Flutter engine host.
    Flutter = 10,
    /// Browser DOM host.
    WebDom = 11,
    /// Headless / offscreen test host.
    #[default]
    Headless = 12,
}

/// Responsive layout breakpoint class (horizontal or vertical).
///
/// Breakpoints:
/// - `< 600` logical px => [`SizeClass::Compact`]
/// - `600..1024` logical px => [`SizeClass::Medium`]
/// - `>= 1024` logical px => [`SizeClass::Expanded`]
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SizeClass {
    /// Compact viewport (`< 600` logical px, e.g. phone portrait).
    #[default]
    Compact = 0,
    /// Medium viewport (`600..1024` logical px, e.g. tablet / split view).
    Medium = 1,
    /// Expanded viewport (`>= 1024` logical px, e.g. desktop / landscape tablet).
    Expanded = 2,
}

impl SizeClass {
    /// Width threshold separating [`SizeClass::Compact`] and [`SizeClass::Medium`].
    pub const MEDIUM_MIN: f32 = 600.0;
    /// Width threshold separating [`SizeClass::Medium`] and [`SizeClass::Expanded`].
    pub const EXPANDED_MIN: f32 = 1024.0;

    /// Lower bound width in logical px for this [`SizeClass`].
    #[inline]
    pub const fn min_width(self) -> f32 {
        match self {
            Self::Compact => 0.0,
            Self::Medium => Self::MEDIUM_MIN,
            Self::Expanded => Self::EXPANDED_MIN,
        }
    }

    /// Computes the discrete [`SizeClass`] for a logical width (or extent).
    #[inline]
    pub fn from_width(width: f32) -> Self {
        if !width.is_finite() || width < Self::MEDIUM_MIN {
            Self::Compact
        } else if width < Self::EXPANDED_MIN {
            Self::Medium
        } else {
            Self::Expanded
        }
    }

    /// Computes the discrete [`SizeClass`] for a logical height.
    #[inline]
    pub fn from_height(height: f32) -> Self {
        Self::from_width(height)
    }
}

/// Scoped `@container`-style dimensions and derived [`SizeClass`] for Skia/Fabric/Web subtrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainerSize {
    /// Logical container width in points.
    pub width: f32,
    /// Logical container height in points.
    pub height: f32,
    /// Breakpoint [`SizeClass`] derived from `width`.
    pub class: SizeClass,
}

impl ContainerSize {
    /// Zero-sized `0 x 0` compact container.
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
        class: SizeClass::Compact,
    };

    /// Constructs a sanitized [`ContainerSize`] (clamping non-finite/negative values to `0.0`).
    #[inline]
    pub fn new(width: f32, height: f32) -> Self {
        let w = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let h = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        Self {
            width: w,
            height: h,
            class: SizeClass::from_width(w),
        }
    }
}

impl Default for ContainerSize {
    fn default() -> Self {
        Self::ZERO
    }
}

/// Viewport orientation derived from width vs height.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewportOrientation {
    /// Height exceeds width.
    #[default]
    Portrait = 0,
    /// Width is greater than or equal to height.
    Landscape = 1,
}

impl ViewportOrientation {
    /// Derives [`ViewportOrientation`] from logical `(width, height)`.
    #[inline]
    pub fn from_dimensions(width: f32, height: f32) -> Self {
        if width >= height {
            Self::Landscape
        } else {
            Self::Portrait
        }
    }
}

/// Primary pointing or navigation input device precision (`@media (pointer: ...)` plus TV,
/// wearable, and spatial input modalities).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointerKind {
    /// Accurate pointer such as a mouse, trackpad, or stylus.
    #[default]
    Fine = 0,
    /// Touch-finger coarse pointer.
    Coarse = 1,
    /// No pointing device available (keyboard-only / headless).
    None = 2,
    /// Directional TV remote / Siri Remote / D-Pad / gamepad navigation.
    Remote = 3,
    /// Digital Crown / rotary bezel + compact touch interaction.
    Crown = 4,
    /// Eye tracking + pinch gaze interaction on visionOS / XR headsets.
    Gaze = 5,
}

pub use nativeview_abi::ColorScheme;

/// Visual spacing/control density preference.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
pub enum UiDensity {
    /// Tighter padding and smaller touch targets for information-dense desktop UIs.
    Compact = 0,
    /// Balanced default spacing across desktop and mobile.
    #[default]
    Comfortable = 1,
    /// Generous padding and larger hit targets for touch/TV/accessibility ergonomics.
    Spacious = 2,
}

/// Inline zero-allocation BCP-47 language tag (up to 23 UTF-8 bytes) with RTL detection.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Locale {
    bytes: [u8; 23],
    len: u8,
}

impl Locale {
    /// Default US English locale (`"en-US"`).
    pub const EN_US: Self = Self::from_ascii_bytes(b"en-US");

    const fn from_ascii_bytes(src: &[u8]) -> Self {
        let mut bytes = [0u8; 23];
        let max = if src.len() < 23 { src.len() } else { 23 };
        let mut i = 0;
        while i < max {
            bytes[i] = src[i];
            i += 1;
        }
        Self {
            bytes,
            len: max as u8,
        }
    }

    /// Constructs a compact [`Locale`] from a BCP-47 tag (defaults to `"en-US"` if blank).
    pub fn new(tag: &str) -> Self {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return Self::EN_US;
        }
        let mut end = trimmed.len().min(23);
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        let mut bytes = [0u8; 23];
        bytes[..end].copy_from_slice(&trimmed.as_bytes()[..end]);
        Self {
            bytes,
            len: end as u8,
        }
    }

    /// Borrows this locale as a UTF-8 BCP-47 string slice.
    #[inline]
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("en-US")
    }

    /// Returns the primary language subtag (e.g. `"ar"` from `"ar-SA"` or `"en"` from `"en_US"`).
    #[inline]
    pub fn primary_language(&self) -> &str {
        let s = self.as_str();
        match s.find(['-', '_']) {
            Some(idx) => &s[..idx],
            None => s,
        }
    }

    /// Returns `true` if the locale's primary script/language is right-to-left (RTL).
    #[inline]
    pub fn is_rtl(&self) -> bool {
        let lang = self.primary_language();
        lang.eq_ignore_ascii_case("ar")
            || lang.eq_ignore_ascii_case("he")
            || lang.eq_ignore_ascii_case("iw")
            || lang.eq_ignore_ascii_case("fa")
            || lang.eq_ignore_ascii_case("ur")
            || lang.eq_ignore_ascii_case("ps")
            || lang.eq_ignore_ascii_case("sd")
            || lang.eq_ignore_ascii_case("ug")
            || lang.eq_ignore_ascii_case("yi")
            || lang.eq_ignore_ascii_case("dv")
            || lang.eq_ignore_ascii_case("ku")
            || lang.eq_ignore_ascii_case("ckb")
            || lang.eq_ignore_ascii_case("syr")
            || lang.eq_ignore_ascii_case("nqo")
    }
}

impl Default for Locale {
    fn default() -> Self {
        Self::EN_US
    }
}

impl fmt::Debug for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Locale").field(&self.as_str()).finish()
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for Locale {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for Locale {
    fn from(value: String) -> Self {
        Self::new(&value)
    }
}

// =============================================================================
// Marker TraitKeys for Primitive-Valued Built-In Traits
// =============================================================================

/// Vertical responsive [`SizeClass`] key (`< 600` Compact, `600..1024` Medium, `>= 1024` Expanded).
pub struct VerticalSizeClass;
/// Display scale factor (`f32`, e.g. `1.0`, `2.0`, `3.0`).
pub struct ScaleFactor;
/// Whether the primary pointer supports hover interactions (`bool`).
pub struct CanHover;
/// Whether a hardware keyboard is attached (`bool`).
pub struct HasHardwareKeyboard;
/// Whether the user prefers reduced motion (`bool`).
pub struct ReducedMotion;
/// Whether high-contrast accessibility mode is active (`bool`).
pub struct HighContrast;
/// Dynamic typography scale factor (`f32`, default `1.0`, clamped to `[0.5, 3.5]`).
pub struct TextScale;

impl TextScale {
    /// Default unscaled typography multiplier (`100%`).
    pub const DEFAULT: f32 = 1.0;
    /// Minimum permitted typography multiplier (`50%`).
    pub const MIN: f32 = 0.5;
    /// Maximum permitted typography multiplier (`350%`).
    pub const MAX: f32 = 3.5;

    /// Sanitizes an arbitrary text-scale factor into `[Self::MIN, Self::MAX]`,
    /// mapping `NaN`, `±Inf`, and non-positive values (`<= 0.0`) back to `1.0`.
    #[inline]
    pub const fn sanitize(scale: f32) -> f32 {
        if !scale.is_finite() || scale <= 0.0 {
            Self::DEFAULT
        } else if scale < Self::MIN {
            Self::MIN
        } else if scale > Self::MAX {
            Self::MAX
        } else {
            scale
        }
    }
}

#[cfg(test)]
mod runtime_platform_os_tests {
    use super::*;

    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            clear_runtime_platform_os();
        }
    }

    #[test]
    fn runtime_platform_os_override_roundtrip_and_fallback() {
        let _guard = ResetGuard;
        clear_runtime_platform_os();
        assert_eq!(PlatformOs::runtime(), PlatformOs::current());

        for &os in &PlatformOs::ALL {
            set_runtime_platform_os(os);
            assert_eq!(PlatformOs::runtime(), os);
        }

        clear_runtime_platform_os();
        assert_eq!(PlatformOs::runtime(), PlatformOs::current());

        // Corrupted/invalid discriminant falls back safely to `current()`.
        RUNTIME_PLATFORM_OS.store(200, Ordering::Release);
        assert_eq!(PlatformOs::runtime(), PlatformOs::current());
    }
}
