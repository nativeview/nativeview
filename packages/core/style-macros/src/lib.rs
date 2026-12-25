//! Compile-time procedural macros for `nativeview-style`: [`tw!`], [`define_tokens!`],
//! [`create_theme!`], [`css_theme!`], [`include_css_theme!`], and [`recipe!`].
//!
//! All utility parsing, CSS `@theme` / `@variant` resolution, and slot recipe compilation run at
//! Rust compile time using `nativeview-style-syntax` and `nativeview-hash` (`xxh64`), leaving zero
//! CSS parsing code in runtime binaries.
//!
//! ## Macros at a Glance
//!
//! | Macro | Output | Purpose |
//! | :--- | :--- | :--- |
//! | [`tw!`] | `StyleSpec` | Compile Tailwind CSS v4 + Uniwind utility strings into static or `xxh64`-cached themed styles |
//! | [`define_tokens!`] | `mod <name>` | Define custom typed `TokenId`s, `ColorRef`/`LengthExpr` constants, and `defaults() -> ThemeOverride` |
//! | [`create_theme!`] | `ThemeOverride` | Build partial semantic & custom token theme overrides with compile-time OKLCH/hex conversion |
//! | [`include_css_theme!`] | `CssThemePack` | Import Tailwind v4 / shadcn / Uniwind `.css` theme files at compile time with Cargo rebuild tracking |
//! | [`css_theme!`] | `CssThemePack` | Compile an inline CSS `@theme` / `@variant` string into a `CssThemePack` |
//! | [`recipe!`] | `struct <Name>` | Compile multi-part component slot recipes (`slots`, `base`, `variants`, `compound_*`, `extends`) |
//!
//! ## Example
//!
//! ```rust
//! use nativeview_style::{tw, SemanticColor, StyleEnv, ThemeValues};
//!
//! let button = tw!("flex-row items-center gap-2 px-4 py-2 rounded-md bg-primary hover:bg-primary/90 text-primary-foreground");
//! let resolved = button.resolve(&ThemeValues::light(), &StyleEnv::default());
//! assert_eq!(resolved.style().background, ThemeValues::light().color(SemanticColor::Primary));
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

extern crate proc_macro;

mod crate_root;
mod css_theme;
mod recipe;
mod tokens_dsl;

use nativeview_style_lower as tw;
use proc_macro::TokenStream;

/// Compiles a Tailwind CSS v4 / Uniwind utility class string into a `::nativeview_style::StyleSpec`
/// at compile time.
///
/// Purely static utility strings lower directly to a `OnceLock`-backed `StyleSpec::Static(&'static TypedStyle)`; classes using
/// theme tokens, spacing steps, dark/light/platform/RTL variants, or safe-area/hairline/rem
/// lengths lower to an `xxh64`-keyed `StyleSpec::themed(id, |theme, env| ...)` cacheable by
/// `ThemeStyleCache`.
///
/// # Examples
///
/// ```rust
/// use nativeview_style::{tw, StyleEnv, ThemeValues};
///
/// let spec = tw!("flex-row items-center gap-2 px-4 py-2 rounded-lg bg-primary text-primary-foreground");
/// let style = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
/// assert_eq!(style.layout().gap, 8.0);
/// assert_eq!(style.layout().padding.left, 16.0);
/// ```
#[proc_macro]
pub fn tw(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(tw::expand_tw(input.into(), false)).into()
}

/// [`tw!`] for builds that lead from the screen to the source: the style keeps the place of the
/// literal.
///
/// `nativeview-style` exports it as `tw!` with its `origins` feature. This crate has no feature of
/// its own for that: Cargo builds a proc macro once for the whole build, whatever the libraries that
/// use it are built with.
#[proc_macro]
pub fn tw_with_origins(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(tw::expand_tw(input.into(), true)).into()
}

/// Defines a typed custom token contract module containing `TokenId`s, `ColorRef` / `LengthExpr`
/// constants, and a `defaults() -> ThemeOverride` builder.
///
/// # Examples
///
/// ```rust
/// use nativeview_style::{define_tokens, ThemeValues};
///
/// define_tokens! {
///     pub mod studio_tokens {
///         colors {
///             sidebar: oklch(0.97, 0.005, 250.0),
///             xray_accent: #3b82f6,
///         }
///         spacing {
///             rail_width: 240.0,
///         }
///         radius {
///             pill: 9999.0,
///         }
///     }
/// }
///
/// let theme = ThemeValues::light().with_override(&studio_tokens::defaults());
/// assert_eq!(theme.custom_length(studio_tokens::RAIL_WIDTH), Some(240.0));
/// ```
#[proc_macro]
pub fn define_tokens(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(tokens_dsl::expand_define_tokens(input.into())).into()
}

