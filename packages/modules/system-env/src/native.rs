//! Zero-dependency native OS system theme & locale backends (macOS AppKit/Foundation,
//! Windows Registry/Win32, Unix/GTK/POSIX, WASM fallback) + pure POSIX/BCP-47 parser.

use nve_host_services::ServiceError;

use crate::{
    clamp_font_scale_x1000, LocaleSnapshot, SystemEnvBackend, TextDirection, ThemeSnapshot,
    FONT_SCALE_DEFAULT_X1000,
};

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

/// Native OS [`SystemEnvBackend`] (macOS AppKit/Foundation, Windows Registry/Win32, Unix/GTK).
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

#[cfg(target_os = "macos")]
mod platform {
    use nve_host_services::apple_objc::{
        cls, msg_f64_0, msg_id0, msg_id1, msg_id2, nsstring_from_str, nsstring_to_string,
        objc_msgSend, sel, with_autorelease_pool, Id, Sel,
    };
    use nve_host_services::ServiceError;

    use crate::{
        clamp_font_scale_x1000, ColorScheme, ContrastLevel, LocaleSnapshot, ThemeSnapshot,
        FONT_SCALE_DEFAULT_X1000,
    };

    use super::parse_locale_tag;

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        static NSApp: Id;
        static NSFontTextStyleBody: Id;
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        // SAFETY: Runs inside an active autorelease pool using static NUL-terminated AppKit/Foundation selectors.
        with_autorelease_pool(|| unsafe {
            let mut color_scheme = ColorScheme::Light;
            let app = NSApp;
            if !app.is_null() {
                let appearance = msg_id0(app, sel(b"effectiveAppearance\0"));
                if !appearance.is_null() {
                    let name_obj = msg_id0(appearance, sel(b"name\0"));
                    if let Some(name) = nsstring_to_string(name_obj) {
                        color_scheme = if name.contains("Dark") {
                            ColorScheme::Dark
                        } else {
                            ColorScheme::Light
                        };
                    }
                }
            } else {
                let ud_cls = cls(b"NSUserDefaults\0");
                if !ud_cls.is_null() {
                    let defaults = msg_id0(ud_cls, sel(b"standardUserDefaults\0"));
                    if !defaults.is_null() {
                        let key = nsstring_from_str("AppleInterfaceStyle");
                        let val = msg_id1(defaults, sel(b"stringForKey:\0"), key);
                        if let Some(style) = nsstring_to_string(val)
                            && style.eq_ignore_ascii_case("Dark")
                        {
                            color_scheme = ColorScheme::Dark;
                        }
                    }
                }
            }

            let mut contrast = ContrastLevel::Standard;
            let mut reduced_motion = false;
            let mut reduced_transparency = false;
            let ws_cls = cls(b"NSWorkspace\0");
            if !ws_cls.is_null() {
                let ws = msg_id0(ws_cls, sel(b"sharedWorkspace\0"));
                if !ws.is_null() {
                    let bool0: unsafe extern "C" fn(Id, Sel) -> i8 =
                        std::mem::transmute(objc_msgSend as *const ());
                    let resp_sel = sel(b"respondsToSelector:\0");
                    let resp_fn: unsafe extern "C" fn(Id, Sel, Sel) -> i8 =
                        std::mem::transmute(objc_msgSend as *const ());

                    let sel_contrast = sel(b"accessibilityDisplayShouldIncreaseContrast\0");
                    if resp_fn(ws, resp_sel, sel_contrast) != 0 && bool0(ws, sel_contrast) != 0 {
                        contrast = ContrastLevel::High;
                    }
                    let sel_motion = sel(b"accessibilityDisplayShouldReduceMotion\0");
                    if resp_fn(ws, resp_sel, sel_motion) != 0 && bool0(ws, sel_motion) != 0 {
                        reduced_motion = true;
                    }
                    let sel_trans = sel(b"accessibilityDisplayShouldReduceTransparency\0");
                    if resp_fn(ws, resp_sel, sel_trans) != 0 && bool0(ws, sel_trans) != 0 {
                        reduced_transparency = true;
                    }
                }
            }

            let mut font_scale_x1000 = FONT_SCALE_DEFAULT_X1000;
            let font_cls = cls(b"NSFont\0");
            if !font_cls.is_null() {
                let resp_sel = sel(b"respondsToSelector:\0");
                let resp_fn: unsafe extern "C" fn(Id, Sel, Sel) -> i8 =
                    std::mem::transmute(objc_msgSend as *const ());
                let pref_sel = sel(b"preferredFontForTextStyle:options:\0");
                let dict_cls = cls(b"NSDictionary\0");
                // Note: AppKit's `preferredFontForTextStyle:NSFontTextStyleBody` returns 13.0pt by default
                // on macOS (it does not currently reflect Accessibility -> Display -> Text Size).
                if resp_fn(font_cls, resp_sel, pref_sel) != 0 && !dict_cls.is_null() {
                    let style = NSFontTextStyleBody;
                    let empty_opts = msg_id0(dict_cls, sel(b"dictionary\0"));
                    if !style.is_null() && !empty_opts.is_null() {
                        let body_font = msg_id2(font_cls, pref_sel, style, empty_opts);
                        if !body_font.is_null() {
                            let pt = msg_f64_0(body_font, sel(b"pointSize\0"));
                            if pt.is_finite() && pt > 0.0 {
                                font_scale_x1000 = clamp_font_scale_x1000(pt / 13.0);
                            }
                        }
                    }
                }
            }

            Ok(ThemeSnapshot {
                color_scheme: Some(color_scheme),
                contrast,
                reduced_motion,
                reduced_transparency,
                accent_rgba: 0x007A_FFFF,
                font_scale_x1000,
                scale_factor_x100: 200,
            })
        })
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        // SAFETY: Runs inside an active autorelease pool using static NUL-terminated Foundation selectors.
        with_autorelease_pool(|| unsafe {
            let mut raw_tag = String::new();
            let locale_cls = cls(b"NSLocale\0");
            if !locale_cls.is_null() {
                let langs = msg_id0(locale_cls, sel(b"preferredLanguages\0"));
                if !langs.is_null() {
                    let first = msg_id0(langs, sel(b"firstObject\0"));
                    if let Some(tag) = nsstring_to_string(first) {
                        raw_tag = tag;
                    }
                }
            }
            if raw_tag.is_empty() {
                raw_tag = std::env::var("LC_ALL")
                    .or_else(|_| std::env::var("LANG"))
                    .unwrap_or_else(|_| "en-US".into());
            }

            let mut timezone = None;
            let tz_cls = cls(b"NSTimeZone\0");
            if !tz_cls.is_null() {
                let local_tz = msg_id0(tz_cls, sel(b"localTimeZone\0"));
                if !local_tz.is_null() {
                    let tz_name = msg_id0(local_tz, sel(b"name\0"));
                    timezone = nsstring_to_string(tz_name);
                }
            }

            Ok(parse_locale_tag(&raw_tag, timezone, false))
        })
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::ffi::c_void;

