//! [`PlatformLook`] presets: distinct, idempotent, reversible look-owned tokens in every polarity
//! and brand. Contrast of every look × polarity × brand runs in `contrast.rs` (`all_themes`).

use nativeview_interop::traits::UiDensity;
use nativeview_ui::{relative_luminance, Accent, AppBrand, PlatformLook, Polarity, Theme};

const LOOKS: [PlatformLook; 5] = [
    PlatformLook::Apple,
    PlatformLook::Material,
    PlatformLook::Fluent,
    PlatformLook::Adwaita,
    PlatformLook::Terminal,
];

#[test]
fn every_look_produces_distinct_tokens_in_every_polarity() {
    for p in Polarity::ALL {
        let themes: Vec<Theme> = PlatformLook::ALL
            .into_iter()
            .map(|look| Theme::preset(p, AppBrand::Docs).with_platform_look(look))
            .collect();
        for (i, a) in themes.iter().enumerate() {
            assert_eq!(a.look, PlatformLook::ALL[i]);
            for b in &themes[i + 1..] {
                let ctx = format!("{p:?}: {:?} vs {:?}", a.look, b.look);
                assert_ne!(a.radius, b.radius, "{ctx}: radii");
                assert_ne!(a.motion, b.motion, "{ctx}: motion");
                assert!(
                    a.surface != b.surface || a.border != b.border || a.accent != b.accent,
                    "{ctx}: colors"
                );
            }
        }
    }
}

#[test]
fn looks_follow_their_platform_shape_language() {
    let t = |look| Theme::LIGHT.with_platform_look(look);
    let (apple, material, fluent, adwaita) =
        (t(PlatformLook::Apple), t(PlatformLook::Material), t(PlatformLook::Fluent), t(PlatformLook::Adwaita));
    assert!(fluent.radius.md <= 4.0 && fluent.radius.lg <= 8.0, "Fluent 4–8 px");
    assert!((6.0..=12.0).contains(&adwaita.radius.sm) && adwaita.radius.lg == 12.0, "Adwaita 6–12 px");
    assert!(material.radius.xl >= 28.0, "Material 3 extra-large shape");
    assert!(apple.radius.lg > Theme::LIGHT.radius.lg, "Apple larger concentric radii");
    for th in [apple, material, fluent, adwaita] {
        let r = th.radius;
        assert!(r.sm <= r.md && r.md <= r.lg && r.lg <= r.xl && r.xl < r.full, "{:?}: radius ladder", th.look);
        assert!(th.elevation.overlay.is_some(), "{:?}: floating layers cast shadows", th.look);
    }
    // Fluent strokes are the most defined hairlines, Apple the most refined.
    assert!(fluent.border.default.a > apple.border.default.a);
    // Grouped canvas (HIG / mica) sits below white content; Material uses tonal containers.
    for th in [apple, fluent] {
        assert!(relative_luminance(th.surface.canvas) < relative_luminance(th.surface.base));
    }
    assert!(relative_luminance(material.surface.raised) < relative_luminance(material.surface.base));
    // Fluent neutrals are achromatic; Material neutrals carry the accent hue.
    let chroma = |c: nativeview_abi::ColorRgba| c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b);
    assert!(chroma(fluent.text.secondary) <= 1, "Fluent gray is neutral");
    assert!(chroma(material.surface.raised) > chroma(fluent.surface.raised), "Material tonal tint");
    // The look's tint reaches tertiary text too, not only the other neutral roles.
    assert!(chroma(material.text.tertiary) > chroma(fluent.text.tertiary), "tinted tertiary text");
    assert_ne!(material.text.tertiary, Theme::LIGHT.text.tertiary);
    // Tonal ladder: base > raised = overlay > sunken = subtle.
    let s = material.surface;
    let lum = relative_luminance;
    assert_eq!((s.raised, s.sunken), (s.overlay, s.subtle));
    assert!(lum(s.base) > lum(s.raised) && lum(s.raised) > lum(s.sunken), "tonal separation: {s:?}");
}

