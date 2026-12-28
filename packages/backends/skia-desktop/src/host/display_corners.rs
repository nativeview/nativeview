//! OS window corner radius queries for [`nativeview_abi::DisplayCornerRadii`].
//!
//! Emits platform-accurate window corner radii so `CornerRadiusMode::Concentric` and
//! `use_window_display_corner_radii()` automatically hug native OS window chrome on macOS,
//! Windows 11, and Linux.

use nativeview_abi::DisplayCornerRadii;
use winit::window::Window;

/// Parses the major OS version integer from a dot-separated product version string (e.g. `"26.0"`).
#[cfg(any(target_os = "macos", test))]
#[inline]
pub(crate) fn parse_os_major_version(version: &str) -> u32 {
    version
        .trim()
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .unwrap_or(0)
}

/// Computes macOS window corner radii from `DISPLAY_CORNERS_POLICY` via
/// [`DisplayCornerRadii::macos_window`] (`[0.0, 0.0, 10.0, 10.0]` on macOS 11–15,
/// `[0.0, 0.0, 16.0, 16.0]` on macOS 26+, continuous G2 squircle with top corners masked to `0.0`
/// under the standard titlebar; `ZERO` when fullscreen or borderless/undecorated).
#[cfg(any(target_os = "macos", test))]
#[inline]
pub(crate) const fn macos_window_corners(
    os_major: u32,
    is_fullscreen: bool,
    is_decorated: bool,
) -> DisplayCornerRadii {
    if is_fullscreen || !is_decorated {
        return DisplayCornerRadii::ZERO;
    }
    DisplayCornerRadii::macos_window(os_major >= 26, false)
}

/// Computes Windows 11 window corner radii from `DISPLAY_CORNERS_POLICY` via
/// [`DisplayCornerRadii::windows_11_window`] (`[0.0, 0.0, 8.0, 8.0]` circular with top corners
/// masked to `0.0` under the standard Win32 titlebar; `ZERO` when fullscreen, maximized, or
/// undecorated).
#[cfg(any(target_os = "windows", test))]
#[inline]
pub(crate) const fn windows_window_corners(
    is_fullscreen: bool,
    is_maximized: bool,
    is_decorated: bool,
) -> DisplayCornerRadii {
    if is_fullscreen || is_maximized || !is_decorated {
        return DisplayCornerRadii::ZERO;
    }
    let base = DisplayCornerRadii::windows_11_window(false);
    DisplayCornerRadii::new(0.0, 0.0, base.bottom_right, base.bottom_left, base.is_continuous())
}

#[cfg(target_os = "macos")]
fn macos_major_version() -> u32 {
    use std::ffi::{c_char, c_int, c_void};
    use std::sync::OnceLock;

    #[link(name = "System")]
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *const c_void,
            newlen: usize,
        ) -> c_int;
    }

    static MAJOR: OnceLock<u32> = OnceLock::new();
    *MAJOR.get_or_init(|| {
        let mut buf = [0u8; 64];
        let mut len = buf.len();
        // SAFETY: `kern.osproductversion` is NUL-terminated; `buf` is valid for `len` bytes.
        let rc = unsafe {
            sysctlbyname(
                c"kern.osproductversion".as_ptr(),
                buf.as_mut_ptr().cast::<c_void>(),
                &mut len,
                std::ptr::null(),
                0,
            )
        };
        if rc != 0 || len == 0 {
            return 0;
        }
        let end = buf[..len.min(buf.len())]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(len.min(buf.len()));
        core::str::from_utf8(&buf[..end])
            .map(parse_os_major_version)
            .unwrap_or(0)
    })
}

/// Queries the effective OS window corner radii for `window`.
pub(crate) fn query_window_display_corners(window: &Window) -> DisplayCornerRadii {
    #[cfg(target_os = "macos")]
    {
        macos_window_corners(
            macos_major_version(),
            window.fullscreen().is_some(),
            window.is_decorated(),
        )
    }
    #[cfg(target_os = "windows")]
    {
        windows_window_corners(
            window.fullscreen().is_some(),
            window.is_maximized(),
            window.is_decorated(),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = window;
        DisplayCornerRadii::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_corners_handle_os_version_fullscreen_and_borderless() {
        assert_eq!(parse_os_major_version("15.3.1"), 15);
        assert_eq!(parse_os_major_version("26.0"), 26);
        assert_eq!(parse_os_major_version(""), 0);

        let sequoia = macos_window_corners(15, false, true);
        assert_eq!(sequoia, DisplayCornerRadii::macos_window(false, false));
        assert_eq!(sequoia.as_array(), [0.0, 0.0, 10.0, 10.0]);
        assert!(sequoia.is_continuous());

        let tahoe = macos_window_corners(26, false, true);
        assert_eq!(tahoe, DisplayCornerRadii::macos_window(true, false));
        assert_eq!(tahoe.as_array(), [0.0, 0.0, 16.0, 16.0]);
        assert!(tahoe.is_continuous());

        assert_eq!(macos_window_corners(26, true, true), DisplayCornerRadii::ZERO);
        assert_eq!(macos_window_corners(26, false, false), DisplayCornerRadii::ZERO);
    }

    #[test]
    fn windows_corners_handle_normal_maximized_fullscreen_and_borderless() {
        let win11 = windows_window_corners(false, false, true);
        let base = DisplayCornerRadii::windows_11_window(false);
        assert_eq!(
            win11,
            DisplayCornerRadii::new(
                0.0,
                0.0,
                base.bottom_right,
                base.bottom_left,
                base.is_continuous(),
            )
        );
        assert_eq!(win11.as_array(), [0.0, 0.0, 8.0, 8.0]);
        assert!(!win11.is_continuous());

        assert_eq!(windows_window_corners(false, true, true), DisplayCornerRadii::ZERO);
        assert_eq!(windows_window_corners(true, false, true), DisplayCornerRadii::ZERO);
        assert_eq!(windows_window_corners(false, false, false), DisplayCornerRadii::ZERO);
    }
}