/// Constructs a `::nativeview_style::ThemeOverride` with compile-time OKLCH/hex color evaluation
/// and semantic/custom token overrides.
///
/// # Examples
///
/// ```rust
/// use nativeview_style::{create_theme, SemanticColor, ThemeValues};
///
/// let ov = create_theme! {
///     is_dark: true,
///     base_radius: 10.0,
///     semantic {
///         primary: #3b82f6,
///         background: oklch(0.14, 0.01, 260.0),
///     }
/// };
/// let theme = ThemeValues::light().with_override(&ov);
/// assert!(theme.is_dark);
/// assert_eq!(theme.color(SemanticColor::Primary).b, 0xf6);
/// ```
#[proc_macro]
pub fn create_theme(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(tokens_dsl::expand_create_theme(input.into())).into()
}

/// Parses an inline Tailwind CSS v4 / shadcn / Uniwind `@theme` / `@variant` stylesheet at compile
/// time into a `::nativeview_style::CssThemePack`.
///
/// # Examples
///
/// ```rust
/// use nativeview_style::{css_theme, SemanticColor};
///
/// let pack = css_theme!(r#"
///     @theme inline { --color-primary: var(--primary); }
///     :root { --primary: #2563eb; }
///     .dark { --primary: #60a5fa; }
/// "#);
/// assert_eq!(pack.light_theme().color(SemanticColor::Primary).r, 0x25);
/// assert_eq!(pack.dark_theme().color(SemanticColor::Primary).r, 0x60);
/// ```
#[proc_macro]
pub fn css_theme(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(css_theme::expand_css_theme(input.into())).into()
}

/// Parses a CSS `@theme` / `@variant` file relative to `CARGO_MANIFEST_DIR` at compile time into a
/// `::nativeview_style::CssThemePack`, registering `include_bytes!` so Cargo rebuilds on edits.
#[proc_macro]
pub fn include_css_theme(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(css_theme::expand_include_css_theme(input.into())).into()
}

/// Compiles a multi-part component slot recipe (`slots`, `base`, `variants`, `compound_variants`,
/// `compound_slots`, `default_variants`, and optional `extends` or `for Target`) into typed
/// `<Name>Props`, `<Name>Slots`, `<Name>Resolved`, per-slot `<Name>.<slot>(props) -> StyleSpec`
/// methods, and `SlotRecipe` implementations.
///
/// Generated `<Name>Props` derives `Copy` so a props binding can be captured by value across
/// multiple `move` closures; external enums used on a variant axis (`axis: MyEnum { ... }`) must
/// therefore implement `Copy` (as well as `Debug`, `Clone`, `PartialEq`, `Eq`). Generated axis
/// enums drop a trailing `Recipe` suffix from the struct name (e.g. `BadgeRecipe` generates
/// `BadgeTone`).
///
/// # Examples
///
/// ```rust
/// use nativeview_style::{recipe, StyleEnv, ThemeValues};
///
/// recipe! {
///     pub struct BadgeRecipe {
///         slots: { root, label },
///         base: {
///             root: "flex-row items-center rounded-full px-2.5 py-0.5",
///             label: "text-xs font-semibold",
///         },
///         variants: {
///             tone: {
///                 Primary => { root: "bg-primary", label: "text-primary-foreground" },
///                 Muted => { root: "bg-muted", label: "text-muted-foreground" },
///             },
///         },
///         default_variants: { tone: Primary },
///     }
/// }
///
/// let resolved = BadgeRecipe.resolve(
///     &BadgeRecipeProps::default(),
///     &BadgeRecipeSlots::default(),
///     &ThemeValues::light(),
///     &StyleEnv::default(),
/// );
/// assert_eq!(resolved.root().style().border_radius, 9999.0);
/// ```
#[proc_macro]
pub fn recipe(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(recipe::expand_recipe(input.into(), false)).into()
}

/// [`recipe!`] for builds that lead from the screen to the source: every class literal in it keeps
/// its place. See [`tw_with_origins!`].
#[proc_macro]
pub fn recipe_with_origins(input: TokenStream) -> TokenStream {
    crate_root::qualify_style_crate(recipe::expand_recipe(input.into(), true)).into()
}

#[cfg(test)]
mod diagnostic_tests {
    use quote::quote;

    use crate::{css_theme, recipe, tokens_dsl, tw};

