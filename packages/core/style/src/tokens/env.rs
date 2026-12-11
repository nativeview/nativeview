//! Runtime platform identity ([`PlatformKind`]) and ambient environment values ([`StyleEnv`]).

use core::cell::Cell;
use core::marker::PhantomData;
use std::sync::atomic::{AtomicU8, Ordering};

use nativeview_abi::num::canonical_f32_bits;
use nativeview_abi::xxh64_words;

use super::SafeAreaEdge;

/// Target host platform category for platform-conditional styling (`ios:`, `android:`, `web:`, etc.).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, nativeview_abi::ReprEnum)]
pub enum PlatformKind {
    /// Apple iOS / iPadOS.
    Ios = 0,
    /// Google Android.
    Android = 1,
    /// Apple macOS.
    Macos = 2,
    /// Microsoft Windows.
    Windows = 3,
    /// Desktop Linux.
    Linux = 4,
    /// Web browser (WASM / DOM / SSR).
    Web = 5,
    /// Living-room TV platforms (tvOS / Android TV).
    Tv = 6,
}

/// Sentinel indicating no runtime [`PlatformKind`] override is installed.
const RUNTIME_PLATFORM_KIND_UNSET: u8 = u8::MAX;

static RUNTIME_PLATFORM_KIND: AtomicU8 = AtomicU8::new(RUNTIME_PLATFORM_KIND_UNSET);

thread_local! {
    static THREAD_PLATFORM_KIND: Cell<u8> = const { Cell::new(RUNTIME_PLATFORM_KIND_UNSET) };
}

/// RAII guard returned by [`scoped_runtime_platform_kind`] that restores the previous thread-local
/// [`PlatformKind`] override on drop.
#[must_use = "dropping the guard immediately restores the previous PlatformKind override"]
pub struct RuntimePlatformKindGuard {
    prev: u8,
    _not_send: PhantomData<*const ()>,
}

impl Drop for RuntimePlatformKindGuard {
    #[inline]
    fn drop(&mut self) {
        THREAD_PLATFORM_KIND.with(|cell| cell.set(self.prev));
    }
}

/// Temporarily overrides [`PlatformKind::runtime`] on the calling thread only, restoring the
/// previous thread-local override when the returned guard is dropped.
///
/// Preferred over [`set_runtime_platform_kind`] in parallel tests and multi-threaded server/preview
/// rendering because it never mutates process-wide state.
#[inline]
pub fn scoped_runtime_platform_kind(kind: PlatformKind) -> RuntimePlatformKindGuard {
    let prev = THREAD_PLATFORM_KIND.with(|cell| cell.replace(kind.as_u8()));
    RuntimePlatformKindGuard {
        prev,
        _not_send: PhantomData,
    }
}

/// Installs a process-wide runtime host [`PlatformKind`] override (used by non-browser WASM guests
/// so a single `.wasm` binary reports the real host platform via [`PlatformKind::runtime`]).
///
/// Under `#[cfg(test)]` within `nativeview-style`, writes to the thread-local override slot so
/// parallel unit tests never race across threads.
#[inline]
pub fn set_runtime_platform_kind(kind: PlatformKind) {
    #[cfg(test)]
    {
        THREAD_PLATFORM_KIND.with(|cell| cell.set(kind.as_u8()));
    }
    #[cfg(not(test))]
    {
        RUNTIME_PLATFORM_KIND.store(kind.as_u8(), Ordering::Release);
    }
}

/// Clears any runtime [`PlatformKind`] override installed via [`set_runtime_platform_kind`],
/// reverting [`PlatformKind::runtime`] to [`PlatformKind::current`].
#[inline]
pub fn clear_runtime_platform_kind() {
    #[cfg(test)]
    {
        THREAD_PLATFORM_KIND.with(|cell| cell.set(RUNTIME_PLATFORM_KIND_UNSET));
    }
    #[cfg(not(test))]
    {
        RUNTIME_PLATFORM_KIND.store(RUNTIME_PLATFORM_KIND_UNSET, Ordering::Release);
    }
}

impl PlatformKind {
    /// Returns the active runtime host platform override (checking the thread-local override from
    /// [`scoped_runtime_platform_kind`] first, then the process-wide override from
    /// [`set_runtime_platform_kind`]), or falls back to the compile-time target [`Self::current`]
    /// when unset.
    #[inline]
    pub fn runtime() -> Self {
        let tls = THREAD_PLATFORM_KIND.with(Cell::get);
        let raw = if tls != RUNTIME_PLATFORM_KIND_UNSET {
            tls
        } else {
            RUNTIME_PLATFORM_KIND.load(Ordering::Acquire)
        };
        if raw == RUNTIME_PLATFORM_KIND_UNSET {
            Self::current()
        } else {
            Self::try_from_u8(raw).unwrap_or_else(Self::current)
        }
    }

