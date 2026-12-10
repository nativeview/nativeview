//! Tests for `include_css_theme!` and `css_theme!` with real shadcn v4 + Uniwind CSS.

use nativeview_abi::ColorRgba;
use nativeview_style::{
    css_theme, include_css_theme, tw, SemanticColor, SemanticRadius, StyleEnv, TokenId,
};

#[test]
fn include_css_theme_resolves_shadcn_v4_and_uniwind_variants() {
    let pack = include_css_theme!("tests/fixtures/shadcn_v4.css");

    let light = pack.light_theme();
    let dark = pack.dark_theme();
    let ocean = pack.variant_theme("ocean").expect("ocean variant");
    let midnight = pack.variant_theme("midnight").expect("midnight variant");

    assert!(!light.is_dark);
    assert!(dark.is_dark);
    assert!(!ocean.is_dark);
    assert!(midnight.is_dark);

    // @theme inline var(--background) / var(--foreground) resolved per mode.
    assert_eq!(light.color(SemanticColor::Background), ColorRgba::WHITE);
    assert_eq!(light.color(SemanticColor::Foreground), ColorRgba::rgb(0x09, 0x09, 0x0b));
    assert_eq!(dark.color(SemanticColor::Foreground), ColorRgba::rgb(0xfa, 0xfa, 0xfa));
    assert!(dark.color(SemanticColor::Background).r < 30);

    // `light-dark(...)` switches cleanly between light and dark modes.
    assert_eq!(light.color(SemanticColor::Accent), ColorRgba::rgb(0x25, 0x63, 0xeb));
    assert_ne!(dark.color(SemanticColor::Accent), ColorRgba::rgb(0x25, 0x63, 0xeb));

    // `color-mix(in srgb, #ffffff 80%, #000000 20%)` -> ~204 gray.
    let muted = light.color(SemanticColor::Muted);
    assert!((203..=205).contains(&muted.r));

    // `calc(var(--radius) - 4px)` with `--radius: 0.625rem` (= 10px) -> 6px, +4px -> 14px.
    assert!((light.radius(SemanticRadius::Lg) - 10.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Sm) - 6.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Md) - 8.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Xl) - 14.0).abs() < 1e-4);

    // Font stacks & custom `--sidebar` token.
    assert!(light.font_sans.contains("Inter"));
    assert!(light.font_mono.contains("JetBrains Mono"));
    assert_eq!(light.custom_length(TokenId::of("--spacing-card")), Some(16.0));
    assert_eq!(
        light.custom_color(TokenId::of("--sidebar")),
        Some(ColorRgba::rgb(0xf8, 0xfa, 0xfc))
    );
    assert_eq!(
        dark.custom_color(TokenId::of("--sidebar")),
        Some(ColorRgba::rgb(0x0f, 0x17, 0x2a))
    );

    // Named variants `[data-theme="ocean"]` and `@variant midnight`.
    assert_eq!(ocean.color(SemanticColor::Primary), ColorRgba::rgb(0x0e, 0xa5, 0xe9));
    assert_eq!(midnight.color(SemanticColor::Background), ColorRgba::rgb(0x02, 0x06, 0x17));
    assert_eq!(midnight.color(SemanticColor::Primary), ColorRgba::rgb(0x38, 0xbd, 0xf8));

    let names: Vec<&str> = pack.variant_names().collect();
    assert_eq!(names, vec!["midnight", "ocean"]);

    // End-to-end with `tw!("bg-[--sidebar]")`.
    let spec = tw!("bg-[--sidebar]");
    assert_eq!(
        spec.resolve(&ocean, &StyleEnv::default()).style().background,
        ColorRgba::rgb(0xe0, 0xf2, 0xfe)
    );
}

