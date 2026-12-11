//! Host operating system identity ([`PlatformOs`]) and runtime override hooks for non-browser
//! WASM guests and parallel tests.

use core::cell::Cell;
use core::marker::PhantomData;
use std::sync::atomic::{AtomicU8, Ordering};

use super::types::DeviceFormFactor;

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

thread_local! {
    static THREAD_PLATFORM_OS: Cell<u8> = const { Cell::new(RUNTIME_PLATFORM_OS_UNSET) };
}

/// RAII guard returned by [`scoped_runtime_platform_os`] that restores the previous thread-local
/// [`PlatformOs`] override on drop.
#[must_use = "dropping the guard immediately restores the previous PlatformOs override"]
pub struct RuntimePlatformOsGuard {
    prev: u8,
    _not_send: PhantomData<*const ()>,
}

impl Drop for RuntimePlatformOsGuard {
    #[inline]
    fn drop(&mut self) {
        THREAD_PLATFORM_OS.with(|cell| cell.set(self.prev));
    }
}

/// Temporarily overrides [`PlatformOs::runtime`] on the calling thread only, restoring the
/// previous thread-local override when the returned guard is dropped.
///
/// Preferred over [`set_runtime_platform_os`] in parallel tests and multi-threaded server/preview
/// rendering because it never mutates process-wide state.
#[inline]
pub fn scoped_runtime_platform_os(os: PlatformOs) -> RuntimePlatformOsGuard {
    let prev = THREAD_PLATFORM_OS.with(|cell| cell.replace(os.as_u8()));
    RuntimePlatformOsGuard {
        prev,
        _not_send: PhantomData,
    }
}

/// Installs a process-wide runtime host [`PlatformOs`] override (used by non-browser WASM guests
/// so a single `.wasm` binary reports the real host OS via [`PlatformOs::runtime`]).
///
/// Under `#[cfg(test)]` within `nativeview-interop`, writes to the thread-local override slot so
/// parallel unit tests never race across threads.
#[inline]
pub fn set_runtime_platform_os(os: PlatformOs) {
    #[cfg(test)]
    {
        THREAD_PLATFORM_OS.with(|cell| cell.set(os.as_u8()));
    }
    #[cfg(not(test))]
    {
        RUNTIME_PLATFORM_OS.store(os.as_u8(), Ordering::Release);
    }
}

/// Clears any runtime [`PlatformOs`] override installed via [`set_runtime_platform_os`],
/// reverting [`PlatformOs::runtime`] to [`PlatformOs::current`].
#[inline]
pub fn clear_runtime_platform_os() {
    #[cfg(test)]
    {
        THREAD_PLATFORM_OS.with(|cell| cell.set(RUNTIME_PLATFORM_OS_UNSET));
    }
    #[cfg(not(test))]
    {
        RUNTIME_PLATFORM_OS.store(RUNTIME_PLATFORM_OS_UNSET, Ordering::Release);
    }
}

impl PlatformOs {
    /// Returns the active runtime host OS override (checking the thread-local override from
    /// [`scoped_runtime_platform_os`] first, then the process-wide override from
    /// [`set_runtime_platform_os`]), or falls back to the compile-time target [`Self::current`]
    /// when unset.
    #[inline]
    pub fn runtime() -> Self {
        let tls = THREAD_PLATFORM_OS.with(Cell::get);
        let raw = if tls != RUNTIME_PLATFORM_OS_UNSET {
            tls
        } else {
            RUNTIME_PLATFORM_OS.load(Ordering::Acquire)
        };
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
        THREAD_PLATFORM_OS.with(|cell| cell.set(200));
        assert_eq!(PlatformOs::runtime(), PlatformOs::current());
    }

    #[test]
    fn scoped_runtime_platform_os_nests_restores_and_isolates_threads() {
        clear_runtime_platform_os();
        assert_eq!(PlatformOs::runtime(), PlatformOs::current());

        {
            let _outer = scoped_runtime_platform_os(PlatformOs::Windows);
            assert_eq!(PlatformOs::runtime(), PlatformOs::Windows);

            // Sibling threads do not observe this thread's scoped override.
            let sibling_os = std::thread::spawn(PlatformOs::runtime).join().unwrap();
            assert_eq!(sibling_os, PlatformOs::current());

            {
                let _inner = scoped_runtime_platform_os(PlatformOs::Ios);
                assert_eq!(PlatformOs::runtime(), PlatformOs::Ios);
            }
            assert_eq!(PlatformOs::runtime(), PlatformOs::Windows);
        }

        assert_eq!(PlatformOs::runtime(), PlatformOs::current());
    }
}
