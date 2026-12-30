//! Recipes installed over a built-in one get the axes of the active `RecipeTheme`.

use nativeview_style::{SemanticRadius, recipe};

use super::super::*;
use super::{rad, resolve};
use crate::theme::{PlatformLook, Polarity, Skin, Theme};

recipe! {
    struct SkinAwareButtonOverride for ButtonRecipe {
        base: {
            root: "flex flex-row items-center justify-center rounded-md px-3 py-1",
            label: "font-medium",
        },
        variants: {
            variant: crate::ButtonVariant {
                Primary => { root: "bg-primary", label: "text-primary-foreground" },
                Ghost => { root: "bg-transparent", label: "text-foreground" },
            },
            skin: crate::Skin {
                Editorial => {},
                Soft => {},
            },
            terminal: bool {
                false => {},
                true => { root: "rounded-none px-1" },
            },
        },
        compound_variants: [
            {
                when: { skin: Soft, terminal: false },
                styles: { root: "rounded-full" },
            },
            {
                when: { skin: Editorial, terminal: false },
                styles: { root: "rounded-xs" },
            },
        ],
    }
}

/// Regression test for H1: recipes installed via `RecipeTheme::with_*_recipe` must receive the
/// active `skin` and `terminal` axes from `RecipeTheme` before resolution.
#[test]
fn installed_recipe_for_override_receives_skin_and_terminal_axes() {
    let tv_soft = Theme::preset(Polarity::Light, Skin::Soft).to_theme_values();
    let tv_edit = Theme::preset(Polarity::Light, Skin::Editorial).to_theme_values();
    let tv_term = Theme::preset(Polarity::Dark, Skin::Soft)
        .with_platform_look(PlatformLook::Terminal)
        .to_theme_values();

    let soft_rt = RecipeTheme::for_skin(Skin::Soft).with_button_recipe(SkinAwareButtonOverride);
    let soft_slots = soft_rt.resolve_button(&ButtonRecipeProps::default());
    let soft_root = resolve(&soft_slots.root, &tv_soft);
    assert_eq!(
        soft_root.style().border_radius,
        9999.0,
        "installed override must receive Skin::Soft from RecipeTheme"
    );
    assert_eq!(
        soft_root.style().border_width,
        0.0,
        "for-override still strips ButtonRecipe's base border"
    );
    assert!(
        soft_slots.icon.is_empty(),
        "untouched icon slot stays empty"
    );

    let edit_rt =
        RecipeTheme::for_skin(Skin::Editorial).with_button_recipe(SkinAwareButtonOverride);
    let edit_root = resolve(
        &edit_rt.resolve_button(&ButtonRecipeProps::default()).root,
        &tv_edit,
    );
    assert_eq!(
        edit_root.style().border_radius,
        rad(&tv_edit, SemanticRadius::Xs),
        "installed override must receive Skin::Editorial from RecipeTheme"
    );

    let term_rt = RecipeTheme::for_skin_and_look(Skin::Soft, PlatformLook::Terminal)
        .with_button_recipe(SkinAwareButtonOverride);
    let term_root = resolve(
        &term_rt.resolve_button(&ButtonRecipeProps::default()).root,
        &tv_term,
    );
    assert_eq!(
        term_root.style().border_radius,
        0.0,
        "installed override must receive terminal=true from RecipeTheme"
    );
}
