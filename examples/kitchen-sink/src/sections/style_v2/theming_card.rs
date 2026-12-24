//! Pillar 3 showcase: Multi-axis 2D theming (`Skin × Polarity × TenantBrand`), switch-frame
//! transition suppression inside a `ScopedTheme` preview, and CSS Color 5 relative `oklch(from ...)`
//! derived color badges.

use nativeview_abi::{ColorRgba, Polarity};
use nativeview_reactive::LocalSignal;
use nativeview_style::{ChannelOp, ColorRef, SemanticColor, TypedStyle};
use nativeview_ui::{
    Accent, Button, ButtonSize, ButtonVariant, Skin, TenantBrand, Theme, ThemeConfig,
};
use nativeview_view::{component, view, Prop, ScopedTheme, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

const POLARITIES: [(Polarity, &str, &str); 4] = [
    (Polarity::Light, "light", "Light"),
    (Polarity::Dark, "dark", "Dark"),
    (Polarity::HighContrastLight, "hc-light", "HC Light"),
    (Polarity::HighContrastDark, "hc-dark", "HC Dark"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrandChoice {
    SkinDefault,
    Cobalt,
    Cyan,
    Violet,
    Green,
    Amber,
    Red,
}

impl BrandChoice {
    const ALL: [Self; 7] = [
        Self::SkinDefault,
        Self::Cobalt,
        Self::Cyan,
        Self::Violet,
        Self::Green,
        Self::Amber,
        Self::Red,
    ];

    const fn id(self) -> &'static str {
        match self {
            Self::SkinDefault => "default",
            Self::Cobalt => "cobalt",
            Self::Cyan => "cyan",
            Self::Violet => "violet",
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Red => "red",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::SkinDefault => "Skin Default",
            Self::Cobalt => "Cobalt",
            Self::Cyan => "Cyan",
            Self::Violet => "Violet",
            Self::Green => "Green",
            Self::Amber => "Amber",
            Self::Red => "Red",
        }
    }

    const fn tenant(self) -> Option<TenantBrand> {
        match self {
            Self::SkinDefault => None,
            Self::Cobalt => Some(TenantBrand::new(Accent::COBALT)),
            Self::Cyan => Some(TenantBrand::new(Accent::CYAN)),
            Self::Violet => Some(TenantBrand::new(Accent::VIOLET)),
            Self::Green => Some(TenantBrand::new(Accent::GREEN)),
            Self::Amber => Some(TenantBrand::new(Accent::AMBER)),
            Self::Red => Some(TenantBrand::new(Accent::RED)),
        }
    }
}

fn srgb_to_linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(c: ColorRgba) -> f32 {
    0.2126 * srgb_to_linear(c.r) + 0.7152 * srgb_to_linear(c.g) + 0.0722 * srgb_to_linear(c.b)
}

fn wcag_contrast(l1: f32, l2: f32) -> f32 {
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

/// Alpha-composites `bg` over `surface` and picks dark or white ink by WCAG 2.1 contrast ratio.
fn contrasting_ink(bg: ColorRgba, surface: ColorRgba) -> ColorRgba {
    let a = f32::from(bg.a) / 255.0;
    let inv = 1.0 - a;
    let r = (f32::from(bg.r) * a + f32::from(surface.r) * inv).round().clamp(0.0, 255.0) as u8;
    let g = (f32::from(bg.g) * a + f32::from(surface.g) * inv).round().clamp(0.0, 255.0) as u8;
    let b = (f32::from(bg.b) * a + f32::from(surface.b) * inv).round().clamp(0.0, 255.0) as u8;
    let dark = Theme::LIGHT.text.primary;
    let bg_l = 0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b);
    if wcag_contrast(bg_l, relative_luminance(dark)) >= wcag_contrast(bg_l, 1.0) {
        dark
    } else {
        Theme::DARK.text.primary
    }
}

#[component]
pub fn ThemingCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let skin = LocalSignal::new(Skin::Precision);
    let polarity = LocalSignal::new(Polarity::Light);
    let brand = LocalSignal::new(BrandChoice::SkinDefault);

    let resolved_theme = move || {
        let mut cfg = ThemeConfig::new(skin.get()).with_polarity(polarity.get());
        if let Some(tenant) = brand.get().tenant() {
            cfg = cfg.with_tenant(tenant);
        }
        cfg.resolve(nativeview_ui::Appearance::LIGHT)
    };

    let resolved_values = move || resolved_theme().to_theme_values();

    view! {
        DemoStage(
            test_id: "ks-style-v2-theming",
            title: move || Some(copy("2. Multi-Axis 2D Theming & Switch-Frame Snap", pseudo.get())),
            description: move || Some(copy(
                "Combine Skin × Polarity × OKLCH TenantBrand inside a ScopedTheme. Animated cards snap cleanly across theme flips without color smear while hover transitions remain active.",
                pseudo.get(),
            )),
        ) {
            // Controls: Skin × Polarity × TenantBrand
            Node(class: "w-full flex-col gap-2.5") {
                Node(class: "flex-row flex-wrap items-center gap-1.5") {
                    Text("Skin:", class: "text-xs font-semibold text-muted-foreground mr-1")
                    for s in Skin::ALL {
                        Button(
                            test_id: format!("ks-style-v2-skin-{}", s.id()),
                            variant: move || if skin.get() == s { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| skin.set(s),
                        ) {
                            Text(s.label())
                        }
                    }
                }

                Node(class: "flex-row flex-wrap items-center gap-1.5") {
                    Text("Polarity:", class: "text-xs font-semibold text-muted-foreground mr-1")
                    for (pol, slug, lbl) in POLARITIES {
                        Button(
                            test_id: format!("ks-style-v2-pol-{slug}"),
                            variant: move || if polarity.get() == pol { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| polarity.set(pol),
                        ) {
                            Text(lbl)
                        }
                    }
                }

                Node(class: "flex-row flex-wrap items-center gap-1.5") {
                    Text("TenantBrand:", class: "text-xs font-semibold text-muted-foreground mr-1")
                    for b in BrandChoice::ALL {
                        Button(
                            test_id: format!("ks-style-v2-brand-{}", b.id()),
                            variant: move || if brand.get() == b { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| brand.set(b),
                        ) {
                            Text(b.label())
                        }
                    }
                }
            }

            // Isolated ScopedTheme preview with animated cards (instant switch-frame snap) + relative OKLCH badges
            ScopedTheme(theme: resolved_values) {
                Node(
                    test_id: "ks-style-v2-theme-preview",
                    class: "w-full flex-col gap-3 p-4 rounded-xl bg-background border border-border transition-colors duration-300",
                ) {
                    Node(class: "flex-row flex-wrap items-center justify-between gap-2") {
                        Text(
                            move || format!(
                                "{} · {:?} · {}",
                                skin.get().label(),
                                polarity.get(),
                                brand.get().label(),
                            ),
                            test_id: "ks-style-v2-theme-summary",
                            class: "text-sm font-semibold text-foreground",
                        )
                        Node(class: "px-2 py-0.5 rounded-full bg-subtle border border-border") {
                            Text("ScopedTheme", class: "text-xs font-medium text-foreground")
                        }
                    }

                    // Animated cards proving switch-frame snap (duration-300 suppressed on theme flip, live on hover)
                    Node(class: "w-full grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-2.5") {
                        Node(
                            class: "flex-col gap-1 p-3 rounded-lg bg-card border border-border hover:bg-primary/15 hover:border-primary transition-colors duration-300",
                        ) {
                            Text("Primary Action", class: "text-xs font-semibold text-card-foreground")
                            Node(
                                test_id: "ks-style-v2-theme-btn",
                                class: "mt-1 px-2.5 py-1 rounded-md bg-primary self-start",
                            ) {
                                Text("Button", class: "text-xs font-semibold text-primary-foreground")
                            }
                        }
                        Node(
                            class: "flex-col gap-1 p-3 rounded-lg bg-subtle border border-border hover:bg-accent hover:border-ring transition-colors duration-300",
                        ) {
                            Text("Subtle Surface", class: "text-xs font-semibold text-foreground")
                            Text("Instant snap on flip, 300ms hover", class: "text-xs text-muted-foreground")
                        }
                    }

                    // CSS Color 5 relative `oklch(from ...)` derived badges from live primary token
                    Node(
                        test_id: "ks-style-v2-oklch-badges",
                        class: "flex-row flex-wrap items-center gap-2",
                    ) {
                        Text(
                            "Relative OKLCH (from primary):",
                            class: "text-xs font-medium text-muted-foreground",
                        )
                        OklchDerivedPill(
                            label: "L + 0.14",
                            theme_values: resolved_values,
                            expr: ColorRef::Semantic(SemanticColor::Primary).lighten(0.14),
                        )
                        OklchDerivedPill(
                            label: "L - 0.14",
                            theme_values: resolved_values,
                            expr: ColorRef::Semantic(SemanticColor::Primary).darken(0.14),
                        )
                        OklchDerivedPill(
                            label: "H + 45deg",
                            theme_values: resolved_values,
                            expr: ColorRef::Semantic(SemanticColor::Primary).relative_oklch(
                                ChannelOp::KEEP,
                                ChannelOp::KEEP,
                                ChannelOp::add(45.0),
                                ChannelOp::KEEP,
                            ),
                        )
                        OklchDerivedPill(
                            label: "C * 0.5 / 85%",
                            theme_values: resolved_values,
                            expr: ColorRef::Semantic(SemanticColor::Primary).relative_oklch(
                                ChannelOp::KEEP,
                                ChannelOp::scale(0.5),
                                ChannelOp::KEEP,
                                ChannelOp::set(0.85),
                            ),
                        )
                    }
                }
            }
        }
    }
}

#[component]
fn OklchDerivedPill(
    label: &'static str,
    theme_values: Prop<nativeview_style::ThemeValues>,
    expr: nativeview_style::ColorExpr,
) -> impl View {
    let theme_values = theme_values.into_copy();
    view! {
        Node(
            style: move || {
                let tv = theme_values.get();
                let bg = expr.resolve(&tv);
                TypedStyle::new()
                    .padding_xy(8.0, 3.0)
                    .radius(999.0)
                    .bg(bg)
            },
        ) {
            Text(
                label,
                style: move || {
                    let tv = theme_values.get();
                    let bg = expr.resolve(&tv);
                    let surface = tv.color(SemanticColor::Background);
                    TypedStyle::new()
                        .font_size(11.0)
                        .font_weight(600)
                        .color(contrasting_ink(bg, surface))
                },
            )
        }
    }
}
