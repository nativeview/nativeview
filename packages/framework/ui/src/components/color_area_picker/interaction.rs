//! ARIA `aria-valuetext` formatters, pointer normalization, and RTL-aware keyboard transitions
//! for [`crate::ColorAreaPicker`].

use super::model::{ColorAreaControl, ColorAreaKeyOutcome, ColorHsva, format_hex_string};

/// Human-readable hue family name for screen-reader `aria-valuetext`.
#[must_use]
pub fn hue_name(hue_deg: f32) -> &'static str {
    let h = if hue_deg.is_finite() {
        hue_deg.rem_euclid(360.0)
    } else {
        0.0
    };
    if h < 15.0 || h >= 345.0 {
        "Red"
    } else if h < 45.0 {
        "Orange"
    } else if h < 70.0 {
        "Yellow"
    } else if h < 160.0 {
        "Green"
    } else if h < 200.0 {
        "Cyan"
    } else if h < 255.0 {
        "Blue"
    } else if h < 290.0 {
        "Purple"
    } else {
        "Magenta"
    }
}

/// Formats accessible `aria-valuetext` for the 2D Saturation-Brightness surface.
#[must_use]
pub fn format_surface_valuetext(hsva: ColorHsva, supports_alpha: bool) -> String {
    let s_pct = (hsva.s * 100.0).round().clamp(0.0, 100.0) as u8;
    let v_pct = (hsva.v * 100.0).round().clamp(0.0, 100.0) as u8;
    let h_deg = hsva.h.clamp(0.0, 360.0).round() as u16;
    let hex = format_hex_string(hsva.to_rgba(), supports_alpha);
    if supports_alpha {
        let a_pct = (hsva.a * 100.0).round().clamp(0.0, 100.0) as u8;
        format!("Saturation {s_pct}%, Brightness {v_pct}%, Hue {h_deg}°, Opacity {a_pct}%, {hex}")
    } else {
        format!("Saturation {s_pct}%, Brightness {v_pct}%, Hue {h_deg}°, {hex}")
    }
}

/// Formats accessible `aria-valuetext` for the Hue slider (`0°..=360°`, consistent at endpoints).
#[must_use]
pub fn format_hue_valuetext(hue_deg: f32) -> String {
    let h = if hue_deg.is_finite() {
        hue_deg.clamp(0.0, 360.0).round() as u16
    } else {
        0
    };
    format!("Hue {h}° ({})", hue_name(f32::from(h)))
}

/// Formats accessible `aria-valuetext` for the Alpha / opacity slider.
#[must_use]
pub fn format_alpha_valuetext(alpha: f32) -> String {
    let pct = (if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    } * 100.0)
        .round() as u8;
    format!("Opacity {pct}%")
}