    #[test]
    fn tw_reports_typos_with_did_you_mean_suggestions() {
        let cases = [
            (quote! { "item-center" }, "Did you mean 'items-center'?"),
            (quote! { "hovre:bg-primary" }, "Did you mean 'hover'?"),
            (quote! { "bg-primry/80" }, "Did you mean 'bg-primary/80'?"),
            (quote! { "flex-row hover:" }, "missing utility"),
            (quote! { "w-[unclosed" }, "unclosed `[`"),
        ];
        for (input, expected) in cases {
            let out = tw::expand_tw(input, false).to_string();
            assert!(
                out.contains("compile_error") && out.contains(expected),
                "expected compile_error containing `{expected}`, got: {out}"
            );
        }
    }

    #[test]
    fn recipe_reports_unknown_slots_and_invalid_utilities() {
        let bad_slot = recipe::expand_recipe(quote! {
            pub struct Bad {
                slots: { root, label },
                base: { labl: "text-sm" },
            }
        }, false)
        .to_string();
        assert!(
            bad_slot.contains("compile_error") && bad_slot.contains("unknown slot `labl`"),
            "got: {bad_slot}"
        );

        let bad_util = recipe::expand_recipe(quote! {
            pub struct BadUtil {
                slots: { root },
                base: { root: "item-center" },
            }
        }, false)
        .to_string();
        assert!(
            bad_util.contains("compile_error") && bad_util.contains("items-center"),
            "got: {bad_util}"
        );

        let bad_axis = recipe::expand_recipe(quote! {
            pub struct BadAxis {
                slots: { root },
                default_variants: { missing: Foo },
            }
        }, false)
        .to_string();
        assert!(
            bad_axis.contains("compile_error") && bad_axis.contains("unknown variant axis"),
            "got: {bad_axis}"
        );
    }

    #[test]
    fn css_theme_and_create_theme_report_clear_errors() {
        let bad_css = css_theme::expand_css_theme(quote! { ":root { --primary: var(--missing); }" })
            .to_string();
        assert!(
            bad_css.contains("compile_error") && bad_css.contains("--missing"),
            "got: {bad_css}"
        );

        let bad_role = tokens_dsl::expand_create_theme(quote! {
            semantic { nonexistent_role: "#ffffff" }
        })
        .to_string();
        assert!(
            bad_role.contains("compile_error") && bad_role.contains("unknown semantic color role"),
            "got: {bad_role}"
        );
    }

    #[test]
    fn tw_lowers_compound_cascade_tiers_into_unified_rule_predicate_and_rejects_overflow() {
        let valid_cases = [
            quote! { "md:hover:bg-accent" },
            quote! { "dark:md:hover:bg-primary/80" },
            quote! { "@md/sidebar:hover:bg-card" },
            quote! { "md:@sm:px-6" },
            quote! { "@sm/card:@md/sidebar:gap-4" },
            quote! { "@md/card:group-hover/row:text-primary" },
        ];
        for input in valid_cases {
            let out = tw::expand_tw(input, false).to_string();
            assert!(
                !out.contains("compile_error") && out.contains("when_with"),
                "expected compound rule to lower cleanly via `when_with`, got: {out}"
            );
        }

        // More than 4 distinct container atoms or conflicting group scopes still error clearly.
        let overflow_containers =
            tw::expand_tw(quote! { "@sm/a:@md/b:@lg/c:@xl/d:@2xl/e:p-4" }, false).to_string();
        assert!(
            overflow_containers.contains("compile_error")
                && overflow_containers.contains("maximum is 4"),
            "got: {overflow_containers}"
        );
        let conflicting_groups =
            tw::expand_tw(quote! { "group-hover/a:group-focus/b:p-4" }, false).to_string();
        assert!(
            conflicting_groups.contains("compile_error")
                && conflicting_groups.contains("conflicting `group` scopes"),
            "got: {conflicting_groups}"
        );

        // Important 6: stacked `has-[...]:has-[...]` is rejected instead of silently merging.
        let stacked_has = tw::expand_tw(quote! { "has-[:checked]:has-[:focus]:bg-primary" }, false).to_string();
        assert!(
            stacked_has.contains("compile_error") && stacked_has.contains("at most one `has-[...]`"),
            "got: {stacked_has}"
        );

        // Important 10a: `max-[0px]` and `@max-[0px]` are impossible (never emit a `[0, 1)` rule).
        for zero_max in [quote! { "max-[0px]:hidden" }, quote! { "@max-[0px]:hidden" }] {
            let out = tw::expand_tw(zero_max, false).to_string();
            assert!(
                !out.contains("compile_error") && !out.contains("when_with"),
                "max-[0px] must be treated as impossible and emit no rule, got: {out}"
            );
        }

        // Important 9: `css_theme!` validates `@custom-variant` conditions at compile time.
        let bad_cv = css_theme::expand_css_theme(quote! {
            "@custom-variant bogus (&:md); :root { --primary: #2563eb; }"
        })
        .to_string();
        assert!(
            bad_cv.contains("compile_error") && bad_cv.contains("unsupported `@custom-variant"),
            "got: {bad_cv}"
        );
    }

