//! Resolving a tuned recipe allocates nothing once its styles are cached.

use nativeview_style::{StyleEnv, ThemeStyleCache};

use super::super::*;
use crate::theme::{PlatformLook, Polarity, Skin, Theme};

const ALL_SKINS: [Skin; 4] = [Skin::Precision, Skin::Shadcn, Skin::Editorial, Skin::Soft];
const ALL_LOOKS: [PlatformLook; 2] = [PlatformLook::Auto, PlatformLook::Terminal];

#[test]
fn tuned_recipes_resolve_with_zero_allocations_in_steady_state() {
    use nativeview_test_support::count_allocs;
    use std::hint::black_box;

    let cache = ThemeStyleCache::new();
    let env = StyleEnv::default();

    for skin in ALL_SKINS {
        for look in ALL_LOOKS {
            let rt = RecipeTheme::for_skin_and_look(skin, look);
            let tv = Theme::preset(Polarity::Light, skin)
                .with_platform_look(look)
                .to_theme_values();

            // Warm up caches once.
            let _ = rt
                .resolve_button(&ButtonRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_icon_button(&IconButtonRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_badge(&BadgeRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_card(&CardRecipeProps::default())
                .root
                .resolve_cached(&cache, &tv, &env);
            let _ = rt
                .resolve_input(&InputRecipeProps::default())
                .field
                .resolve_cached(&cache, &tv, &env);

            let ((), allocs) = count_allocs(|| {
                for _ in 0..50 {
                    black_box(
                        rt.resolve_button(&ButtonRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_icon_button(&IconButtonRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_badge(&BadgeRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_card(&CardRecipeProps::default())
                            .root
                            .resolve_cached(&cache, &tv, &env),
                    );
                    black_box(
                        rt.resolve_input(&InputRecipeProps::default())
                            .field
                            .resolve_cached(&cache, &tv, &env),
                    );
                }
            });
            assert_eq!(
                allocs, 0,
                "steady-state tuned recipe resolution for ({skin:?}, {look:?}) allocated {allocs} times"
            );
        }
    }
}
