//! Macro hygiene verification under `#![no_implicit_prelude]` and
//! `#![deny(warnings, missing_docs, clippy::unwrap_used, clippy::expect_used)]` with zero
//! `use nativeview_style::*;` imports.

#![no_implicit_prelude]
#![deny(warnings, missing_docs, clippy::unwrap_used, clippy::expect_used)]

extern crate core;
extern crate nativeview_abi;
extern crate nativeview_style;
extern crate std;

::nativeview_style::define_tokens! {
    pub mod hygiene_tokens {
        colors {
            sidebar: oklch(0.97, 0.005, 250.0),
            accent_hex: #3b82f6,
            panel_str: "color-mix(in srgb, #ffffff 50%, #000000 50%)",
        }
        spacing {
            rail_width: 240.0,
        }
        radius {
            pill: 9999.0,
        }
        fonts {
            display: "Inter, sans-serif",
        }
    }
}

/// External tone enum for testing `recipe!` external-enum hygiene without prelude.
#[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::default::Default)]
pub enum HygieneExternalTone {
    /// Neutral variant.
    #[default]
    Neutral,
    /// Alert variant.
    Alert,
}

::nativeview_style::recipe! {
    #[allow(dead_code)]
    pub struct HygieneCardRecipe {
        slots: { root, label, badge },
        base: {
            root: "flex-col gap-2 p-4 rounded-lg bg-card border-hairline",
            label: "text-sm font-mono text-card-foreground",
            badge: "rounded-full px-2",
        },
        variants: {
            tone: {
                Primary => { root: "bg-primary", label: "text-primary-foreground" },
                Destructive => { root: "bg-destructive", label: "text-destructive-foreground" },
            },
            external: HygieneExternalTone {
                Neutral => { badge: "bg-muted" },
                Alert => { badge: "bg-destructive" },
            },
            compact: bool {
                true => { root: "p-2" },
            },
        },
        compound_variants: [
            { when: { tone: Primary, compact: true }, styles: { root: "gap-1" } },
        ],
        compound_slots: [
            { slots: [label, badge], when: { tone: Destructive }, class: "opacity-90" },
        ],
        default_variants: { tone: Primary, external: Neutral, compact: false },
    }
}

::nativeview_style::recipe! {
    pub(crate) struct CrateExtendedHygieneRecipe extends HygieneCardRecipe {
        base: {
            root: "rounded-full",
        },
    }
}

::nativeview_style::recipe! {
    struct PrivateHygieneRecipe {
        slots: { root },
        base: { root: "p-2 bg-card" },
        variants: {
            active: bool {
                true => { root: "bg-primary" },
            },
        },
    }
}

