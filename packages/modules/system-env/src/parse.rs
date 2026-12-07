//! Pure-Rust POSIX/BCP-47 locale and Linux desktop text-scale parsers shared across `spec`,
//! `native`, and `wasm32` (`nativeview-system-env-web`).

use crate::{clamp_font_scale_x1000, LocaleSnapshot, TextDirection, FONT_SCALE_DEFAULT_X1000};

pub(crate) fn parse_positive_scale_env(raw: Option<&str>) -> Option<u16> {
    let trimmed = raw?.trim();
    let val = trimmed.parse::<f64>().ok()?;
    (val.is_finite() && val > 0.0).then(|| clamp_font_scale_x1000(val))
}

/// Parses Linux desktop text scaling with zero subprocess spawning.
///
/// Priority order:
/// 1. `NV_TEXT_SCALE` environment override (float multiplier, e.g. `"1.5"`).
/// 2. `GTK_TEXT_SCALE` environment hint (float multiplier, e.g. `"1.25"`).
/// 3. `gtk-xft-dpi` inside `[Settings]` of GTK 3 `settings.ini` (`dpi / (1024 * 96)`, where `98304` = `1.0×`).
/// 4. Default `1000` (`1.0×`).
///
/// # Examples
///
/// ```rust
/// use nativeview_system_env::parse_linux_text_scale;
///
/// assert_eq!(parse_linux_text_scale(Some("1.25"), None, None), 1250);
/// assert_eq!(parse_linux_text_scale(None, None, Some("[Settings]\ngtk-xft-dpi=147456\n")), 1500);
/// ```
pub fn parse_linux_text_scale(
    env_nv: Option<&str>,
    env_gtk: Option<&str>,
    settings_ini: Option<&str>,
) -> u16 {
    if let Some(scale) =
        parse_positive_scale_env(env_nv).or_else(|| parse_positive_scale_env(env_gtk))
    {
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
                in_settings = line[1..line.len() - 1]
                    .trim()
                    .eq_ignore_ascii_case("Settings");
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
///
/// # Examples
///
/// ```rust
/// use nativeview_system_env::{parse_locale_tag, TextDirection};
///
/// let en = parse_locale_tag("en_US.UTF-8", Some("UTC".into()), false);
/// assert_eq!(en.tag, "en-US");
/// assert_eq!(en.text_direction, TextDirection::Ltr);
/// ```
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