    use nve_host_services::win32_str::to_wide_nul;
    use nve_host_services::ServiceError;

    use crate::{
        clamp_font_scale_x1000, ColorScheme, ContrastLevel, LocaleSnapshot, ThemeSnapshot,
        FONT_SCALE_DEFAULT_X1000,
    };

    use super::parse_locale_tag;

    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            hkey: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            out_type: *mut u32,
            out_data: *mut c_void,
            out_cb: *mut u32,
        ) -> i32;
    }

    pub fn get_theme() -> Result<ThemeSnapshot, ServiceError> {
        let subkey = to_wide_nul("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let val_name = to_wide_nul("AppsUseLightTheme");
        let mut light_val: u32 = 1;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        // SAFETY: `subkey` and `val_name` are NUL-terminated UTF-16 and `light_val`/`size` are valid out-pointers.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                val_name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut light_val as *mut u32).cast(),
                &mut size,
            )
        };
        let color_scheme = if status == 0 && light_val == 0 {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };

        let a11y_subkey = to_wide_nul("Software\\Microsoft\\Accessibility");
        let scale_val_name = to_wide_nul("TextScaleFactor");
        let mut text_scale_pct: u32 = 100;
        let mut scale_size: u32 = std::mem::size_of::<u32>() as u32;
        // SAFETY: `a11y_subkey` and `scale_val_name` are NUL-terminated UTF-16 and out-pointers are valid.
        let scale_status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                a11y_subkey.as_ptr(),
                scale_val_name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut text_scale_pct as *mut u32).cast(),
                &mut scale_size,
            )
        };
        let font_scale_x1000 = if scale_status == 0 && text_scale_pct > 0 {
            clamp_font_scale_x1000(f64::from(text_scale_pct) / 100.0)
        } else {
            FONT_SCALE_DEFAULT_X1000
        };

        Ok(ThemeSnapshot {
            color_scheme: Some(color_scheme),
            contrast: ContrastLevel::Standard,
            reduced_motion: false,
            reduced_transparency: false,
            accent_rgba: 0x0078_D4FF,
            font_scale_x1000,
            scale_factor_x100: 100,
        })
    }

    pub fn get_locale() -> Result<LocaleSnapshot, ServiceError> {
        let mut buf = [0u16; 85];
        // SAFETY: `buf` has capacity `buf.len()` UTF-16 code units (>= LOCALE_NAME_MAX_LENGTH).
        let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        let raw = if len > 1 {
            String::from_utf16_lossy(&buf[..(len as usize - 1)])
        } else {
            "en-US".to_owned()
        };
        Ok(parse_locale_tag(&raw, None, false))
    }
}

#[cfg(all(
    not(any(target_os = "macos", target_os = "windows")),
    not(target_arch = "wasm32")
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
