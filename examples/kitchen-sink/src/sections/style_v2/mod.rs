//! Style IR v2 interactive showcase section covering all five pillars:
//! 1. Compound selectors, named `group/` & `peer/`, `data-[*]`, bounded `has-[*]`, conditional
//!    motion variants, and zero-alloc `.rodata` `ConstPackedStyle` `tw!` switching.
//! 2. Multi-axis 2D theming (`Skin × Polarity × TenantBrand`), switch-frame transition snap, and
//!    relative `oklch(from ...)` color derivation.
//! 3. Layout expressions (`calc()` / `clamp()`, viewport/intrinsic units) and CSS Grid Level 2
//!    `auto-fit` + `grid-rows-subgrid`.
//! 4. Composable corners (`rounded-*` + `corner-*`), per-side borders, decoupled rings & outlines,
//!    and `divide-*` with dynamic `NOT_FIRST_CHILD` updates.
//! 5. Skew transforms, conic gradients, 5 text decoration styles, blend modes, and alpha/luminance
//!    masks.

mod borders_rings_card;
mod layout_grid_card;
mod paint_effects_card;
mod selectors_motion_card;
mod theming_card;

use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::SectionHeader;
use crate::shell::AppHandle;
use crate::state::GallerySection;

use borders_rings_card::BordersRingsCard;
use layout_grid_card::LayoutGridCard;
use paint_effects_card::PaintEffectsCard;
use selectors_motion_card::SelectorsMotionCard;
use theming_card::ThemingCard;

#[component]
pub fn StyleV2Section(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        Node(
            test_id: "section-style-v2",
            class: "w-full flex-col gap-4",
        ) {
            SectionHeader(
                title: move || copy("Style IR v2", pseudo()),
                subtitle: move || copy(
                    "Compound selectors, conditional motion, 2D Skin × Polarity × TenantBrand theming, calc() & Grid subgrid, composable borders/rings/dividers, and conic/blend/mask paint effects.",
                    pseudo(),
                ),
                tag: format!("{} Pillars", GallerySection::StyleV2.badge_count()),
            )

            SelectorsMotionCard(pseudo: pseudo)
            ThemingCard(pseudo: pseudo)
            LayoutGridCard(pseudo: pseudo)
            BordersRingsCard(pseudo: pseudo)
            PaintEffectsCard(pseudo: pseudo)
        }
    }
}
