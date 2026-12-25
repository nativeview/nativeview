//! Exhaustive verification that every tuned recipe's declarative `skin` and `terminal` axes match
//! [`RecipeTheme::for_skin_and_look`] across all 4 skins, both terminal modes, and all prop
//! combinations, plus `recipe! ... for Target` override and zero-allocation proofs.

use nativeview_style::{recipe, SlotRecipe, StyleEnv, StyleSpec, ThemeStyleCache};

use super::*;
use crate::components::{BadgeVariant, ButtonSize, ButtonVariant, CardVariant};
use crate::theme::{PlatformLook, Polarity, Skin, Theme};

fn resolve(spec: &StyleSpec, tv: &nativeview_style::ThemeValues) -> nativeview_style::TypedStyle {
    spec.resolve(tv, &StyleEnv::default())
}

const ALL_SKINS: [Skin; 4] = [Skin::Precision, Skin::Shadcn, Skin::Editorial, Skin::Soft];
const ALL_LOOKS: [(PlatformLook, bool); 2] =
    [(PlatformLook::Auto, false), (PlatformLook::Terminal, true)];

#[test]
fn declarative_skin_and_terminal_axes_match_recipe_theme_across_all_combos() {
    for skin in ALL_SKINS {
        for (look, terminal) in ALL_LOOKS {
            let tv = Theme::preset(Polarity::Dark, skin)
                .with_platform_look(look)
                .to_theme_values();
            let rt = RecipeTheme::for_skin_and_look(skin, look);

            // ButtonRecipe & IconButtonRecipe across all variants, sizes, loading, disabled.
            for variant in [
                ButtonVariant::Primary,
                ButtonVariant::Destructive,
                ButtonVariant::Secondary,
                ButtonVariant::Outline,
                ButtonVariant::Ghost,
                ButtonVariant::Glass,
            ] {
                for size in [ButtonSize::Sm, ButtonSize::Md, ButtonSize::Lg] {
                    for loading in [false, true] {
                        for disabled in [false, true] {
                            let base_p = ButtonRecipeProps {
                                variant,
                                size,
                                loading,
                                disabled,
                                ..ButtonRecipeProps::default()
                            };
                            let direct_p = ButtonRecipeProps {
                                skin,
                                terminal,
                                ..base_p.clone()
                            };
                            let via_rt = rt.resolve_button(&base_p);
                            let via_rec = ButtonRecipe.resolve_slots(&direct_p);
                            assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                            assert_eq!(resolve(&via_rt.label, &tv), resolve(&via_rec.label, &tv));
                            assert_eq!(resolve(&via_rt.icon, &tv), resolve(&via_rec.icon, &tv));
                            assert_eq!(resolve(&via_rt.spinner, &tv), resolve(&via_rec.spinner, &tv));

                            let ib_base = IconButtonRecipeProps {
                                variant,
                                size,
                                loading,
                                disabled,
                                ..IconButtonRecipeProps::default()
                            };
                            let ib_direct = IconButtonRecipeProps {
                                skin,
                                terminal,
                                ..ib_base.clone()
                            };
                            let ib_rt = rt.resolve_icon_button(&ib_base);
                            let ib_rec = IconButtonRecipe.resolve_slots(&ib_direct);
                            assert_eq!(resolve(&ib_rt.root, &tv), resolve(&ib_rec.root, &tv));
                            assert_eq!(resolve(&ib_rt.icon, &tv), resolve(&ib_rec.icon, &tv));
                            assert_eq!(resolve(&ib_rt.spinner, &tv), resolve(&ib_rec.spinner, &tv));
                        }
                    }
                }
            }

            // BadgeRecipe across all variants and subtle.
            for variant in [
                BadgeVariant::Neutral,
                BadgeVariant::Accent,
                BadgeVariant::Success,
                BadgeVariant::Warning,
                BadgeVariant::Danger,
                BadgeVariant::Hairline,
            ] {
                for subtle in [false, true] {
                    let base_p = BadgeRecipeProps {
                        variant,
                        subtle,
                        ..BadgeRecipeProps::default()
                    };
                    let direct_p = BadgeRecipeProps {
                        skin,
                        terminal,
                        ..base_p.clone()
                    };
                    let via_rt = rt.resolve_badge(&base_p);
                    let via_rec = BadgeRecipe.resolve_slots(&direct_p);
                    assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                    assert_eq!(resolve(&via_rt.label, &tv), resolve(&via_rec.label, &tv));
                }
            }

            // CardRecipe across all variants.
            for variant in [CardVariant::Elevated, CardVariant::Outlined, CardVariant::Subtle] {
                let base_p = CardRecipeProps {
                    variant,
                    ..CardRecipeProps::default()
                };
                let direct_p = CardRecipeProps {
                    skin,
                    terminal,
                    ..base_p.clone()
                };
                let via_rt = rt.resolve_card(&base_p);
                let via_rec = CardRecipe.resolve_slots(&direct_p);
                assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                assert_eq!(resolve(&via_rt.header, &tv), resolve(&via_rec.header, &tv));
                assert_eq!(resolve(&via_rt.content, &tv), resolve(&via_rec.content, &tv));
                assert_eq!(resolve(&via_rt.footer, &tv), resolve(&via_rec.footer, &tv));
            }

            // InputRecipe across all 16 bool combos.
            for mask in 0u8..16 {
                let base_p = InputRecipeProps {
                    invalid: (mask & 1) != 0,
                    disabled: (mask & 2) != 0,
                    read_only: (mask & 4) != 0,
                    multiline: (mask & 8) != 0,
                    ..InputRecipeProps::default()
                };
                let direct_p = InputRecipeProps {
                    skin,
                    terminal,
                    ..base_p.clone()
                };
                let via_rt = rt.resolve_input(&base_p);
                let via_rec = InputRecipe.resolve_slots(&direct_p);
                assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                assert_eq!(resolve(&via_rt.label, &tv), resolve(&via_rec.label, &tv));
                assert_eq!(resolve(&via_rt.field, &tv), resolve(&via_rec.field, &tv));
                assert_eq!(resolve(&via_rt.helper, &tv), resolve(&via_rec.helper, &tv));
                assert_eq!(resolve(&via_rt.error, &tv), resolve(&via_rec.error, &tv));
            }

            #[cfg(feature = "overlays")]
            {
                for open in [false, true] {
                    let base_p = PopoverRecipeProps {
                        open,
                        ..PopoverRecipeProps::default()
                    };
                    let direct_p = PopoverRecipeProps {
                        skin,
                        terminal,
                        ..base_p.clone()
                    };
                    let via_rt = rt.resolve_popover(&base_p);
                    let via_rec = PopoverRecipe.resolve_slots(&direct_p);
                    assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                    assert_eq!(resolve(&via_rt.trigger, &tv), resolve(&via_rec.trigger, &tv));
                    assert_eq!(resolve(&via_rt.content, &tv), resolve(&via_rec.content, &tv));
                }

                for mask in 0u8..128 {
                    let base_p = SelectRecipeProps {
                        open: (mask & 1) != 0,
                        invalid: (mask & 2) != 0,
                        disabled: (mask & 4) != 0,
                        placeholder: (mask & 8) != 0,
                        highlighted: (mask & 16) != 0,
                        selected: (mask & 32) != 0,
                        option_disabled: (mask & 64) != 0,
                        ..SelectRecipeProps::default()
                    };
                    let direct_p = SelectRecipeProps {
                        skin,
                        terminal,
                        ..base_p.clone()
                    };
                    let via_rt = rt.resolve_select(&base_p);
                    let via_rec = SelectRecipe.resolve_slots(&direct_p);
                    assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                    assert_eq!(resolve(&via_rt.trigger, &tv), resolve(&via_rec.trigger, &tv));
                    assert_eq!(resolve(&via_rt.popover, &tv), resolve(&via_rec.popover, &tv));
                    assert_eq!(resolve(&via_rt.option, &tv), resolve(&via_rec.option, &tv));
                    assert_eq!(
                        resolve(&via_rt.option_label, &tv),
                        resolve(&via_rec.option_label, &tv)
                    );
                    assert_eq!(resolve(&via_rt.indicator, &tv), resolve(&via_rec.indicator, &tv));
                }

                for mask in 0u8..16 {
                    let base_p = ComboboxRecipeProps {
                        disabled: (mask & 1) != 0,
                        highlighted: (mask & 2) != 0,
                        selected: (mask & 4) != 0,
                        option_disabled: (mask & 8) != 0,
                        ..ComboboxRecipeProps::default()
                    };
                    let direct_p = ComboboxRecipeProps {
                        skin,
                        terminal,
                        ..base_p.clone()
                    };
                    let via_rt = rt.resolve_combobox(&base_p);
                    let via_rec = ComboboxRecipe.resolve_slots(&direct_p);
                    assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                    assert_eq!(resolve(&via_rt.input, &tv), resolve(&via_rec.input, &tv));
                    assert_eq!(resolve(&via_rt.popover, &tv), resolve(&via_rec.popover, &tv));
                    assert_eq!(resolve(&via_rt.option, &tv), resolve(&via_rec.option, &tv));
                    assert_eq!(
                        resolve(&via_rt.option_label, &tv),
                        resolve(&via_rec.option_label, &tv)
                    );
                    assert_eq!(resolve(&via_rt.empty, &tv), resolve(&via_rec.empty, &tv));
                }

                for mask in 0u8..16 {
                    let base_p = DropdownMenuRecipeProps {
                        open: (mask & 1) != 0,
                        active: (mask & 2) != 0,
                        destructive: (mask & 4) != 0,
                        disabled: (mask & 8) != 0,
                        ..DropdownMenuRecipeProps::default()
                    };
                    let direct_p = DropdownMenuRecipeProps {
                        skin,
                        terminal,
                        ..base_p.clone()
                    };
                    let via_rt = rt.resolve_dropdown_menu(&base_p);
                    let via_rec = DropdownMenuRecipe.resolve_slots(&direct_p);
                    assert_eq!(resolve(&via_rt.root, &tv), resolve(&via_rec.root, &tv));
                    assert_eq!(resolve(&via_rt.trigger, &tv), resolve(&via_rec.trigger, &tv));
                    assert_eq!(resolve(&via_rt.content, &tv), resolve(&via_rec.content, &tv));
                    assert_eq!(resolve(&via_rt.item, &tv), resolve(&via_rec.item, &tv));
                    assert_eq!(
                        resolve(&via_rt.item_label, &tv),
                        resolve(&via_rec.item_label, &tv)
                    );
                }

                for mask in 0u8..8 {
                    let base_p = ContextMenuRecipeProps {
                        active: (mask & 1) != 0,
                        destructive: (mask & 2) != 0,
                        disabled: (mask & 4) != 0,
                        ..ContextMenuRecipeProps::default()
                    };
                    let direct_p = ContextMenuRecipeProps {
                        skin,
                        terminal,
                        ..base_p.clone()
                    };
                    let via_rt = rt.resolve_context_menu(&base_p);
                    let via_rec = ContextMenuRecipe.resolve_slots(&direct_p);
                    assert_eq!(resolve(&via_rt.content, &tv), resolve(&via_rec.content, &tv));
                    assert_eq!(resolve(&via_rt.item, &tv), resolve(&via_rec.item, &tv));
                    assert_eq!(
                        resolve(&via_rt.item_label, &tv),
                        resolve(&via_rec.item_label, &tv)
                    );
                }
            }
        }
    }
}