    /// Compile-time target platform detected from Rust `cfg` attributes.
    #[inline]
    pub const fn current() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            Self::Web
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "ios"))]
        {
            Self::Ios
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "tvos"))]
        {
            Self::Tv
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "android"))]
        {
            Self::Android
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "macos"))]
        {
            Self::Macos
        }
        #[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
        {
            Self::Windows
        }
        #[cfg(all(
            not(target_arch = "wasm32"),
            not(target_os = "ios"),
            not(target_os = "tvos"),
            not(target_os = "android"),
            not(target_os = "macos"),
            not(target_os = "windows")
        ))]
        {
            Self::Linux
        }
    }

    /// Returns `true` for handheld mobile platforms (`Ios` or `Android`).
    #[inline]
    pub const fn is_mobile(self) -> bool {
        matches!(self, Self::Ios | Self::Android)
    }

    /// Returns `true` for desktop OS platforms (`Macos`, `Windows`, or `Linux`).
    #[inline]
    pub const fn is_desktop(self) -> bool {
        matches!(self, Self::Macos | Self::Windows | Self::Linux)
    }

    /// Returns `true` for Apple OS platforms (`Ios`, `Macos`, or `Tv`).
    #[inline]
    pub const fn is_apple(self) -> bool {
        matches!(self, Self::Ios | Self::Macos | Self::Tv)
    }

    /// Returns `true` for browser Web targets (`Web`).
    #[inline]
    pub const fn is_web(self) -> bool {
        matches!(self, Self::Web)
    }

    /// Canonical lowercase platform identifier (`"ios"`, `"android"`, ..., `"tv"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Web => "web",
            Self::Tv => "tv",
        }
    }

    /// Parses a platform variant prefix name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.as_str() == name)
    }
}

/// Ambient runtime styling environment (`Copy`, zero heap allocations).
///
/// Carries host platform identity, layout direction, OS safe-area/keyboard insets, device pixel
/// ratio, Dynamic Type / density scales, and accessibility motion/pointer hints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleEnv {
    /// Active target platform (defaults to [`PlatformKind::runtime()`]).
    pub platform: PlatformKind,
    /// `true` when the active writing direction is right-to-left (`rtl:`).
    pub is_rtl: bool,
    /// Safe-area insets in logical pixels ordered `[top, right, bottom, left]`.
    pub safe_insets: [f32; 4],
    /// Visible soft-keyboard bottom overlap in logical pixels (`pb-kb`).
    pub keyboard_bottom: f32,
    /// Device pixel ratio used for [`super::LengthExpr::Hairline`] (`1.0 / dpr`).
    pub dpr: f32,
    /// OS Dynamic Type / font-scale multiplier (`0.5..=3.5`, default `1.0`).
    pub text_scale: f32,
    /// Spacing density multiplier (`0.5..=2.0`, default `1.0`).
    pub density_scale: f32,
    /// `true` when OS reduced-motion preference is active (`motion-reduce:`).
    pub reduced_motion: bool,
    /// `true` when the primary pointer is coarse/touch (`pointer-coarse:`).
    pub coarse_pointer: bool,
}

impl Default for StyleEnv {
    #[inline]
    fn default() -> Self {
        Self::new(PlatformKind::runtime())
    }
}

impl StyleEnv {
    /// Constructs a default [`StyleEnv`] for `platform` (`dpr = 1.0`, `text_scale = 1.0`,
    /// `density_scale = 1.0`, zero insets).
    #[inline]
    pub const fn new(platform: PlatformKind) -> Self {
        Self {
            platform,
            is_rtl: false,
            safe_insets: [0.0; 4],
            keyboard_bottom: 0.0,
            dpr: 1.0,
            text_scale: 1.0,
            density_scale: 1.0,
            reduced_motion: false,
            coarse_pointer: false,
        }
    }

    /// Returns the sanitized non-negative safe-area inset for `edge` in logical pixels.
    #[inline]
    pub fn safe_inset(&self, edge: SafeAreaEdge) -> f32 {
        let raw = self.safe_insets[edge.index()];
        if raw.is_finite() && raw > 0.0 {
            raw.min(nativeview_abi::num::MAX_STYLE_SCALAR)
        } else {
            0.0
        }
    }

    /// Returns the sanitized non-negative soft-keyboard bottom inset in logical pixels.
    #[inline]
    pub fn sanitized_keyboard_bottom(&self) -> f32 {
        if self.keyboard_bottom.is_finite() && self.keyboard_bottom > 0.0 {
            self.keyboard_bottom
                .min(nativeview_abi::num::MAX_STYLE_SCALAR)
        } else {
            0.0
        }
    }

