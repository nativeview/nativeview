//! Tests for `define_tokens!` and `create_theme!`.

use nativeview_abi::ColorRgba;
use nativeview_style::{
    create_theme, define_tokens, tw, SemanticColor, SemanticRadius, StyleEnv, ThemeValues,
    TokenId, TokenValue,
};

define_tokens! {
    pub mod studio_tokens {
        colors {
            sidebar: oklch(0.97, 0.005, 250.0),
            xray_accent: #3b82f6,
            panel: Color = oklch(0.95, 0.01, 250.0),
        }
        spacing {
            rail_width: 240.0,
            gutter: Length = 16.0,
        }
        radius {
            pill: 9999.0,
        }
        fonts {
            display: "Inter, sans-serif",
        }
    }
}

#[test]
fn define_tokens_generates_ids_refs_and_defaults() {
    assert_eq!(studio_tokens::SIDEBAR, TokenId::of("studio_tokens.sidebar"));
    assert_eq!(studio_tokens::XRAY_ACCENT_DEFAULT, ColorRgba::rgb(0x3b, 0x82, 0xf6));
    assert_eq!(studio_tokens::RAIL_WIDTH_DEFAULT, 240.0);
    assert_eq!(studio_tokens::GUTTER_DEFAULT, 16.0);
    assert_eq!(studio_tokens::PILL_DEFAULT, 9999.0);
    assert_eq!(studio_tokens::DISPLAY_DEFAULT, "Inter, sans-serif");

    let base = ThemeValues::light();
    // Before applying defaults, ColorRef/LengthExpr fall back cleanly to their default values.
    assert_eq!(studio_tokens::XRAY_ACCENT_COLOR.resolve(&base), ColorRgba::rgb(0x3b, 0x82, 0xf6));
    assert_eq!(
        studio_tokens::RAIL_WIDTH_LEN.resolve_px(&base, &StyleEnv::default()),
        240.0
    );

    let with_defaults = base.with_override(&studio_tokens::defaults());
    assert_eq!(
        with_defaults.custom_color(studio_tokens::XRAY_ACCENT),
        Some(ColorRgba::rgb(0x3b, 0x82, 0xf6))
    );
    assert_eq!(with_defaults.custom_length(studio_tokens::RAIL_WIDTH), Some(240.0));
    assert_eq!(
        with_defaults.custom_token(studio_tokens::DISPLAY),
        Some(&TokenValue::FontFamily("Inter, sans-serif".into()))
    );
}

#[test]
fn create_theme_overrides_semantic_radii_fonts_and_custom_tokens() {
    let dynamic_accent = ColorRgba::rgb(0x10, 0xb9, 0x81);
    let ov = create_theme! {
        is_dark: true,
        high_contrast: false,
        spacing_unit: 5.0,
        base_radius: 10.0,
        semantic {
            background: oklch(0.11, 0.015, 260.0),
            primary: #3b82f6,
            accent: dynamic_accent,
        }
        radii {
            sm: 3.0,
        }
        fonts {
            sans: "Geist, sans-serif",
            mono: "Geist Mono, monospace",
        }
        studio_tokens {
            sidebar: "#0b1120",
            rail_width: 280.0,
        }
        custom {
            "--brand-surface" => #1e293b,
            studio_tokens::PILL => 42.0,
        }
    };

    let theme = ThemeValues::light().with_override(&ov);
    assert!(theme.is_dark);
    assert!(!theme.high_contrast);
    assert_eq!(theme.spacing_unit, 5.0);
    assert_eq!(theme.radius(SemanticRadius::Lg), 10.0);
    assert_eq!(theme.radius(SemanticRadius::Sm), 3.0);
    assert_eq!(theme.color(SemanticColor::Primary), ColorRgba::rgb(0x3b, 0x82, 0xf6));
    assert_eq!(theme.color(SemanticColor::Accent), dynamic_accent);
    assert_eq!(theme.font_sans.as_ref(), "Geist, sans-serif");
    assert_eq!(theme.font_mono.as_ref(), "Geist Mono, monospace");
    assert_eq!(
        studio_tokens::SIDEBAR_COLOR.resolve(&theme),
        ColorRgba::rgb(0x0b, 0x11, 0x20)
    );
    assert_eq!(
        studio_tokens::RAIL_WIDTH_LEN.resolve_px(&theme, &StyleEnv::default()),
        280.0
    );
    assert_eq!(theme.custom_length(studio_tokens::PILL), Some(42.0));

    // Custom CSS var in `create_theme!` integrates directly with `tw!`.
    let spec = tw!("bg-[--brand-surface]");
    let resolved = spec.resolve(&theme, &StyleEnv::default());
    assert_eq!(resolved.style().background, ColorRgba::rgb(0x1e, 0x29, 0x3b));
}
