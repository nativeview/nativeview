//! Opt-in [`TypedStyle`] extension for OS adaptive system colors and Light/Dark pairs
//! (`feature = "dioxus"`), delegating to [`crate::TypedStyleAdaptiveExt`].

use nativeview_dioxus::typed_style::TypedStyle;

use crate::{AdaptiveColor, AdaptivePaintSpec, TypedStyleAdaptiveExt};

/// Extension trait adding OS adaptive system colors and Light/Dark pairs onto [`TypedStyle`].
///
/// Passing [`AdaptiveColor::Fixed`] writes only the core `Visual`/`Typography` RGBA with **0 heap
/// allocations** and **0 `AdaptivePaint` rows**.
pub trait AdaptiveStyleExt: Sized {
    /// Read-only view of the attached [`AdaptivePaintSpec`] when any channel is adaptive.
    fn adaptive_paint(&self) -> Option<&AdaptivePaintSpec>;

    /// Sets background color using an [`AdaptiveColor`] (`ColorRgba`, `SystemColor`, or pair).
    fn bg_adaptive(self, color: impl Into<AdaptiveColor>) -> Self;

    /// Sets foreground text color using an [`AdaptiveColor`].
    fn color_adaptive(self, color: impl Into<AdaptiveColor>) -> Self;

    /// Sets border width and border color using an [`AdaptiveColor`].
    fn border_adaptive(self, width: f32, color: impl Into<AdaptiveColor>) -> Self;

    /// Sets border color using an [`AdaptiveColor`].
    fn border_color_adaptive(self, color: impl Into<AdaptiveColor>) -> Self;
}

impl AdaptiveStyleExt for TypedStyle {
    #[inline]
    fn adaptive_paint(&self) -> Option<&AdaptivePaintSpec> {
        self.0.adaptive_paint()
    }

    #[inline]
    fn bg_adaptive(self, color: impl Into<AdaptiveColor>) -> Self {
        Self(self.0.bg_adaptive(color))
    }

    #[inline]
    fn color_adaptive(self, color: impl Into<AdaptiveColor>) -> Self {
        Self(self.0.color_adaptive(color))
    }

    #[inline]
    fn border_adaptive(self, width: f32, color: impl Into<AdaptiveColor>) -> Self {
        Self(self.0.border_adaptive(width, color))
    }

    #[inline]
    fn border_color_adaptive(self, color: impl Into<AdaptiveColor>) -> Self {
        Self(self.0.border_color_adaptive(color))
    }
}
