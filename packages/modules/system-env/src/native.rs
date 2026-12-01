//! Native OS system theme & locale backends backed by the canonical per-OS C/ObjC cores
//! (`NveSystemEnvAppleCore`, `nve_system_env_win_core`, `nve_system_env_linux_core`) plus
//! pure POSIX/BCP-47 and Linux text-scale parsers.

use nve_host_services::ServiceError;

use crate::{
    clamp_font_scale_x1000, LocaleSnapshot, SystemEnvBackend, TextDirection, ThemeSnapshot,
    FONT_SCALE_DEFAULT_X1000,
};

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nve_linux_gio)
))]
use crate::{ColorScheme, ContrastLevel};

fn parse_positive_scale_env(raw: Option<&str>) -> Option<u16> {
    let trimmed = raw?.trim();
    let val = trimmed.parse::<f64>().ok()?;
    (val.is_finite() && val > 0.0).then(|| clamp_font_scale_x1000(val))
}

/// Parses Linux desktop text scaling with zero subprocess spawning.
///
/// Priority order:
/// 1. `NVE_TEXT_SCALE` environment override (float multiplier, e.g. `"1.5"`).
/// 2. `GTK_TEXT_SCALE` environment hint (float multiplier, e.g. `"1.25"`).
/// 3. `gtk-xft-dpi` inside `[Settings]` of GTK 3 `settings.ini` (`dpi / (1024 * 96)`, where `98304` = `1.0×`).
/// 4. Default `1000` (`1.0×`).
pub fn parse_linux_text_scale(
    env_nve: Option<&str>,
    env_gtk: Option<&str>,
    settings_ini: Option<&str>,
) -> u16 {
    if let Some(scale) = parse_positive_scale_env(env_nve).or_else(|| parse_positive_scale_env(env_gtk)) {
        return scale;
    }
    if let Some(ini) = settings_ini {
        let mut in_settings = false;
        for raw_line in ini.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_settings = line[1..line.len() - 1].trim().eq_ignore_ascii_case("Settings");
                continue;
            }
            if !in_settings {
                continue;
            }
            if let Some((key, raw_val)) = line.split_once('=')
                && key.trim().eq_ignore_ascii_case("gtk-xft-dpi")
            {
                let val_str = raw_val.split(['#', ';']).next().unwrap_or(raw_val).trim();
                if let Ok(xft_dpi) = val_str.parse::<f64>()
                    && xft_dpi.is_finite()
                    && xft_dpi > 0.0
                {
                    return clamp_font_scale_x1000(xft_dpi / (1024.0 * 96.0));
                }
            }
        }
    }
    FONT_SCALE_DEFAULT_X1000
}

