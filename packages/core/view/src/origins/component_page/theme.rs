//! Semantic theme inheritance and trait-override mapping for the Component Page overlay.
//!
//! Preserves the application's active [`ThemeScope`] (dark mode, custom brand/card tokens,
//! contrast, text scale, and density) when surroundings fields are `None`, overriding only the
//! exact fields explicitly changed by the user in DevTools.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, ColorScheme};
use nativeview_engine::devtools::ComponentPageSurroundings;
use nativeview_interop::traits::{HighContrast, TextScale, TraitOverrides};
use nativeview_reactive::ReadSignal;
use nativeview_style::{SemanticColor, ThemeOverride, ThemeValues};

use crate::origins::SurroundingsOverride;
use crate::theme::ambient_theme_values;
use crate::view::AnyView;

/// Optional ambient hook provided by higher-level theme layers (such as `nativeview-ui`'s
/// `ThemeProvider` and `UiProvider`) so Component Page surroundings controls also drive framework
/// theme contexts (`use_theme()`, `RecipeTheme`) without `nativeview-view` depending on
/// `nativeview-ui`.
#[derive(Clone)]
pub struct SurroundingsWrapper(
    pub Rc<dyn Fn(ReadSignal<SurroundingsOverride>, AnyView) -> AnyView>,
);

/// Projects wire [`ComponentPageSurroundings`] into [`SurroundingsOverride`].
#[inline]
pub(super) fn to_override(s: ComponentPageSurroundings) -> SurroundingsOverride {
    let s = s.sanitized();
    SurroundingsOverride {
        dark: s.dark,
        high_contrast: s.high_contrast,
        text_scale: s.text_scale,
        preview_width: s.effective_preview_width(ComponentPageSurroundings::MAX_SHEET_WIDTH),
    }
}

/// Builds sparse [`TraitOverrides`] containing ONLY the surroundings fields explicitly overridden
/// by the user, leaving `UiDensity` and all other ambient traits untouched.
pub(super) fn surroundings_to_traits(s: ComponentPageSurroundings) -> TraitOverrides {
    let s = s.sanitized();
    let mut ov = TraitOverrides::new();
    if let Some(dark) = s.dark {
        ov = ov.with::<ColorScheme>(if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        });
    }
    if let Some(hc) = s.high_contrast {
        ov = ov.with::<HighContrast>(hc);
    }
    if let Some(scale) = s.text_scale {
        ov = ov.with::<TextScale>(scale);
    }
    if let Some(eff_w) = s.effective_preview_width(ComponentPageSurroundings::MAX_SHEET_WIDTH) {
        ov = ov.with_container_size(eff_w, 640.0);
    }
    ov
}