#[test]
fn inline_css_theme_supports_oklab_color_mix_and_var_fallbacks() {
    let pack = css_theme!(
        r#"
        @theme {
            --color-primary: var(--brand, #4f46e5);
            --color-secondary: color-mix(in oklab, #ff0000 50%, #0000ff 50%);
            --radius: 8px;
            --radius-xl: calc(var(--radius) * 2);
        }
        .dark {
            --brand: #818cf8;
        }
        "#
    );

    let light = pack.light_theme();
    let dark = pack.dark_theme();
    assert_eq!(light.color(SemanticColor::Primary), ColorRgba::rgb(0x4f, 0x46, 0xe5));
    assert_eq!(dark.color(SemanticColor::Primary), ColorRgba::rgb(0x81, 0x8c, 0xf8));
    assert!((light.radius(SemanticRadius::Xl) - 16.0).abs() < 1e-4);
    assert!(pack.variant("light").is_some());
    assert!(pack.variant("dark").is_some());
    assert!(pack.variant("missing").is_none());
}

#[test]
fn css_theme_supports_light_class_and_ch_calc() {
    let pack = css_theme!(
        r#"
        :root {
            --color-primary: #111111;
            --spacing-measure: calc(10ch + 4px);
        }
        .light {
            --color-primary: #224466;
        }
        .dark {
            --color-primary: #ddeeff;
        }
        "#
    );
    let light = pack.light_theme();
    let dark = pack.dark_theme();
    assert_eq!(light.color(SemanticColor::Primary), ColorRgba::rgb(0x22, 0x44, 0x66));
    assert_eq!(dark.color(SemanticColor::Primary), ColorRgba::rgb(0xdd, 0xee, 0xff));
    assert_eq!(light.custom_length(TokenId::of("--spacing-measure")), Some(84.0));
}

#[test]
fn css_theme_resolves_chained_var_color_mix_light_dark_and_radius_calc_for_both_modes() {
    let pack = css_theme!(
        r#"
        :root {
            --radius: 0.625rem;
            --primary: #2563eb;
        }
        .dark {
            --primary: #60a5fa;
        }
        @theme inline {
            --color-primary: var(--primary);
            --color-accent: color-mix(in oklab, var(--color-primary) 80%, transparent);
            --color-surface: light-dark(#ffffff, #111111);
            --radius-sm: calc(var(--radius) - 4px);
            --radius-xl: calc(var(--radius) + 4px);
        }
        "#
    );

    let light = pack.light_theme();
    let dark = pack.dark_theme();

    // `color-mix(in oklab, var(--color-primary) 80%, transparent)` through chained `var(--primary)`.
    assert_eq!(
        light.color(SemanticColor::Accent),
        ColorRgba::rgba(0x25, 0x63, 0xeb, 204)
    );
    assert_eq!(
        dark.color(SemanticColor::Accent),
        ColorRgba::rgba(0x60, 0xa5, 0xfa, 204)
    );

    // `light-dark(#fff, #111)` in both `.light()` and `.dark()`.
    assert_eq!(light.color(SemanticColor::Surface), ColorRgba::WHITE);
    assert_eq!(dark.color(SemanticColor::Surface), ColorRgba::rgb(0x11, 0x11, 0x11));
    assert_eq!(
        pack.light().colors[SemanticColor::Surface.index()],
        Some(ColorRgba::WHITE)
    );
    assert_eq!(
        pack.dark().colors[SemanticColor::Surface.index()],
        Some(ColorRgba::rgb(0x11, 0x11, 0x11))
    );

    // Exact shadcn Tailwind v4 radius math: 0.625rem = 10px -> sm=6px, xl=14px.
    assert!((light.radius(SemanticRadius::Sm) - 6.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Xl) - 14.0).abs() < 1e-4);
    assert!((dark.radius(SemanticRadius::Sm) - 6.0).abs() < 1e-4);
    assert!((dark.radius(SemanticRadius::Xl) - 14.0).abs() < 1e-4);
}

#[test]
fn css_theme_radius_steps_evaluate_min_max_clamp_and_sqrt_over_var() {
    // Mirrors the "Radius tokens" example in docs/content/guides/shapes.mdx.
    let pack = css_theme!(
        r#"
        :root {
            --radius: 0.75rem;
            --radius-sm: calc(var(--radius) - 4px);
            --radius-md: max(calc(var(--radius) - 2px), 6px);
            --radius-xl: clamp(12px, calc(var(--radius) * 1.5), 24px);
            --radius-2xl: calc(sqrt(2) * var(--radius));
        }
        "#
    );
    let theme = pack.light_theme();
    for (step, px) in [
        (SemanticRadius::Lg, 12.0),
        (SemanticRadius::Sm, 8.0),
        (SemanticRadius::Md, 10.0),
        (SemanticRadius::Xl, 18.0),
        (SemanticRadius::Xl2, 12.0 * core::f32::consts::SQRT_2),
    ] {
        assert!((theme.radius(step) - px).abs() < 1e-3, "{step:?}: {} != {px}", theme.radius(step));
    }
}
