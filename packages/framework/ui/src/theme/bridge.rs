//! 1:1 bridge from [`Theme`] to [`nativeview_style::ThemeValues`].
//!
//! Maps every [`Theme`] surface, text, border, status, radius, spacing, typography, elevation,
//! polarity, and high-contrast token into [`ThemeValues`] so `class: "..."`, `tw!(...)`,
//! `recipe!`, and `use_token(...)` inherit the active [`crate::ThemeProvider`] automatically.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use nativeview_abi::ColorRgba;
use nativeview_style::{
    SemanticColor, SemanticRadius, SemanticShadow, SemanticTextSize, ThemeOverride, ThemeValues,
};
use nativeview_tables::tables::BoxShadow;

use super::{Elevation, Theme};

static EMPTY_SHADOW: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| Arc::from([]));
static LIGHT_RAISED_SHADOW: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| {
    Elevation::LIGHT
        .raised
        .map_or_else(|| Arc::clone(&EMPTY_SHADOW), |s| Arc::from([s]))
});
static LIGHT_OVERLAY_SHADOW: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| {
    Elevation::LIGHT
        .overlay
        .map_or_else(|| Arc::clone(&EMPTY_SHADOW), |s| Arc::from([s]))
});
static LIGHT_MODAL_SHADOW: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| {
    Elevation::LIGHT
        .modal
        .map_or_else(|| Arc::clone(&EMPTY_SHADOW), |s| Arc::from([s]))
});
static DARK_OVERLAY_SHADOW: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| {
    Elevation::DARK
        .overlay
        .map_or_else(|| Arc::clone(&EMPTY_SHADOW), |s| Arc::from([s]))
});
static DARK_MODAL_SHADOW: LazyLock<Arc<[BoxShadow]>> = LazyLock::new(|| {
    Elevation::DARK
        .modal
        .map_or_else(|| Arc::clone(&EMPTY_SHADOW), |s| Arc::from([s]))
});

fn shadows_for_elevation(el: Elevation) -> [Arc<[BoxShadow]>; SemanticShadow::COUNT] {
    if el == Elevation::FLAT {
        return core::array::from_fn(|_| Arc::clone(&EMPTY_SHADOW));
    }
    if el == Elevation::LIGHT {
        return [
            Arc::clone(&EMPTY_SHADOW),
            Arc::clone(&LIGHT_RAISED_SHADOW),
            Arc::clone(&LIGHT_RAISED_SHADOW),
            Arc::clone(&LIGHT_OVERLAY_SHADOW),
            Arc::clone(&LIGHT_OVERLAY_SHADOW),
            Arc::clone(&LIGHT_MODAL_SHADOW),
        ];
    }
    if el == Elevation::DARK {
        return [
            Arc::clone(&EMPTY_SHADOW),
            Arc::clone(&EMPTY_SHADOW),
            Arc::clone(&EMPTY_SHADOW),
            Arc::clone(&DARK_OVERLAY_SHADOW),
            Arc::clone(&DARK_OVERLAY_SHADOW),
            Arc::clone(&DARK_MODAL_SHADOW),
        ];
    }
    let wrap = |opt: Option<BoxShadow>| -> Arc<[BoxShadow]> {
        opt.map_or_else(|| Arc::clone(&EMPTY_SHADOW), |s| Arc::from([s]))
    };
    let raised = wrap(el.raised);
    let overlay = wrap(el.overlay);
    let modal = wrap(el.modal);
    [
        Arc::clone(&EMPTY_SHADOW),
        Arc::clone(&raised),
        raised,
        Arc::clone(&overlay),
        overlay,
        modal,
    ]
}

