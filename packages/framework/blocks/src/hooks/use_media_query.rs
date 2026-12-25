//! Copy-in reactive hook: ambient viewport and breakpoint matching (`use-media-query`).
//!
//! Reads the ambient [`SizeClass`] and [`ReducedMotion`] traits from `nativeview_interop::traits`
//! (breakpoint-only reactivity with zero per-pixel re-renders), and also provides an explicit
//! logical-pixel helper [`use_media_query_for_width`] when custom pixel thresholds are needed.

use nativeview_interop::traits::{use_trait, ReducedMotion, SizeClass};
use nativeview_reactive::LocalSignal;

/// Standard responsive breakpoint thresholds (in logical px and ambient [`SizeClass`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaBreakpoint {
    /// Narrow phone portrait (`>= 0px`, [`SizeClass::Compact`]).
    Sm,
    /// Tablet portrait (`>= 640px`, [`SizeClass::Medium`]).
    Md,
    /// Tablet landscape / small laptop (`>= 768px`, [`SizeClass::Medium`]).
    Lg,
    /// Desktop (`>= 1024px`, [`SizeClass::Expanded`]).
    Xl,
    /// Wide desktop (`>= 1280px`, [`SizeClass::Expanded`]).
    Xl2,
}

impl MediaBreakpoint {
    /// Minimum logical width in px for this breakpoint.
    #[must_use]
    pub const fn min_width_px(self) -> f32 {
        match self {
            Self::Sm => 0.0,
            Self::Md => 640.0,
            Self::Lg => 768.0,
            Self::Xl => 1024.0,
            Self::Xl2 => 1280.0,
        }
    }

    /// Corresponding minimum ambient [`SizeClass`] for this breakpoint.
    #[must_use]
    pub const fn min_size_class(self) -> SizeClass {
        match self {
            Self::Sm => SizeClass::Compact,
            Self::Md | Self::Lg => SizeClass::Medium,
            Self::Xl | Self::Xl2 => SizeClass::Expanded,
        }
    }

    /// Returns `true` when `viewport_width_px` satisfies this breakpoint.
    #[must_use]
    pub fn matches(self, viewport_width_px: f32) -> bool {
        viewport_width_px >= self.min_width_px()
    }

    /// Returns `true` when `size_class` satisfies this breakpoint's minimum [`SizeClass`].
    #[must_use]
    pub fn matches_size_class(self, size_class: SizeClass) -> bool {
        size_class >= self.min_size_class()
    }
}

/// Reads the live ambient viewport [`SizeClass`] reactively from the enclosing trait store.
#[must_use]
pub fn use_size_class() -> SizeClass {
    use_trait::<SizeClass>()
}

/// Reads the live ambient `prefers-reduced-motion` accessibility trait reactively.
#[must_use]
pub fn use_prefers_reduced_motion() -> bool {
    use_trait::<ReducedMotion>()
}

/// Reactively checks whether the ambient viewport [`SizeClass`] satisfies `breakpoint`.
#[must_use]
pub fn use_media_query(breakpoint: MediaBreakpoint) -> bool {
    breakpoint.matches_size_class(use_trait::<SizeClass>())
}

/// Evaluates whether an explicit `viewport_width` signal currently satisfies `breakpoint`.
#[must_use]
pub fn use_media_query_for_width(
    viewport_width: LocalSignal<f32>,
    breakpoint: MediaBreakpoint,
) -> bool {
    breakpoint.matches(viewport_width.get())
}
