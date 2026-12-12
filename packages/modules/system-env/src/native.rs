//! Native OS system theme & locale backends backed by the canonical per-OS C/ObjC cores
//! (`NativeViewSystemEnvAppleCore`, `nv_system_env_win_core`, `nv_system_env_linux_core`).

use nativeview_abi::NvModStatus;

use crate::{LocaleSnapshot, RawThemeSnapshot, SystemEnvBackend, ThemeSnapshot};

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
))]
use crate::{ColorScheme, ContrastLevel};

pub use crate::parse::{parse_linux_text_scale, parse_locale_tag};
#[cfg(all(
    not(any(target_os = "macos", target_os = "ios", target_os = "windows")),
    not(target_arch = "wasm32"),
    not(all(target_os = "linux", nv_linux_gio))
))]
use crate::parse::parse_positive_scale_env;

/// Native OS [`SystemEnvBackend`] backed by canonical Apple, Win32, and Linux C/ObjC cores.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeSystemEnv;

impl NativeSystemEnv {
    /// Creates a new [`NativeSystemEnv`] handle.
    pub const fn new() -> Self {
        Self
    }
}

impl SystemEnvBackend for NativeSystemEnv {
    fn get_theme(&self) -> Result<RawThemeSnapshot, NvModStatus> {
        platform::get_theme()
            .map(RawThemeSnapshot::from)
            .map_err(NvModStatus::from)
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NvModStatus> {
        platform::get_locale().map_err(NvModStatus::from)
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
))]
#[repr(C)]
#[derive(Default)]
struct CoreRawTheme {
    color_scheme: u8,
    contrast: u8,
    reduced_motion: u8,
    reduced_transparency: u8,
    accent_rgba: u32,
    font_scale_x1000: u16,
    scale_factor_x100: u16,
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nv_linux_gio)
))]
fn theme_from_core(raw: CoreRawTheme) -> ThemeSnapshot {
    ThemeSnapshot {
        color_scheme: match raw.color_scheme {
            1 => Some(ColorScheme::Light),
            2 => Some(ColorScheme::Dark),
            _ => None,
        },
        contrast: if raw.contrast == 1 {
            ContrastLevel::High
        } else {
            ContrastLevel::Standard
        },
        reduced_motion: raw.reduced_motion != 0,
        reduced_transparency: raw.reduced_transparency != 0,
        accent_rgba: raw.accent_rgba,
        font_scale_x1000: raw.font_scale_x1000,
        scale_factor_x100: raw.scale_factor_x100,
    }
}