    /// Returns the sanitized device pixel ratio (`1.0..=8.0`, fallback `1.0`).
    #[inline]
    pub fn sanitized_dpr(&self) -> f32 {
        if self.dpr.is_finite() && self.dpr > 0.0 {
            self.dpr.clamp(1.0, 8.0)
        } else {
            1.0
        }
    }

    /// Logical width of one physical device pixel (`1.0 / dpr`, clamped to `0.25..=1.0`).
    #[inline]
    pub fn hairline_px(&self) -> f32 {
        (1.0 / self.sanitized_dpr()).clamp(0.25, 1.0)
    }

    /// Returns the sanitized Dynamic Type / font-scale multiplier (`0.5..=3.5`, fallback `1.0`).
    #[inline]
    pub fn sanitized_text_scale(&self) -> f32 {
        if self.text_scale.is_finite() && self.text_scale > 0.0 {
            self.text_scale.clamp(0.5, 3.5)
        } else {
            1.0
        }
    }

    /// Returns the sanitized density multiplier (`0.5..=2.0`, fallback `1.0`).
    #[inline]
    pub fn sanitized_density_scale(&self) -> f32 {
        if self.density_scale.is_finite() && self.density_scale > 0.0 {
            self.density_scale.clamp(0.5, 2.0)
        } else {
            1.0
        }
    }

    /// Computes a deterministic 64-bit XXH64 fingerprint of this environment for
    /// [`crate::ThemeStyleCache`] keying (zero heap allocations).
    #[inline]
    pub fn env_hash(&self) -> u64 {
        let flags = (self.platform as u32)
            | (u32::from(self.is_rtl) << 8)
            | (u32::from(self.reduced_motion) << 9)
            | (u32::from(self.coarse_pointer) << 10);
        let words = [
            flags,
            canonical_f32_bits(self.safe_inset(SafeAreaEdge::Top)),
            canonical_f32_bits(self.safe_inset(SafeAreaEdge::Right)),
            canonical_f32_bits(self.safe_inset(SafeAreaEdge::Bottom)),
            canonical_f32_bits(self.safe_inset(SafeAreaEdge::Left)),
            canonical_f32_bits(self.sanitized_keyboard_bottom()),
            canonical_f32_bits(self.sanitized_dpr()),
            canonical_f32_bits(self.sanitized_text_scale()),
            canonical_f32_bits(self.sanitized_density_scale()),
        ];
        xxh64_words(&words, 0x4E56_454E_5631_0001)
    }
}

#[cfg(test)]
mod runtime_platform_kind_tests {
    use super::*;

    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            clear_runtime_platform_kind();
        }
    }

    #[test]
    fn runtime_platform_kind_override_and_is_web() {
        let _guard = ResetGuard;
        clear_runtime_platform_kind();
        assert_eq!(PlatformKind::runtime(), PlatformKind::current());
        assert!(PlatformKind::Web.is_web());
        assert!(!PlatformKind::Ios.is_web());
        assert!(!PlatformKind::Macos.is_web());

        for &kind in &PlatformKind::ALL {
            set_runtime_platform_kind(kind);
            assert_eq!(PlatformKind::runtime(), kind);
            assert_eq!(StyleEnv::default().platform, kind);
            assert_eq!(PlatformKind::runtime().is_web(), kind == PlatformKind::Web);
        }

        clear_runtime_platform_kind();
        assert_eq!(PlatformKind::runtime(), PlatformKind::current());

        // Invalid raw discriminant falls back safely to `current()`.
        THREAD_PLATFORM_KIND.with(|cell| cell.set(200));
        assert_eq!(PlatformKind::runtime(), PlatformKind::current());
    }

    #[test]
    fn scoped_runtime_platform_kind_nests_restores_and_isolates_threads() {
        clear_runtime_platform_kind();
        assert_eq!(PlatformKind::runtime(), PlatformKind::current());

        {
            let _outer = scoped_runtime_platform_kind(PlatformKind::Web);
            assert_eq!(PlatformKind::runtime(), PlatformKind::Web);
            assert!(PlatformKind::runtime().is_web());

            // Sibling threads do not observe this thread's scoped override.
            let sibling_kind = std::thread::spawn(PlatformKind::runtime).join().unwrap();
            assert_eq!(sibling_kind, PlatformKind::current());

            {
                let _inner = scoped_runtime_platform_kind(PlatformKind::Ios);
                assert_eq!(PlatformKind::runtime(), PlatformKind::Ios);
                assert!(!PlatformKind::runtime().is_web());
            }
            assert_eq!(PlatformKind::runtime(), PlatformKind::Web);
        }

        assert_eq!(PlatformKind::runtime(), PlatformKind::current());
    }
}
