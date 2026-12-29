//! HTML `sizes` media-condition and CSS length evaluation.

use crate::policy::MAX_IMAGE_SIZES_BYTES;

/// Evaluates an HTML `sizes` attribute string into a CSS pixel slot width.
#[must_use]
pub fn evaluate_sizes(sizes: &str, viewport_width_px: f32, root_font_px: f32) -> f32 {
    let vp = if viewport_width_px.is_finite() && viewport_width_px > 0.0 {
        viewport_width_px
    } else {
        1024.0
    };
    let rem = if root_font_px.is_finite() && root_font_px > 0.0 { root_font_px } else { 16.0 };
    let trimmed = sizes.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_IMAGE_SIZES_BYTES {
        return vp;
    }
    for entry in trimmed.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if entry.starts_with('(') {
            let Some(close) = entry.find(')') else { continue };
            if eval_media_width_cond(&entry[1..close], vp, rem)
                && let Some(px) = eval_css_length(entry[close + 1..].trim(), vp, rem)
            {
                return px;
            }
        } else if let Some(px) = eval_css_length(entry, vp, rem) {
            return px;
        }
    }
    vp
}

fn eval_media_width_cond(cond: &str, vp: f32, rem: f32) -> bool {
    let c = cond.trim();
    if let Some((prop, val)) = c.split_once(':') {
        let Some(bound) = eval_css_length(val.trim(), vp, rem) else { return false };
        let p = prop.trim();
        (p.eq_ignore_ascii_case("max-width") && vp <= bound)
            || (p.eq_ignore_ascii_case("min-width") && vp >= bound)
    } else if let Some((lhs, rhs)) = c.split_once("<=") {
        lhs.trim().eq_ignore_ascii_case("width")
            && eval_css_length(rhs.trim(), vp, rem).is_some_and(|b| vp <= b)
    } else if let Some((lhs, rhs)) = c.split_once(">=") {
        lhs.trim().eq_ignore_ascii_case("width")
            && eval_css_length(rhs.trim(), vp, rem).is_some_and(|b| vp >= b)
    } else {
        false
    }
}

fn eval_css_length(raw: &str, vp: f32, rem: f32) -> Option<f32> {
    let s = raw.trim();
    if let Some(inner) = s.strip_prefix("calc(").and_then(|r| r.strip_suffix(')')) {
        if let Some((a, b)) = inner.split_once(" - ") {
            return Some((eval_css_length(a, vp, rem)? - eval_css_length(b, vp, rem)?).max(0.0));
        }
        if let Some((a, b)) = inner.split_once(" + ") {
            return Some((eval_css_length(a, vp, rem)? + eval_css_length(b, vp, rem)?).max(0.0));
        }
        return eval_css_length(inner, vp, rem);
    }
    let val = if let Some(n) = s.strip_suffix("px") {
        n.trim().parse::<f32>().ok()?
    } else if let Some(n) = s.strip_suffix("vw") {
        n.trim().parse::<f32>().ok()? * vp / 100.0
    } else if let Some(n) = s.strip_suffix("rem") {
        n.trim().parse::<f32>().ok()? * rem
    } else if let Some(n) = s.strip_suffix("em") {
        n.trim().parse::<f32>().ok()? * rem
    } else if s == "0" {
        0.0
    } else {
        return None;
    };
    (val.is_finite() && val >= 0.0).then_some(val)
}