#[test]
fn all_style_macros_compile_and_execute_without_prelude_or_imports() {
    let theme = ::nativeview_style::ThemeValues::light()
        .with_override(&hygiene_tokens::defaults())
        .with_override(&::nativeview_style::create_theme! {
            is_dark: false,
            spacing_unit: 4.0,
            base_radius: 8.0,
            semantic {
                primary: "#2563eb",
            }
            hygiene_tokens {
                sidebar: #112233,
            }
            custom {
                "--hygiene-tint" => "color-mix(in srgb, #2563eb 50%, #ffffff 50%)",
            }
        });
    let mut env = ::nativeview_style::StyleEnv::new(::nativeview_style::PlatformKind::Ios);
    env.safe_insets = [44.0, 0.0, 34.0, 0.0];
    env.dpr = 2.0;

    let tw_spec = ::nativeview_style::tw!(
        "flex-row items-center gap-2 p-4 rounded-lg bg-primary/80 text-primary-foreground \
         font-mono grid-cols-none ios:pt-safe dark:md:px-6 hover:bg-accent \
         bg-[color-mix(in_oklab,var(--hygiene-tint)_80%,transparent)]"
    );
    let resolved = tw_spec.resolve(&theme, &env);
    ::core::assert_eq!(resolved.layout().padding.top, 44.0);
    ::core::assert_eq!(resolved.layout().gap, 8.0);

    // AOT ConstPacked (pure scalars + semantic colors) and Packed (static with hover rule)
    // must both expand cleanly under `#![no_implicit_prelude]`.
    let const_spec = ::nativeview_style::tw!(
        "flex-col items-center p-[12px] bg-card text-card-foreground border border-border opacity-90 shadow-none"
    );
    ::core::assert!(::core::matches!(
        const_spec,
        ::nativeview_style::StyleSpec::ConstPacked(_)
    ));
    let const_resolved = const_spec.resolve(&theme, &env);
    ::core::assert_eq!(const_resolved.layout().padding.top, 12.0);
    ::core::assert_eq!(
        const_resolved.style().background,
        theme.color(::nativeview_style::SemanticColor::Card)
    );

    let packed_spec = ::nativeview_style::tw!("flex p-[8px] bg-white hover:bg-slate-100");
    ::core::assert!(::core::matches!(
        packed_spec,
        ::nativeview_style::StyleSpec::Packed(_)
    ));

    let inline_pack = ::nativeview_style::css_theme!(
        r#"
        :root { --primary: #2563eb; --radius: 0.625rem; }
        .dark { --primary: #60a5fa; }
        @theme inline {
            --color-primary: var(--primary);
            --radius-sm: calc(var(--radius) - 4px);
        }
        "#
    );
    ::core::assert_eq!(
        inline_pack.light_theme().color(::nativeview_style::SemanticColor::Primary).r,
        0x25
    );
    ::core::assert_eq!(
        inline_pack.dark_theme().color(::nativeview_style::SemanticColor::Primary).r,
        0x60
    );

    let file_pack = ::nativeview_style::include_css_theme!("tests/fixtures/shadcn_v4.css");
    ::core::assert!(!file_pack.light_theme().is_dark);
    ::core::assert!(file_pack.dark_theme().is_dark);

    let props = <HygieneCardRecipeProps as ::core::default::Default>::default();
    let slots = <HygieneCardRecipeSlots as ::core::default::Default>::default();
    let specs = HygieneCardRecipe.resolve_specs(&props, &slots);
    let card = specs.root.resolve(&theme, &env);
    ::core::assert_eq!(
        card.style().background,
        theme.color(::nativeview_style::SemanticColor::Primary)
    );

    let ext_props = <CrateExtendedHygieneRecipeProps as ::core::default::Default>::default();
    let ext_slots = <CrateExtendedHygieneRecipeSlots as ::core::default::Default>::default();
    let ext_resolved = CrateExtendedHygieneRecipe.resolve(&ext_props, &ext_slots, &theme, &env);
    ::core::assert_eq!(ext_resolved.root().style().border_radius, 9999.0);

    let priv_props = <PrivateHygieneRecipeProps as ::core::default::Default>::default().active(true);
    let priv_slots = <PrivateHygieneRecipeSlots as ::core::default::Default>::default();
    let priv_resolved = PrivateHygieneRecipe.resolve(&priv_props, &priv_slots, &theme, &env);
    ::core::assert_eq!(
        priv_resolved.root().style().background,
        theme.color(::nativeview_style::SemanticColor::Primary)
    );
}

/// Clippy asks for `FRAC_PI_4` and `PI` where code spells them out. Here nobody does: the first is what
/// 45 degrees come to, the second is a length. This file denies warnings, so linting it is the check.
#[test]
fn numbers_that_look_like_constants_are_no_lint_of_the_app() {
    let theme = ::nativeview_style::ThemeValues::light();
    let env = ::nativeview_style::StyleEnv::new(::nativeview_style::PlatformKind::Ios);

    let is_padded = |spec: &::nativeview_style::StyleSpec| {
        (spec.resolve(&theme, &env).layout().padding.top * 100.0 - 314.0).abs() < 1e-3
    };

    let packed = ::nativeview_style::tw!("bg-conic-45 from-[#ff0000] to-[#0000ff] p-[3.14px]");
    ::core::assert!(::core::matches!(packed, ::nativeview_style::StyleSpec::Packed(_)));
    ::core::assert!(is_padded(&packed));

    const CONSTANT: ::nativeview_style::StyleSpec = ::nativeview_style::tw!("p-[3.14px]");
    ::core::assert!(::core::matches!(CONSTANT, ::nativeview_style::StyleSpec::ConstPacked(_)));
    ::core::assert!(is_padded(&CONSTANT));

    let themed = ::nativeview_style::tw!("ios:p-[3.14px] bg-conic-45 from-primary to-accent");
    ::core::assert!(is_padded(&themed));
}
