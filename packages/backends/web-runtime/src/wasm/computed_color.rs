//! Reads the browser's serialized computed color back into an [`Rgba`].
//!
//! `getComputedStyle` serializes an sRGB color as `rgb(R, G, B)` or `rgba(R, G, B, A)` (CSSOM
//! "serialize a CSS component value"); other color spaces come back as `color(...)`, `oklch(...)`,
//! and so on and have no exact 8-bit sRGB value, so they yield `None`. This reads browser output,
//! not author CSS, so it needs none of the authoring parser in `nativeview-style-syntax`.

use nativeview_store::Rgba;

/// Parses a computed `rgb()` / `rgba()` serialization (comma or space separated, optional
/// `/ alpha`, alpha as a number or percentage) into a rounded, clamped [`Rgba`].
#[must_use]
pub fn parse_computed_srgb(value: &str) -> Option<Rgba> {
    let value = value.trim();
    let open = value.find('(')?;
    let name = &value[..open];
    if !name.eq_ignore_ascii_case("rgb") && !name.eq_ignore_ascii_case("rgba") {
        return None;
    }
    let inner = value[open + 1..].strip_suffix(')')?;
    let (channels, slash_alpha) = match inner.split_once('/') {
        Some((channels, alpha)) => (channels, Some(alpha)),
        None => (inner, None),
    };
    let mut parts = channels
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|part| !part.is_empty());
    let mut channel = || parts.next().and_then(|raw| raw.parse::<f32>().ok());
    let (r, g, b) = (channel()?, channel()?, channel()?);
    let comma_alpha = parts.next();
    if parts.next().is_some() || (comma_alpha.is_some() && slash_alpha.is_some()) {
        return None;
    }
    let alpha = match slash_alpha.or(comma_alpha) {
        Some(raw) => parse_alpha(raw.trim())?,
        None => 1.0,
    };
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    Some(Rgba::new(byte(r), byte(g), byte(b), byte(alpha * 255.0)))
}

fn parse_alpha(raw: &str) -> Option<f32> {
    let alpha = match raw.strip_suffix('%') {
        Some(pct) => pct.parse::<f32>().ok()? / 100.0,
        None => raw.parse::<f32>().ok()?,
    };
    alpha.is_finite().then(|| alpha.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cssom_serializations() {
        assert_eq!(parse_computed_srgb("rgb(255, 0, 128)"), Some(Rgba::new(255, 0, 128, 255)));
        assert_eq!(parse_computed_srgb("rgba(0, 0, 0, 0)"), Some(Rgba::new(0, 0, 0, 0)));
        assert_eq!(parse_computed_srgb(" rgba(10, 20, 30, 0.5) "), Some(Rgba::new(10, 20, 30, 128)));
        assert_eq!(parse_computed_srgb("rgb(10 20 30 / 25%)"), Some(Rgba::new(10, 20, 30, 64)));
        assert_eq!(parse_computed_srgb("RGB(1.4, 2.6, 300)"), Some(Rgba::new(1, 3, 255, 255)));
        assert_eq!(parse_computed_srgb("rgba(1, 2, 3, 7)"), Some(Rgba::new(1, 2, 3, 255)));
    }

    #[test]
    fn rejects_other_color_spaces_and_malformed_values() {
        for value in [
            "",
            "transparent",
            "#ff0000",
            "color(srgb 1 0 0)",
            "oklch(0.6 0.2 30)",
            "rgb(1, 2)",
            "rgb(1, 2, 3, 0.5, 9)",
            "rgb(1, 2, 3, 0.5 / 1)",
            "rgb(1, 2, x)",
            "rgb(1, 2, 3",
            "rgba(1, 2, 3, NaN)",
            "hsl(0, 100%, 50%)",
        ] {
            assert_eq!(parse_computed_srgb(value), None, "{value}");
        }
    }
}
