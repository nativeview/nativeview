//! Non-tautological verification of every tuned recipe's declarative `skin` and `terminal` axes
//! across all 4 skins, both terminal modes, and high-contrast polarities, plus `recipe! ... for
//! Target` override skin propagation (`with_*_recipe`) and zero-allocation proofs.

mod axes;
mod badge_and_tabs;
#[cfg(feature = "overlays")]
mod concentric_overlays;
mod overrides;
#[cfg(not(target_arch = "wasm32"))]
mod zero_alloc;

use nativeview_abi::ColorRgba;
use nativeview_style::{
    SemanticColor, SemanticRadius, StyleEnv, StyleSpec, ThemeValues, TypedStyle,
};

fn resolve(spec: &StyleSpec, tv: &ThemeValues) -> TypedStyle {
    spec.resolve(tv, &StyleEnv::default())
}

fn has_shadow(ts: &TypedStyle) -> bool {
    ts.extra()
        .and_then(|e| e.box_shadows.as_deref())
        .is_some_and(|s| !s.is_empty())
}

fn rad(tv: &ThemeValues, r: SemanticRadius) -> f32 {
    tv.radii[r as usize]
}

fn col(tv: &ThemeValues, c: SemanticColor) -> ColorRgba {
    tv.colors[c as usize]
}