recipe! {
    struct SquareButtonOverride for ButtonRecipe {
        base: {
            root: "flex flex-row items-center justify-center rounded-none px-3 py-1",
            label: "font-medium",
        },
        variants: {
            variant: crate::ButtonVariant {
                Primary => { root: "bg-primary", label: "text-primary-foreground" },
                Ghost => { root: "bg-transparent", label: "text-foreground" },
            },
        },
    }
}

#[test]
fn recipe_for_override_installs_cleanly_in_recipe_theme() {
    let tv = Theme::DARK.to_theme_values();
    let rt = RecipeTheme::for_skin(Skin::Soft).with_button_recipe(SquareButtonOverride);
    let slots = rt.resolve_button(&ButtonRecipeProps::default());
    let root = resolve(&slots.root, &tv);
    assert_eq!(root.style().border_radius, 0.0, "override removes Soft pill radius");
    assert_eq!(root.style().border_width, 0.0, "override removes ButtonRecipe base border");
    assert!(slots.icon.is_empty(), "untouched icon slot stays empty");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn tuned_recipes_resolve_with_zero_allocations_in_steady_state() {
    use std::hint::black_box;
    use nativeview_test_support::count_allocs;

    let cache = ThemeStyleCache::new();
    let env = StyleEnv::default();

    for skin in ALL_SKINS {
        for (look, _) in ALL_LOOKS {
            let rt = RecipeTheme::for_skin_and_look(skin, look);
            let tv = Theme::preset(Polarity::Light, skin)
                .with_platform_look(look)
                .to_theme_values();

            // Warm up caches once.
            let _ = rt.resolve_button(&ButtonRecipeProps::default()).root.resolve_cached(&cache, &tv, &env);
            let _ = rt.resolve_icon_button(&IconButtonRecipeProps::default()).root.resolve_cached(&cache, &tv, &env);
            let _ = rt.resolve_badge(&BadgeRecipeProps::default()).root.resolve_cached(&cache, &tv, &env);
            let _ = rt.resolve_card(&CardRecipeProps::default()).root.resolve_cached(&cache, &tv, &env);
            let _ = rt.resolve_input(&InputRecipeProps::default()).field.resolve_cached(&cache, &tv, &env);

            let ((), allocs) = count_allocs(|| {
                for _ in 0..50 {
                    black_box(rt.resolve_button(&ButtonRecipeProps::default()).root.resolve_cached(&cache, &tv, &env));
                    black_box(rt.resolve_icon_button(&IconButtonRecipeProps::default()).root.resolve_cached(&cache, &tv, &env));
                    black_box(rt.resolve_badge(&BadgeRecipeProps::default()).root.resolve_cached(&cache, &tv, &env));
                    black_box(rt.resolve_card(&CardRecipeProps::default()).root.resolve_cached(&cache, &tv, &env));
                    black_box(rt.resolve_input(&InputRecipeProps::default()).field.resolve_cached(&cache, &tv, &env));
                }
            });
            assert_eq!(
                allocs, 0,
                "steady-state tuned recipe resolution for ({skin:?}, {look:?}) allocated {allocs} times"
            );
        }
    }
}