#[test]
fn auto_restores_the_brand_preset_and_looks_are_idempotent() {
    for p in Polarity::ALL {
        for b in AppBrand::ALL {
            let preset = Theme::preset(p, b);
            assert_eq!(preset.with_platform_look(PlatformLook::Auto), preset, "{p:?}/{b:?}");
            for look in LOOKS {
                let once = preset.with_platform_look(look);
                assert_eq!(once.with_platform_look(look), once, "{p:?}/{b:?}/{look:?} idempotent");
                assert_eq!(once.with_platform_look(PlatformLook::Auto), preset, "{p:?}/{b:?}/{look:?} → Auto");
                assert_eq!(once.polarity, p);
                assert_eq!(once.brand, b);
                assert_eq!(once.typography, preset.typography, "looks keep brand typography");
                if p.is_high_contrast() {
                    assert!(once.elevation.overlay.is_none(), "{p:?}: high contrast stays flat");
                    assert_eq!(once.border.default.a, 0xff, "{p:?}: HC keeps opaque step borders");
                    assert_eq!(once.border.subtle.a, 0xff, "{p:?}: HC keeps opaque step borders");
                }
            }
        }
    }
}

#[test]
fn looks_compose_with_density_text_scale_and_accent_overrides() {
    let base = Theme::DARK.with_density(UiDensity::Compact).with_text_scale(1.3);
    let apple = base.with_platform_look(PlatformLook::Apple);
    assert_eq!(apple.density, UiDensity::Compact);
    assert_eq!(apple.text_scale, base.text_scale);
    assert_eq!(apple.spacing, base.spacing);
    assert!(apple.radius.lg > apple.base_radius().lg, "radii follow the active text scale");
    let tinted = apple.with_accent(Accent::GREEN);
    assert_eq!(tinted.radius, apple.radius);
    assert_eq!(tinted.surface, apple.surface);
    assert_ne!(tinted.status.accent, apple.status.accent);
}

#[test]
fn look_tokens_round_trip() {
    for look in PlatformLook::ALL {
        assert_eq!(PlatformLook::parse(look.as_str()), Some(look));
        assert_eq!(PlatformLook::from_u8(look as u8), look);
        assert!(!look.label().is_empty());
    }
    assert_eq!(PlatformLook::parse("aqua"), None);
    assert_eq!(PlatformLook::from_u8(200), PlatformLook::Auto);
    assert_eq!(PlatformLook::default(), PlatformLook::Auto);
}

#[test]
fn terminal_look_uses_sharp_flat_cell_aligned_tokens() {
    for polarity in [Polarity::Light, Polarity::Dark] {
        let term = Theme::preset(polarity, AppBrand::Default).with_platform_look(PlatformLook::Terminal);
        assert_eq!(term.look, PlatformLook::Terminal);
        assert_eq!(term.radius.sm, 0.0);
        assert_eq!(term.radius.md, 0.0);
        assert_eq!(term.radius.lg, 0.0);
        assert_eq!(term.radius.xl, 0.0);
        assert_eq!(term.radius.full, 0.0);
        assert!(term.elevation.raised.is_none());
        assert!(term.elevation.overlay.is_none());
        assert!(term.elevation.modal.is_none());
        assert_eq!(term.motion.fast_ms, 0);
        assert_eq!(term.motion.base_ms, 0);
        assert_eq!(term.spacing.xs, 4.0);
        assert_eq!(term.spacing.md, 8.0);
        assert_eq!(term.spacing.sm, 8.0);
        assert_eq!(term.spacing.lg, 16.0);
        // Switching back to a non-terminal look restores density spacing.
        let back = term.with_platform_look(PlatformLook::Apple);
        assert_eq!(back.spacing, Theme::preset(polarity, AppBrand::Default).spacing);
    }
}