/// Applies pointer normalized coordinates `(norm_x, norm_y)` (`0..=1`) on the 2D SV surface.
#[inline]
#[must_use]
pub fn hsva_from_surface_norm(
    current: ColorHsva,
    norm_x: f32,
    norm_y: f32,
    is_rtl: bool,
) -> ColorHsva {
    let nx = if norm_x.is_finite() {
        norm_x.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ny = if norm_y.is_finite() {
        norm_y.clamp(0.0, 1.0)
    } else {
        0.0
    };
    ColorHsva::new(
        current.h,
        if is_rtl { 1.0 - nx } else { nx },
        1.0 - ny,
        current.a,
    )
}

/// Applies pointer normalized `norm_x` (`0..=1`) on the 1D Hue slider (`0.0°..=360.0°`).
#[inline]
#[must_use]
pub fn hsva_from_hue_norm(current: ColorHsva, norm_x: f32, is_rtl: bool) -> ColorHsva {
    let nx = if norm_x.is_finite() {
        norm_x.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let frac = if is_rtl { 1.0 - nx } else { nx };
    ColorHsva::new(
        (frac * 360.0).clamp(0.0, 360.0),
        current.s,
        current.v,
        current.a,
    )
}

/// Applies pointer normalized `norm_x` (`0..=1`) on the 1D Alpha slider.
#[inline]
#[must_use]
pub fn hsva_from_alpha_norm(current: ColorHsva, norm_x: f32, is_rtl: bool) -> ColorHsva {
    let nx = if norm_x.is_finite() {
        norm_x.clamp(0.0, 1.0)
    } else {
        1.0
    };
    ColorHsva::new(
        current.h,
        current.s,
        current.v,
        if is_rtl { 1.0 - nx } else { nx },
    )
}

/// Pure keyboard step handler for the 2D SV surface, Hue slider, and Alpha slider.
#[must_use]
pub fn apply_color_area_key(
    control: ColorAreaControl,
    current: ColorHsva,
    key: &str,
    shift: bool,
    is_rtl: bool,
) -> ColorAreaKeyOutcome {
    let dir = if is_rtl { -1.0f32 } else { 1.0f32 };
    let mut next = current;
    let handled = match control {
        ColorAreaControl::Surface => {
            let step = if shift { 0.10 } else { 0.01 };
            match key {
                "ArrowRight" => {
                    next.s = (next.s + step * dir).clamp(0.0, 1.0);
                    true
                }
                "ArrowLeft" => {
                    next.s = (next.s - step * dir).clamp(0.0, 1.0);
                    true
                }
                "ArrowUp" => {
                    next.v = (next.v + step).clamp(0.0, 1.0);
                    true
                }
                "ArrowDown" => {
                    next.v = (next.v - step).clamp(0.0, 1.0);
                    true
                }
                "PageUp" => {
                    next.v = (next.v + 0.10).clamp(0.0, 1.0);
                    true
                }
                "PageDown" => {
                    next.v = (next.v - 0.10).clamp(0.0, 1.0);
                    true
                }
                // `Home` / `End` jump to the min / max value in every direction (ARIA slider
                // semantics, matching Hue and Alpha); only arrows follow the mirrored layout.
                "Home" => {
                    if shift {
                        next.v = 0.0;
                    } else {
                        next.s = 0.0;
                    }
                    true
                }
                "End" => {
                    if shift {
                        next.v = 1.0;
                    } else {
                        next.s = 1.0;
                    }
                    true
                }
                _ => false,
            }
        }
        ColorAreaControl::Hue => {
            let step = if shift { 10.0 } else { 1.0 };
            match key {
                "ArrowRight" => {
                    next.h = (next.h + step * dir).clamp(0.0, 360.0);
                    true
                }
                "ArrowLeft" => {
                    next.h = (next.h - step * dir).clamp(0.0, 360.0);
                    true
                }
                "ArrowUp" => {
                    next.h = (next.h + step).clamp(0.0, 360.0);
                    true
                }
                "ArrowDown" => {
                    next.h = (next.h - step).clamp(0.0, 360.0);
                    true
                }
                "PageUp" => {
                    next.h = (next.h + 15.0).clamp(0.0, 360.0);
                    true
                }
                "PageDown" => {
                    next.h = (next.h - 15.0).clamp(0.0, 360.0);
                    true
                }
                "Home" => {
                    next.h = 0.0;
                    true
                }
                "End" => {
                    next.h = 360.0;
                    true
                }
                _ => false,
            }
        }
        ColorAreaControl::Alpha => {
            let step = if shift { 0.10 } else { 0.01 };
            match key {
                "ArrowRight" => {
                    next.a = (next.a + step * dir).clamp(0.0, 1.0);
                    true
                }
                "ArrowLeft" => {
                    next.a = (next.a - step * dir).clamp(0.0, 1.0);
                    true
                }
                "ArrowUp" => {
                    next.a = (next.a + step).clamp(0.0, 1.0);
                    true
                }
                "ArrowDown" => {
                    next.a = (next.a - step).clamp(0.0, 1.0);
                    true
                }
                "PageUp" => {
                    next.a = (next.a + 0.10).clamp(0.0, 1.0);
                    true
                }
                "PageDown" => {
                    next.a = (next.a - 0.10).clamp(0.0, 1.0);
                    true
                }
                "Home" => {
                    next.a = 0.0;
                    true
                }
                "End" => {
                    next.a = 1.0;
                    true
                }
                _ => false,
            }
        }
    };
    let changed = handled
        && ((next.h - current.h).abs() > 1e-5
            || (next.s - current.s).abs() > 1e-5
            || (next.v - current.v).abs() > 1e-5
            || (next.a - current.a).abs() > 1e-5);
    ColorAreaKeyOutcome {
        hsva: next,
        handled,
        changed,
    }
}