fn sanitize_divisor(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Deterministic non-reserved XXH64 epoch for a resolved [`ThemeValues`] table.
///
/// Delegates to [`ThemeValues::derived_epoch`], hashing full font stack contents, all shadow
/// layers, and all custom [`nativeview_style::TokenValue`] entries with bit 63 set.
#[inline]
pub(crate) fn compute_theme_epoch(tv: &ThemeValues) -> u64 {
    tv.derived_epoch()
}

impl Theme {
    /// Converts this [`Theme`] 1:1 into a [`nativeview_style::ThemeValues`] token table.
    ///
    /// Maps every surface, text, border, status tone, radius, spacing rhythm, typography scale,
    /// font stack, elevation shadow, polarity, and high-contrast flag so `class: "..."`,
    /// `tw!(...)`, `recipe!`, and `use_token(...)` stay in lockstep with `use_theme()`.
    pub fn to_theme_values(&self) -> ThemeValues {
        self.build_theme_values_normalized(1.0, 1.0)
    }

    /// Converts this [`Theme`] 1:1 into a complete [`nativeview_style::ThemeOverride`] for use
    /// inside a [`nativeview_view::ScopedTheme`].
    pub fn to_theme_override(&self) -> ThemeOverride {
        let tv = self.to_theme_values();
        let mut ov = ThemeOverride::new()
            .dark(tv.is_dark)
            .high_contrast(tv.high_contrast)
            .spacing_unit(tv.spacing_unit)
            .base_radius(tv.base_radius)
            .font_sans(tv.font_sans.clone())
            .font_serif(tv.font_serif.clone())
            .font_mono(tv.font_mono.clone());
        for role in SemanticColor::ALL {
            ov = ov.color(role, tv.color(role));
        }
        for step in SemanticRadius::ALL {
            ov = ov.radius(step, tv.radius(step));
        }
        for step in SemanticTextSize::ALL {
            let (sz, lh) = tv.text_size(step);
            ov = ov.text_size(step, sz, lh);
        }
        for level in SemanticShadow::ALL {
            ov.shadows[level.index()] = Some(Arc::clone(tv.shadow(level)));
        }
        ov
    }

    /// Converts this [`Theme`] into [`ThemeValues`], normalizing `text_sizes` and `spacing_unit`
    /// by ambient `StyleEnv` scale multipliers so `LengthExpr::TextSize` and
    /// `LengthExpr::SpaceStep` never double-scale when `ThemeProvider` syncs with live
    /// `TextScale` / `UiDensity` traits.
    pub(crate) fn build_theme_values_normalized(
        &self,
        env_text_scale: f32,
        env_density_scale: f32,
    ) -> ThemeValues {
        let text_div = sanitize_divisor(env_text_scale);
        let density_div = sanitize_divisor(env_density_scale);

        let s = self.surface;
        let t = self.text;
        let b = self.border;
        let st = self.status;

        let mut colors = [ColorRgba::TRANSPARENT; SemanticColor::COUNT];
        colors[SemanticColor::Background.index()] = s.canvas;
        colors[SemanticColor::Foreground.index()] = t.primary;
        colors[SemanticColor::Surface.index()] = s.base;
        colors[SemanticColor::SurfaceForeground.index()] = t.primary;
        colors[SemanticColor::Card.index()] = s.raised;
        colors[SemanticColor::CardForeground.index()] = t.primary;
        colors[SemanticColor::Popover.index()] = s.overlay;
        colors[SemanticColor::PopoverForeground.index()] = t.primary;
        colors[SemanticColor::Sunken.index()] = s.sunken;
        colors[SemanticColor::Muted.index()] = s.subtle;
        colors[SemanticColor::MutedForeground.index()] = t.secondary;
        colors[SemanticColor::Subtle.index()] = s.subtle;
        colors[SemanticColor::SubtleForeground.index()] = t.primary;

        colors[SemanticColor::Primary.index()] = st.accent.solid;
        colors[SemanticColor::PrimaryForeground.index()] = st.accent.on_solid;
        colors[SemanticColor::Secondary.index()] = s.subtle;
        colors[SemanticColor::SecondaryForeground.index()] = t.primary;
        colors[SemanticColor::Accent.index()] = st.accent.subtle;
        colors[SemanticColor::AccentForeground.index()] = st.accent.text;
        colors[SemanticColor::AccentBorder.index()] = st.accent.border;
        colors[SemanticColor::Destructive.index()] = st.danger.solid;
        colors[SemanticColor::DestructiveForeground.index()] = st.danger.on_solid;
        colors[SemanticColor::DestructiveSubtle.index()] = st.danger.subtle;
        colors[SemanticColor::DestructiveBorder.index()] = st.danger.border;
        colors[SemanticColor::DestructiveText.index()] = st.danger.text;

        colors[SemanticColor::Success.index()] = st.success.solid;
        colors[SemanticColor::SuccessForeground.index()] = st.success.on_solid;
        colors[SemanticColor::SuccessSubtle.index()] = st.success.subtle;
        colors[SemanticColor::SuccessBorder.index()] = st.success.border;
        colors[SemanticColor::SuccessText.index()] = st.success.text;

        colors[SemanticColor::Warning.index()] = st.warning.solid;
        colors[SemanticColor::WarningForeground.index()] = st.warning.on_solid;
        colors[SemanticColor::WarningSubtle.index()] = st.warning.subtle;
        colors[SemanticColor::WarningBorder.index()] = st.warning.border;
        colors[SemanticColor::WarningText.index()] = st.warning.text;

        colors[SemanticColor::Info.index()] = st.info.solid;
        colors[SemanticColor::InfoForeground.index()] = st.info.on_solid;
        colors[SemanticColor::InfoSubtle.index()] = st.info.subtle;
        colors[SemanticColor::InfoBorder.index()] = st.info.border;
        colors[SemanticColor::InfoText.index()] = st.info.text;

        colors[SemanticColor::Border.index()] = b.default;
        colors[SemanticColor::BorderSubtle.index()] = b.subtle;
        colors[SemanticColor::BorderStrong.index()] = b.strong;
        colors[SemanticColor::Input.index()] = b.strong;
        colors[SemanticColor::Ring.index()] = b.focus;

        let r = self.radius;
        let radii = [
            0.0,
            (r.sm * 0.5).max(0.0),
            r.sm,
            r.md,
            r.lg,
            r.xl,
            r.xl + 4.0,
            r.xl + 10.0,
            r.full,
        ];

        let ty = self.typography;
        let xl_mid = (ty.title.size + ty.heading.size) * 0.5;
        let text_sizes = [
            (ty.label.size / text_div, ty.label.line_height),
            (ty.ui.size / text_div, ty.ui.line_height),
            (ty.body.size / text_div, ty.body.line_height),
            (ty.title.size / text_div, ty.title.line_height),
            (xl_mid / text_div, 1.30),
            (ty.heading.size / text_div, ty.heading.line_height),
            (ty.display_sm.size / text_div, ty.display_sm.line_height),
            (ty.display_md.size / text_div, ty.display_md.line_height),
        ];

        let mut tv = ThemeValues {
            is_dark: self.is_dark(),
            high_contrast: self.is_high_contrast(),
            spacing_unit: self.spacing.xs / density_div,
            base_radius: r.lg,
            colors,
            radii,
            text_sizes,
            font_sans: Cow::Borrowed(ty.ui.family.css()),
            font_serif: Cow::Borrowed(ty.serif_body.family.css()),
            font_mono: Cow::Borrowed(ty.code.family.css()),
            shadows: shadows_for_elevation(self.elevation),
            custom: None,
            epoch: 0,
        };
        tv.epoch = compute_theme_epoch(&tv);
        tv
    }
}