#[cfg(any(target_os = "windows", all(target_os = "linux", nv_linux_gio)))]
unsafe extern "C" fn raw_tag_locale_cb(
    ctx: *mut std::ffi::c_void,
    raw_tag: *const u8,
    raw_len: usize,
    tz: *const u8,
    tz_len: usize,
    uses_24h: u8,
) {
    if ctx.is_null() {
        return;
    }
    let tag_bytes = if raw_tag.is_null() || raw_len == 0 {
        &[]
    } else {
        // SAFETY: `raw_tag..raw_tag+raw_len` is a valid slice provided synchronously by the C core.
        unsafe { std::slice::from_raw_parts(raw_tag, raw_len) }
    };
    let tz_bytes = if tz.is_null() || tz_len == 0 {
        &[]
    } else {
        // SAFETY: `tz..tz+tz_len` is a valid slice provided synchronously by the C core.
        unsafe { std::slice::from_raw_parts(tz, tz_len) }
    };
    let raw_str = std::str::from_utf8(tag_bytes).unwrap_or("en-US");
    let tz_str = std::str::from_utf8(tz_bytes)
        .ok()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    // SAFETY: `ctx` points to a live `LocaleSnapshot` on the caller's stack.
    let out = unsafe { &mut *(ctx as *mut LocaleSnapshot) };
    *out = parse_locale_tag(raw_str, tz_str, uses_24h != 0);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod platform {
    use std::ffi::c_void;

    use nativeview_host_services::ServiceError;

    use crate::{LocaleSnapshot, TextDirection, ThemeSnapshot};

    use super::{theme_from_core, CoreRawTheme};

    type AppleLocaleCb = unsafe extern "C" fn(
        ctx: *mut c_void,
        tag: *const u8,
        tag_len: usize,
        lang: *const u8,
        lang_len: usize,
        region: *const u8,
        region_len: usize,
        is_rtl: u8,
        uses_24h: u8,
        tz: *const u8,
        tz_len: usize,
    );

    unsafe extern "C" {
        fn nv_system_env_apple_rs_get_theme(out_theme: *mut CoreRawTheme);
        fn nv_system_env_apple_rs_get_locale(cb: AppleLocaleCb, ctx: *mut c_void);
    }

    fn decode_utf8(ptr: *const u8, len: usize, fallback: &str) -> String {
        if ptr.is_null() || len == 0 {
            return fallback.to_owned();
        }
        // SAFETY: slice is valid for the duration of the synchronous callback.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        std::str::from_utf8(bytes).unwrap_or(fallback).to_owned()
    }

    unsafe extern "C" fn apple_locale_cb(
        ctx: *mut c_void,
        tag: *const u8,
        tag_len: usize,
        lang: *const u8,
        lang_len: usize,
        region: *const u8,
        region_len: usize,
        is_rtl: u8,
        uses_24h: u8,
        tz: *const u8,
        tz_len: usize,
    ) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: `ctx` points to a stack `LocaleSnapshot` alive for this synchronous call.
        let out = unsafe { &mut *(ctx as *mut LocaleSnapshot) };
        *out = LocaleSnapshot {
            tag: decode_utf8(tag, tag_len, "en-US"),
            language: decode_utf8(lang, lang_len, "en"),
            region: decode_utf8(region, region_len, ""),
            text_direction: if is_rtl != 0 {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            },
            uses_24h_clock: uses_24h != 0,
            timezone: decode_utf8(tz, tz_len, "UTC"),
        };
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let mut raw = CoreRawTheme::default();
        // SAFETY: `&mut raw` is a valid aligned `CoreRawTheme` out-pointer matching `NvSystemEnvAppleTheme`.
        unsafe { nv_system_env_apple_rs_get_theme(&mut raw) };
        Ok(theme_from_core(raw))
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut out = LocaleSnapshot::default();
        // SAFETY: `&mut out` lives for the entire synchronous C callback invocation.
        unsafe {
            nv_system_env_apple_rs_get_locale(
                apple_locale_cb,
                (&mut out as *mut LocaleSnapshot).cast(),
            );
        }
        Ok(out)
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::ffi::c_void;

    use nativeview_host_services::ServiceError;

    use crate::{LocaleSnapshot, ThemeSnapshot};

    use super::{raw_tag_locale_cb, theme_from_core, CoreRawTheme};

    type WinLocaleCb = unsafe extern "C" fn(
        ctx: *mut c_void,
        raw_tag: *const u8,
        raw_len: usize,
        tz: *const u8,
        tz_len: usize,
        uses_24h: u8,
    );

    unsafe extern "C" {
        fn nv_system_env_win_rs_get_theme(
            owner_hwnd: *mut c_void,
            fallback_dpi: u32,
            out_theme: *mut CoreRawTheme,
        );
        fn nv_system_env_win_rs_get_locale(cb: WinLocaleCb, ctx: *mut c_void);
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let mut raw = CoreRawTheme::default();
        // SAFETY: `&mut raw` is a valid out-pointer matching `NvSystemEnvWinTheme`.
        unsafe { nv_system_env_win_rs_get_theme(std::ptr::null_mut(), 96, &mut raw) };
        Ok(theme_from_core(raw))
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut out = LocaleSnapshot::default();
        // SAFETY: `&mut out` lives for the entire synchronous C callback invocation.
        unsafe {
            nv_system_env_win_rs_get_locale(
                raw_tag_locale_cb,
                (&mut out as *mut LocaleSnapshot).cast(),
            );
        }
        Ok(out)
    }
}

#[cfg(all(target_os = "linux", nv_linux_gio))]
mod platform {
    use std::ffi::c_void;

    use nativeview_host_services::ServiceError;

    use crate::{LocaleSnapshot, ThemeSnapshot};

    use super::{raw_tag_locale_cb, theme_from_core, CoreRawTheme};

    type LinuxLocaleCb = unsafe extern "C" fn(
        ctx: *mut c_void,
        raw_tag: *const u8,
        raw_len: usize,
        tz: *const u8,
        tz_len: usize,
        uses_24h: u8,
    );

    unsafe extern "C" {
        fn nv_system_env_linux_rs_get_theme(scale_factor: f64, out_theme: *mut CoreRawTheme);
        fn nv_system_env_linux_rs_get_locale(cb: LinuxLocaleCb, ctx: *mut c_void);
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let mut raw = CoreRawTheme::default();
        // SAFETY: `&mut raw` is a valid out-pointer matching `NvSystemEnvLinuxTheme`.
        unsafe { nv_system_env_linux_rs_get_theme(1.0, &mut raw) };
        Ok(theme_from_core(raw))
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut out = LocaleSnapshot::default();
        // SAFETY: `&mut out` lives for the entire synchronous C callback invocation.
        unsafe {
            nv_system_env_linux_rs_get_locale(
                raw_tag_locale_cb,
                (&mut out as *mut LocaleSnapshot).cast(),
            );
        }
        Ok(out)
    }
}

#[cfg(all(
    not(any(target_os = "macos", target_os = "ios", target_os = "windows")),
    not(target_arch = "wasm32"),
    not(all(target_os = "linux", nv_linux_gio))
))]
mod platform {
    use nativeview_host_services::ServiceError;

