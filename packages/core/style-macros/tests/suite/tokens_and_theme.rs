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

#[test]
fn css_theme_2d_multi_axis_relative_oklch_and_at_property() {
    use nativeview_style::{css_theme, CssPropertySyntax, Polarity};

    let pack = css_theme! {
        r#"
        @property --brand-accent {
            syntax: "<color>";
            inherits: true;
            initial-value: #2563eb;
        }
        @property --surface-pad {
            syntax: "<length>";
            inherits: false;
            initial-value: 0.75rem;
        }

        :root {
            --radius: 8px;
            --primary: var(--brand-accent);
            --primary-hover: oklch(from var(--primary) calc(l + 0.08) calc(c * 0.85) h / 80%);
        }
        .dark {
            --background: #09090b;
            --primary: #60a5fa;
        }
        [data-polarity="high-contrast-dark"] {
            --background: #000000;
            --foreground: #ffffff;
        }
        [data-skin="editorial"] {
            --radius: 4px;
            --background: #f0ede6;
            --primary: #171614;
        }
        [data-skin="editorial"].dark {
            --background: #0d0d0c;
            --primary: #e8e4dc;
        }
        [data-skin="editorial"][data-polarity="high-contrast-dark"] {
            --background: #000000;
            --primary: #f4f2ec;
        }
        [data-theme="ocean"] {
            --primary: #0ea5e9;
        }
        "#
    };

    // 1. `@property` descriptors preserved with typed initial values.
    assert_eq!(pack.properties().len(), 2);
    let accent_prop = pack.property("--brand-accent").expect("--brand-accent registered");
    assert_eq!(accent_prop.syntax, CssPropertySyntax::Color);
    assert!(accent_prop.inherits);
    assert_eq!(
        accent_prop.initial_value,
        Some(TokenValue::Color(ColorRgba::rgb(0x25, 0x63, 0xeb)))
    );
    let pad_prop = pack.property("--surface-pad").expect("--surface-pad registered");
    assert_eq!(pad_prop.syntax, CssPropertySyntax::Length);
    assert!(!pad_prop.inherits);
    assert_eq!(pad_prop.initial_value, Some(TokenValue::Length(12.0)));

    // 2. `@property` initial-value feeds `var(--brand-accent)` & relative `oklch(from ...)`.
    let light = pack.light_theme();
    assert_eq!(light.color(SemanticColor::Primary), ColorRgba::rgb(0x25, 0x63, 0xeb));
    let hover = light
        .custom_color(TokenId::of("--primary-hover"))
        .expect("--primary-hover resolved");
    assert_eq!(hover.a, 204);
    assert_ne!((hover.r, hover.g, hover.b), (0x25, 0x63, 0xeb));

    // 3. Base high-contrast dark polarity resolves cleanly.
    let hc_dark = pack.theme_for(None, Polarity::HighContrastDark).expect("hc dark");
    assert!(hc_dark.is_dark && hc_dark.high_contrast);
    assert_eq!(hc_dark.color(SemanticColor::Background), ColorRgba::BLACK);
    assert_eq!(hc_dark.color(SemanticColor::Foreground), ColorRgba::WHITE);

    // 4. 2D Skin × Polarity matrix resolves cleanly across all 4 polarities.
    assert_eq!(pack.skin_names(), vec!["editorial"]);
    let ed_light = pack.theme_for(Some("editorial"), Polarity::Light).unwrap();
    assert_eq!(ed_light.base_radius, 4.0);
    assert_eq!(ed_light.color(SemanticColor::Background), ColorRgba::rgb(0xf0, 0xed, 0xe6));
    assert_eq!(ed_light.color(SemanticColor::Primary), ColorRgba::rgb(0x17, 0x16, 0x14));

    let ed_dark = pack.theme_for(Some("editorial"), Polarity::Dark).unwrap();
    assert!(ed_dark.is_dark && !ed_dark.high_contrast);
    assert_eq!(ed_dark.base_radius, 4.0);
    assert_eq!(ed_dark.color(SemanticColor::Background), ColorRgba::rgb(0x0d, 0x0d, 0x0c));
    assert_eq!(ed_dark.color(SemanticColor::Primary), ColorRgba::rgb(0xe8, 0xe4, 0xdc));

    let ed_hc_dark = pack.theme_for(Some("editorial"), Polarity::HighContrastDark).unwrap();
    assert!(ed_hc_dark.is_dark && ed_hc_dark.high_contrast);
    assert_eq!(ed_hc_dark.base_radius, 4.0);
    assert_eq!(ed_hc_dark.color(SemanticColor::Background), ColorRgba::BLACK);
    assert_eq!(ed_hc_dark.color(SemanticColor::Primary), ColorRgba::rgb(0xf4, 0xf2, 0xec));

    // 5. Legacy 1D `[data-theme="ocean"]` continues working seamlessly.
    let ocean = pack.variant_theme("ocean").expect("ocean 1D variant");
    assert_eq!(ocean.color(SemanticColor::Primary), ColorRgba::rgb(0x0e, 0xa5, 0xe9));
}