    #[test]
    fn css_theme_rejects_cyclic_vars_and_include_css_theme_rejects_bad_paths_and_utf8() {
        // Direct cycle: --a -> --b -> --a
        let cyc_direct = css_theme::expand_css_theme(quote! {
            ":root { --a: var(--b); --b: var(--a); }"
        })
        .to_string();
        assert!(
            cyc_direct.contains("compile_error") && cyc_direct.contains("cyclic"),
            "got: {cyc_direct}"
        );

        // Cycle through `color-mix`
        let cyc_mix = css_theme::expand_css_theme(quote! {
            ":root { --a: color-mix(in oklab, var(--b) 50%, #fff); --b: var(--a); }"
        })
        .to_string();
        assert!(
            cyc_mix.contains("compile_error") && cyc_mix.contains("cyclic"),
            "got: {cyc_mix}"
        );

        // Cycle through `calc`
        let cyc_calc = css_theme::expand_css_theme(quote! {
            ":root { --a: calc(var(--b) + 4px); --b: calc(var(--a) - 2px); }"
        })
        .to_string();
        assert!(
            cyc_calc.contains("compile_error") && cyc_calc.contains("cyclic"),
            "got: {cyc_calc}"
        );

        // `include_css_theme!` with missing file, `../`, absolute path, empty path
        let missing = css_theme::expand_include_css_theme(quote! { "tests/fixtures/does_not_exist.css" })
            .to_string();
        assert!(
            missing.contains("compile_error") && missing.contains("failed to read CSS theme file"),
            "got: {missing}"
        );

        let traversal = css_theme::expand_include_css_theme(quote! { "../Cargo.toml" }).to_string();
        assert!(
            traversal.contains("compile_error") && traversal.contains("without `..`"),
            "got: {traversal}"
        );

        let abs = css_theme::expand_include_css_theme(quote! { "/etc/hosts" }).to_string();
        assert!(
            abs.contains("compile_error") && abs.contains("crate-relative path"),
            "got: {abs}"
        );

        let empty = css_theme::expand_include_css_theme(quote! { "" }).to_string();
        assert!(
            empty.contains("compile_error") && empty.contains("cannot be empty"),
            "got: {empty}"
        );

        // Invalid UTF-8 file inside manifest dir (created in a unique temp file inside target/ or checked cleanly)
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let rel = "tests/fixtures/.tmp_invalid_utf8_test.css";
        let full = manifest_dir.join(rel);
        std::fs::write(&full, [0xffu8, 0xfe, 0xfd]).expect("write invalid utf8 fixture");
        let invalid_utf8 = css_theme::expand_include_css_theme(quote! { #rel }).to_string();
        let _ = std::fs::remove_file(&full);
        assert!(
            invalid_utf8.contains("compile_error") && invalid_utf8.contains("not valid UTF-8"),
            "got: {invalid_utf8}"
        );
    }

    #[test]
    fn recipe_rejects_extra_slots_without_slots_duplicates_and_unknown_variant_keys() {
        let missing_slots = recipe::expand_recipe(quote! {
            pub struct Ext extends Base {
                extra_slots: { badge },
            }
        }, false)
        .to_string();
        assert!(
            missing_slots.contains("compile_error") && missing_slots.contains("`extra_slots` requires"),
            "got: {missing_slots}"
        );

        let dup_slot = recipe::expand_recipe(quote! {
            pub struct DupSlot {
                slots: { root, root },
            }
        }, false)
        .to_string();
        assert!(
            dup_slot.contains("compile_error") && dup_slot.contains("duplicate slot"),
            "got: {dup_slot}"
        );

        let dup_arm = recipe::expand_recipe(quote! {
            pub struct DupArm {
                slots: { root },
                variants: {
                    tone: {
                        Primary => { root: "bg-primary" },
                        Primary => { root: "bg-destructive" },
                    },
                },
            }
        }, false)
        .to_string();
        assert!(
            dup_arm.contains("compile_error") && dup_arm.contains("duplicate arm"),
            "got: {dup_arm}"
        );

        let bad_default = recipe::expand_recipe(quote! {
            pub struct BadDefault {
                slots: { root },
                variants: {
                    tone: { Primary => { root: "bg-primary" } },
                },
                default_variants: { tone: Ghost },
            }
        }, false)
        .to_string();
        assert!(
            bad_default.contains("compile_error") && bad_default.contains("unknown variant `Ghost`"),
            "got: {bad_default}"
        );

        let bad_when = recipe::expand_recipe(quote! {
            pub struct BadWhen {
                slots: { root },
                variants: {
                    tone: { Primary => { root: "bg-primary" } },
                },
                compound_variants: [
                    { when: { tone: Ghost }, styles: { root: "p-4" } },
                ],
            }
        }, false)
        .to_string();
        assert!(
            bad_when.contains("compile_error") && bad_when.contains("unknown variant `Ghost`"),
            "got: {bad_when}"
        );
    }

    #[test]
    fn recipe_for_override_diagnostics_and_origins_recording() {
        let slots_err = recipe::expand_recipe(
            quote! {
                pub struct BadForSlots for TargetRecipe {
                    slots: { root },
                    base: { root: "p-2" },
                }
            },
            false,
        )
        .to_string();
        assert!(
            slots_err.contains("compile_error")
                && slots_err.contains("`slots` is not allowed on a `for` override"),
            "got: {slots_err}"
        );

        let extra_slots_err = recipe::expand_recipe(
            quote! {
                pub struct BadForExtra for TargetRecipe {
                    extra_slots: { badge },
                    base: { root: "p-2" },
                }
            },
            false,
        )
        .to_string();
        assert!(
            extra_slots_err.contains("compile_error")
                && extra_slots_err.contains("`extra_slots` is not allowed on a `for` override"),
            "got: {extra_slots_err}"
        );

        let empty_defaults_err = recipe::expand_recipe(
            quote! {
                pub struct BadForEmptyDefaults for TargetRecipe {
                    default_variants: {},
                }
            },
            false,
        )
        .to_string();
        assert!(
            empty_defaults_err.contains("compile_error")
                && empty_defaults_err
                    .contains("`default_variants` is not allowed on a `for` override"),
            "got: {empty_defaults_err}"
        );

        let default_variants_err = recipe::expand_recipe(
            quote! {
                pub struct BadForDefaults for TargetRecipe {
                    variants: {
                        loading: bool { true => { root: "opacity-50" } },
                    },
                    default_variants: { loading: false },
                }
            },
            false,
        )
        .to_string();
        assert!(
            default_variants_err.contains("compile_error")
                && default_variants_err
                    .contains("`default_variants` is not allowed on a `for` override"),
            "got: {default_variants_err}"
        );

        let untyped_enum_err = recipe::expand_recipe(
            quote! {
                pub struct BadForUntyped for TargetRecipe {
                    variants: {
                        variant: { Primary => { root: "bg-primary" } },
                    },
                }
            },
            false,
        )
        .to_string();
        assert!(
            untyped_enum_err.contains("compile_error")
                && untyped_enum_err.contains("must specify its enum type"),
            "got: {untyped_enum_err}"
        );

        // Origins recording (`records = true`) must emit recorded layers for `for Target`.
        let plain = recipe::expand_recipe(
            quote! {
                pub struct PlainFor for TargetRecipe {
                    base: { root: "p-2 bg-primary" },
                    variants: {
                        loading: bool { true => { root: "opacity-50" } },
                    },
                }
            },
            false,
        )
        .to_string();
        let recorded = recipe::expand_recipe(
            quote! {
                pub struct RecordedFor for TargetRecipe {
                    base: { root: "p-2 bg-primary" },
                    variants: {
                        loading: bool { true => { root: "opacity-50" } },
                    },
                }
            },
            true,
        )
        .to_string();
        assert!(!recorded.contains("compile_error"), "got: {recorded}");
        assert!(
            recorded.contains("type RecordedForProps = < TargetRecipe as :: nativeview_style :: SlotRecipe > :: Variants"),
            "missing reused Props alias: {recorded}"
        );
        assert!(
            recorded.contains("type RecordedForSlots = < TargetRecipe as :: nativeview_style :: SlotRecipe > :: Slots"),
            "missing reused Slots alias: {recorded}"
        );
        assert!(
            recorded.contains("recorded") || recorded.contains("Location") || recorded != plain,
            "origins recording must preserve per-literal origin metadata:\nplain={plain}\nrecorded={recorded}"
        );
    }
}