    use crate::{ColorScheme, ContrastLevel, LocaleSnapshot, ThemeSnapshot};

    use super::{parse_linux_text_scale, parse_locale_tag, parse_positive_scale_env};

    fn read_gtk_settings_ini() -> Option<String> {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
            && let Ok(contents) = std::fs::read_to_string(format!("{xdg}/gtk-3.0/settings.ini"))
        {
            return Some(contents);
        }
        let home = std::env::var("HOME").ok()?;
        if home.is_empty() {
            return None;
        }
        std::fs::read_to_string(format!("{home}/.config/gtk-3.0/settings.ini")).ok()
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let env_scheme = std::env::var("NV_COLOR_SCHEME").ok().and_then(|v| {
            if v.eq_ignore_ascii_case("dark") {
                Some(ColorScheme::Dark)
            } else if v.eq_ignore_ascii_case("light") {
                Some(ColorScheme::Light)
            } else {
                None
            }
        });
        let dark_hint = std::env::var("GTK_THEME").ok().is_some_and(|v| {
            v.as_bytes()
                .windows(4)
                .any(|w| w.eq_ignore_ascii_case(b"dark"))
        });
        let env_nv = std::env::var("NV_TEXT_SCALE").ok();
        let env_gtk = std::env::var("GTK_TEXT_SCALE").ok();
        let font_scale_x1000 = parse_positive_scale_env(env_nv.as_deref())
            .or_else(|| parse_positive_scale_env(env_gtk.as_deref()))
            .unwrap_or_else(|| {
                let settings_ini = read_gtk_settings_ini();
                parse_linux_text_scale(None, None, settings_ini.as_deref())
            });
        Ok(ThemeSnapshot {
            color_scheme: Some(env_scheme.unwrap_or(if dark_hint {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            })),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x3584_E4FF,
            font_scale_x1000,
            scale_factor_x100: 100,
        })
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let raw = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_else(|_| "en_US.UTF-8".into());
        let tz = std::env::var("TZ").ok().filter(|s| !s.is_empty());
        Ok(parse_locale_tag(&raw, tz, true))
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use nativeview_host_services::ServiceError;

    use crate::{LocaleSnapshot, ThemeSnapshot};

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        Ok(ThemeSnapshot::default())
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        Ok(LocaleSnapshot::default())
    }
}