/// Resolves the [`ThemeValues`] for the Component Page preview stage:
/// - When `dark` and `high_contrast` are both `None`, preserves the inherited ambient
///   [`ThemeScope`] (including dark apps and custom brand tokens) verbatim.
/// - When polarity or high contrast is explicitly overridden, starts from the matching base
///   palette while preserving any custom non-stock brand tokens (`Primary`, `PrimaryForeground`,
///   `Accent`, `AccentForeground`, `Ring`) customized by the app.
pub(super) fn resolve_stage_theme(
    s: ComponentPageSurroundings,
    inherited: Option<ReadSignal<ThemeValues>>,
) -> ThemeValues {
    let base_inherited = inherited
        .map(|sig| sig.get())
        .unwrap_or_else(ambient_theme_values);

    if s.dark.is_none() && s.high_contrast.is_none() {
        return base_inherited;
    }

    let inherited_dark = base_inherited.is_dark || is_theme_dark(&base_inherited);
    let inherited_hc = base_inherited.high_contrast;
    let target_dark = s.dark.unwrap_or(inherited_dark);
    let target_hc = s.high_contrast.unwrap_or(inherited_hc);

    // If the requested polarity and contrast already match the inherited theme (e.g. clicking
    // "Dark" on an already-dark app with custom card/brand tokens), preserve it verbatim.
    if target_dark == inherited_dark && target_hc == inherited_hc {
        return base_inherited;
    }

    let mut target = match (target_dark, target_hc) {
        (true, true) => ThemeValues::high_contrast_dark(),
        (true, false) => ThemeValues::dark(),
        (false, true) => ThemeValues::high_contrast_light(),
        (false, false) => ThemeValues::light(),
    };

    // Compare against the matching inherited baseline `(inherited_dark, inherited_hc)` so
    // non-customized HC-dark tokens (e.g. pale primary) switch cleanly to HC-light tokens while
    // genuinely app-customized brand tokens carry over when not in forced high contrast.
    let stock_inherited = match (inherited_dark, inherited_hc) {
        (true, true) => ThemeValues::high_contrast_dark(),
        (true, false) => ThemeValues::dark(),
        (false, true) => ThemeValues::high_contrast_light(),
        (false, false) => ThemeValues::light(),
    };
    let mut ov = ThemeOverride::new();
    let mut has_brand_override = false;
    for role in [
        SemanticColor::Primary,
        SemanticColor::PrimaryForeground,
        SemanticColor::Ring,
    ] {
        let cur = base_inherited.color(role);
        if cur != stock_inherited.color(role) && !target_hc {
            ov.colors[role.index()] = Some(cur);
            has_brand_override = true;
        }
    }
    if has_brand_override {
        target = target.with_override(&ov);
    }
    target
}

/// Heuristic polarity check based on the semantic `Background` luminance.
#[inline]
pub(super) fn is_theme_dark(tv: &ThemeValues) -> bool {
    let bg = tv.color(SemanticColor::Background);
    let luma = 0.2126 * (bg.r as f32) + 0.7152 * (bg.g as f32) + 0.0722 * (bg.b as f32);
    luma < 128.0
}

/// Semantic chrome colors derived directly from the resolved [`ThemeValues`] (zero hardcoded
/// per-mode palettes).
#[derive(Clone, Copy)]
pub(super) struct PageChrome {
    pub(super) backdrop: ColorRgba,
    pub(super) sheet_bg: ColorRgba,
    pub(super) card_bg: ColorRgba,
    pub(super) stage_bg: ColorRgba,
    pub(super) border: ColorRgba,
    pub(super) accent: ColorRgba,
    pub(super) accent_fg: ColorRgba,
    pub(super) accent_soft: ColorRgba,
    pub(super) text: ColorRgba,
    pub(super) text_muted: ColorRgba,
    pub(super) warn_bg: ColorRgba,
    pub(super) warn_border: ColorRgba,
    pub(super) warn_text: ColorRgba,
}

impl PageChrome {
    pub(super) fn from_theme(tv: &ThemeValues) -> Self {
        let dark = is_theme_dark(tv);
        let accent = tv.color(SemanticColor::Primary);
        let warn = tv.color(SemanticColor::Warning);
        Self {
            backdrop: if dark {
                ColorRgba::rgba(0, 0, 0, 196)
            } else {
                ColorRgba::rgba(15, 23, 42, 132)
            },
            sheet_bg: tv.color(SemanticColor::Background),
            card_bg: tv.color(SemanticColor::Card),
            stage_bg: tv.color(SemanticColor::Background),
            border: tv.color(SemanticColor::Border),
            accent,
            accent_fg: tv.color(SemanticColor::PrimaryForeground),
            accent_soft: ColorRgba::rgba(accent.r, accent.g, accent.b, if dark { 40 } else { 26 }),
            text: tv.color(SemanticColor::Foreground),
            text_muted: tv.color(SemanticColor::MutedForeground),
            warn_bg: ColorRgba::rgba(warn.r, warn.g, warn.b, if dark { 36 } else { 28 }),
            warn_border: warn,
            warn_text: tv.color(SemanticColor::Foreground),
        }
    }
}