/// Parses a POSIX (`en_US.UTF-8`, `ar_EG@euro`) or BCP-47 (`en-US`, `he-IL`) locale string
/// into a normalized [`LocaleSnapshot`].
pub fn parse_locale_tag(
    raw: &str,
    timezone: Option<String>,
    uses_24h_clock: bool,
) -> LocaleSnapshot {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("C")
        || trimmed.eq_ignore_ascii_case("POSIX")
    {
        return LocaleSnapshot {
            timezone: timezone.unwrap_or_else(|| "UTC".to_owned()),
            uses_24h_clock,
            ..LocaleSnapshot::default()
        };
    }

    let core = trimmed
        .split(['.', '@'])
        .next()
        .unwrap_or(trimmed)
        .replace('_', "-");
    let parts: Vec<&str> = core.split('-').filter(|p| !p.is_empty()).collect();
    #[expect(
        clippy::disallowed_methods,
        reason = "OS locale snapshot owns canonical lowercase language tag"
    )]
    let language = parts
        .first()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "en".to_owned());

    let region = parts
        .iter()
        .skip(1)
        .find(|p| {
            (p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
                || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_default();

    let tag = if region.is_empty() {
        language.clone()
    } else {
        format!("{language}-{region}")
    };

    let text_direction = if matches!(
        language.as_str(),
        "ar" | "he" | "iw" | "fa" | "ur" | "ps" | "yi" | "dv"
    ) {
        TextDirection::Rtl
    } else {
        TextDirection::Ltr
    };

    LocaleSnapshot {
        tag,
        language,
        region,
        text_direction,
        uses_24h_clock,
        timezone: timezone.unwrap_or_else(|| "UTC".to_owned()),
    }
}

/// Native OS [`SystemEnvBackend`] backed by canonical Apple, Win32, and Linux C/ObjC cores.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeSystemEnv;

impl NativeSystemEnv {
    pub const fn new() -> Self {
        Self
    }
}

impl SystemEnvBackend for NativeSystemEnv {
    fn get_theme(&self) -> Result<ThemeSnapshot, ServiceError> {
        platform::get_theme()
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, ServiceError> {
        platform::get_locale()
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    all(target_os = "linux", nve_linux_gio)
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
    all(target_os = "linux", nve_linux_gio)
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

#[cfg(any(target_os = "windows", all(target_os = "linux", nve_linux_gio)))]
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

    use nve_host_services::ServiceError;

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
        fn nve_system_env_apple_rs_get_theme(out_theme: *mut CoreRawTheme);
        fn nve_system_env_apple_rs_get_locale(cb: AppleLocaleCb, ctx: *mut c_void);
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
        // SAFETY: `&mut raw` is a valid aligned `CoreRawTheme` out-pointer matching `NveSystemEnvAppleTheme`.
        unsafe { nve_system_env_apple_rs_get_theme(&mut raw) };
        Ok(theme_from_core(raw))
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut out = LocaleSnapshot::default();
        // SAFETY: `&mut out` lives for the entire synchronous C callback invocation.
        unsafe {
            nve_system_env_apple_rs_get_locale(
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

    use nve_host_services::ServiceError;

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
        fn nve_system_env_win_rs_get_theme(
            owner_hwnd: *mut c_void,
            fallback_dpi: u32,
            out_theme: *mut CoreRawTheme,
        );
        fn nve_system_env_win_rs_get_locale(cb: WinLocaleCb, ctx: *mut c_void);
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let mut raw = CoreRawTheme::default();
        // SAFETY: `&mut raw` is a valid out-pointer matching `NveSystemEnvWinTheme`.
        unsafe { nve_system_env_win_rs_get_theme(std::ptr::null_mut(), 96, &mut raw) };
        Ok(theme_from_core(raw))
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut out = LocaleSnapshot::default();
        // SAFETY: `&mut out` lives for the entire synchronous C callback invocation.
        unsafe {
            nve_system_env_win_rs_get_locale(
                raw_tag_locale_cb,
                (&mut out as *mut LocaleSnapshot).cast(),
            );
        }
        Ok(out)
    }
}

#[cfg(all(target_os = "linux", nve_linux_gio))]
mod platform {
    use std::ffi::c_void;

    use nve_host_services::ServiceError;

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
        fn nve_system_env_linux_rs_get_theme(scale_factor: f64, out_theme: *mut CoreRawTheme);
        fn nve_system_env_linux_rs_get_locale(cb: LinuxLocaleCb, ctx: *mut c_void);
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let mut raw = CoreRawTheme::default();
        // SAFETY: `&mut raw` is a valid out-pointer matching `NveSystemEnvLinuxTheme`.
        unsafe { nve_system_env_linux_rs_get_theme(1.0, &mut raw) };
        Ok(theme_from_core(raw))
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut out = LocaleSnapshot::default();
        // SAFETY: `&mut out` lives for the entire synchronous C callback invocation.
        unsafe {
            nve_system_env_linux_rs_get_locale(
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
    not(all(target_os = "linux", nve_linux_gio))
))]
mod platform {
    use nve_host_services::ServiceError;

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
        let dark_hint = std::env::var("GTK_THEME").ok().is_some_and(|v| {
            v.as_bytes()
                .windows(4)
                .any(|w| w.eq_ignore_ascii_case(b"dark"))
        });
        let env_nve = std::env::var("NVE_TEXT_SCALE").ok();
        let env_gtk = std::env::var("GTK_TEXT_SCALE").ok();
        let font_scale_x1000 = parse_positive_scale_env(env_nve.as_deref())
            .or_else(|| parse_positive_scale_env(env_gtk.as_deref()))
            .unwrap_or_else(|| {
                let settings_ini = read_gtk_settings_ini();
                parse_linux_text_scale(None, None, settings_ini.as_deref())
            });
        Ok(ThemeSnapshot {
            color_scheme: Some(if dark_hint {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            }),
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
    use nve_host_services::ServiceError;

    use crate::{LocaleSnapshot, ThemeSnapshot};

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        Ok(ThemeSnapshot::default())
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        Ok(LocaleSnapshot::default())
    }
}
