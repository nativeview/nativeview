//! Design-token matcher and 1-click live token presets backed by [`nativeview_ui::Theme`].
//!
//! Recognizes semantic color, spacing, radius, and typography tokens in live `WireFieldSnapshot`
//! values and offers instant token swatch editing sent directly back over `nv debug` via
//! `SetFieldOverride`.

use nativeview_abi::ColorRgba;
use nativeview_engine::devtools::WireValue;
use nativeview_store::{Length, Rgba, WordValue};
use nativeview_ui::Theme;

/// Recognized semantic design token corresponding to an inspected field value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignTokenMatch {
    /// Semantic token path (e.g. `"surface.raised"`, `"status.accent"`, `"space.4"`).
    pub token: &'static str,
    /// Token family (`"color"`, `"space"`, `"radius"`, `"type"`).
    pub category: &'static str,
}

/// Interactive 1-click token preset rendered inside the Styles inline editor bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenPreset {
    /// Short token display label.
    pub token: &'static str,
    /// Raw override value sent to `DevToolsRequest::SetFieldOverride`.
    pub value: String,
    /// Optional color swatch preview.
    pub swatch: Option<ColorRgba>,
}

fn color_to_hex(c: ColorRgba) -> String {
    c.hex_css().to_string()
}

fn theme_color_tokens(theme: &Theme) -> [(&'static str, ColorRgba); 14] {
    [
        ("surface.canvas", theme.surface.canvas),
        ("surface.base", theme.surface.base),
        ("surface.subtle", theme.surface.subtle),
        ("surface.raised", theme.surface.raised),
        ("surface.sunken", theme.surface.sunken),
        ("text.primary", theme.text.primary),
        ("text.secondary", theme.text.secondary),
        ("text.link", theme.text.link),
        ("border.subtle", theme.border.subtle),
        ("border.default", theme.border.default),
        ("status.accent", theme.status.accent.solid),
        ("status.success", theme.status.success.solid),
        ("status.warning", theme.status.warning.solid),
        ("status.danger", theme.status.danger.solid),
    ]
}

const SPACING_TOKENS: [(&str, f32, &str); 9] = [
    ("space.0", 0.0, "0px"),
    ("space.1", 4.0, "4px"),
    ("space.2", 8.0, "8px"),
    ("space.3", 12.0, "12px"),
    ("space.4", 16.0, "16px"),
    ("space.5", 20.0, "20px"),
    ("space.6", 24.0, "24px"),
    ("space.8", 32.0, "32px"),
    ("space.12", 48.0, "48px"),
];

const RADIUS_TOKENS: [(&str, f32, &str); 6] = [
    ("radius.none", 0.0, "0"),
    ("radius.xs", 4.0, "4"),
    ("radius.sm", 6.0, "6"),
    ("radius.md", 8.0, "8"),
    ("radius.lg", 12.0, "12"),
    ("radius.full", 999.0, "999"),
];

const FONT_SIZE_TOKENS: [(&str, f32, &str); 6] = [
    ("type.xs", 11.0, "11"),
    ("type.sm", 13.0, "13"),
    ("type.base", 15.0, "15"),
    ("type.lg", 18.0, "18"),
    ("type.xl", 22.0, "22"),
    ("type.2xl", 28.0, "28"),
];

/// Attempts to map a live field value to a semantic `nativeview-ui` design token in the active
/// polarity (avoiding cross-polarity surface/text misidentification).
pub fn match_field_token(
    table: &str,
    field: &str,
    value: &WireValue,
    dark: bool,
) -> Option<DesignTokenMatch> {
    match value {
        WireValue::Color(bits) => {
            if !is_color_field(table, field) {
                return None;
            }
            let rgba = Rgba::from_bits(*bits);
            let actual = ColorRgba::rgba(rgba.r(), rgba.g(), rgba.b(), rgba.a());
            let primary = if dark { &Theme::DARK } else { &Theme::LIGHT };
            for (name, c) in theme_color_tokens(primary) {
                if c == actual {
                    return Some(DesignTokenMatch {
                        token: name,
                        category: "color",
                    });
                }
            }
            None
        }
        WireValue::Length(word) => {
            let len = Length::from_word(*word);
            let px = if len.is_points() {
                len.value()
            } else {
                return None;
            };
            if is_spacing_field(table, field) {
                SPACING_TOKENS
                    .iter()
                    .find(|(_, v, _)| (px - *v).abs() < 0.05)
                    .map(|(name, _, _)| DesignTokenMatch {
                        token: name,
                        category: "space",
                    })
            } else {
                None
            }
        }
        WireValue::F32(v) => {
            if is_radius_field(table, field) {
                RADIUS_TOKENS
                    .iter()
                    .find(|(_, r, _)| (*v - *r).abs() < 0.05)
                    .map(|(name, _, _)| DesignTokenMatch {
                        token: name,
                        category: "radius",
                    })
            } else if is_font_size_field(table, field) {
                FONT_SIZE_TOKENS
                    .iter()
                    .find(|(_, s, _)| (*v - *s).abs() < 0.05)
                    .map(|(name, _, _)| DesignTokenMatch {
                        token: name,
                        category: "type",
                    })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Returns 1-click live token presets suitable for editing `table.field`.
pub fn presets_for_field(table: &str, field: &str, dark: bool) -> Vec<TokenPreset> {
    let theme = if dark { &Theme::DARK } else { &Theme::LIGHT };
    if is_color_field(table, field) {
        return theme_color_tokens(theme)
            .into_iter()
            .map(|(token, color)| TokenPreset {
                token,
                value: color_to_hex(color),
                swatch: Some(color),
            })
            .collect();
    }
    if is_spacing_field(table, field) {
        return SPACING_TOKENS
            .iter()
            .map(|&(token, _, val)| TokenPreset {
                token,
                value: val.to_owned(),
                swatch: None,
            })
            .collect();
    }
    if is_radius_field(table, field) {
        return RADIUS_TOKENS
            .iter()
            .map(|&(token, _, val)| TokenPreset {
                token,
                value: val.to_owned(),
                swatch: None,
            })
            .collect();
    }
    if is_font_size_field(table, field) {
        return FONT_SIZE_TOKENS
            .iter()
            .map(|&(token, _, val)| TokenPreset {
                token,
                value: val.to_owned(),
                swatch: None,
            })
            .collect();
    }
    Vec::new()
}

fn is_color_field(table: &str, field: &str) -> bool {
    if field == "color_scheme" || field.ends_with("_scheme") {
        return false;
    }
    field == "color"
        || field.ends_with("_color")
        || field == "background"
        || (table == "nv.typography" && field == "color")
}

fn is_spacing_field(table: &str, field: &str) -> bool {
    table == "nv.layout"
        && (field.starts_with("padding") || field.starts_with("margin") || field.contains("gap"))
}

fn is_radius_field(table: &str, field: &str) -> bool {
    table == "nv.visual" && field.contains("radius")
}

fn is_font_size_field(table: &str, field: &str) -> bool {
    table == "nv.typography" && field == "font_size"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_theme_colors_spacing_radius_and_excludes_non_color_fields() {
        let accent = Theme::DARK.status.accent.solid;
        let bits = Rgba::new(accent.r, accent.g, accent.b, accent.a).to_bits();
        let m = match_field_token("nv.visual", "background", &WireValue::Color(bits), true)
            .expect("accent token matched");
        assert_eq!(m.token, "status.accent");

        // Cross-polarity surface color must not mislabel under wrong theme
        let light_canvas = Theme::LIGHT.surface.canvas;
        let light_bits = Rgba::new(
            light_canvas.r,
            light_canvas.g,
            light_canvas.b,
            light_canvas.a,
        )
        .to_bits();
        assert!(
            match_field_token(
                "nv.visual",
                "background",
                &WireValue::Color(light_bits),
                true
            )
            .is_none()
        );

        // `color_scheme` is an enum, not a color preset field
        assert!(presets_for_field("nv.visual", "color_scheme", true).is_empty());

        // `status.*` tokens are included in color presets
        let presets = presets_for_field("nv.visual", "background", true);
        assert!(presets.iter().any(|p| p.token == "status.accent"));
        assert!(presets.iter().any(|p| p.token == "status.danger"));

        let pad = Length::points(16.0).to_word();
        let sp = match_field_token("nv.layout", "padding_top", &WireValue::Length(pad), true)
            .expect("spacing token matched");
        assert_eq!(sp.token, "space.4");

        let rad = match_field_token("nv.visual", "border_radius", &WireValue::F32(8.0), true)
            .expect("radius token matched");
        assert_eq!(rad.token, "radius.md");
        assert!(
            match_field_token("nv.layout", "border_radius", &WireValue::F32(8.0), true).is_none()
        );
    }
}
