//! Pure, zero-platform-dependency media placement and sampling math for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-media-fit` defines the canonical [`ImageFit`] and [`ImageSampling`] enums alongside
//! exact source-crop, destination-rectangle, downscaling, and resampling resolution routines shared
//! by `nativeview-image`, `nativeview-video`, `nativeview-camera`, and every native rendering host.
//! Keeping this math in a dependency-free leaf guarantees identical visual framing across Skia,
//! Web, Apple, Android, GTK, Qt, Windows, and Flutter without pulling layout or GPU crates.
//!
//! ![Native View Engine Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Compute exact source and destination rectangles for fitting a media frame into a viewport, or
//! resolve a semantic [`ImageSampling`] policy into a concrete GPU filter mode:
//!
//! ```rust
//! use nativeview_media_fit::{
//!     compute_placement, compute_scaled_dimensions, resolve_sampling_mode, ImageFit,
//!     ImageSampling, ResolvedSampling,
//! };
//!
//! // Fit a 200x100 frame into a 100x100 square with CSS `object-fit: cover`.
//! let placement = compute_placement(0.0, 0.0, 100.0, 100.0, 200, 100, ImageFit::Cover)
//!     .expect("valid positive dimensions");
//! assert_eq!((placement.src_x, placement.src_w), (50.0, 100.0));
//! assert_eq!((placement.dst_w, placement.dst_h), (100.0, 100.0));
//!
//! // Cap decoded texture edges to 512px while preserving aspect ratio.
//! assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));
//!
//! // Resolve `Auto` sampling when minifying (not an exact 1:1 pixel copy).
//! assert_eq!(
//!     resolve_sampling_mode(ImageSampling::Auto, false, true),
//!     ResolvedSampling::Trilinear,
//! );
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables |
//! | :--- | :--- |
//! | `serde` | `Serialize` and `Deserialize` implementations for [`ImageFit`] and [`ImageSampling`]. |
//!
//! ## Key Types & Functions
//!
//! - [`ImageFit`] — CSS/NV `object-fit` modes (`Cover`, `Contain`, `Fill`, `None`, `ScaleDown`).
//! - [`ImageSampling`] & [`ResolvedSampling`] — semantic resampling intent and concrete GPU filter
//!   resolution via [`resolve_sampling_mode`] and [`compute_matrix_sampling_flags`].
//! - [`ImagePlacement`] — exact clipped source/destination rects from [`compute_placement`] and
//!   [`compute_placement_scaled`].
//! - [`unclipped_image_dest_rect`] — unclipped destination bounds for hosts that clip at the view
//!   boundary.
//! - [`compute_scaled_dimensions`] — aspect-preserving downscale target calculation.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod place;

use nativeview_store::WordEnum;

pub use place::{
    compute_matrix_sampling_flags, compute_placement, compute_placement_scaled,
    compute_scaled_dimensions, resolve_sampling_mode, unclipped_image_dest_rect, ImagePlacement,
    ResolvedSampling,
};

/// Aspect-preserving media fit mode shared across `nv.image`, video, and camera surfaces.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::ImageFit;
///
/// assert_eq!(ImageFit::default(), ImageFit::Cover);
/// assert_eq!(ImageFit::parse("scale-down"), Some(ImageFit::ScaleDown));
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageFit {
    /// Scales uniformly to fill the destination box, cropping overflow along one axis.
    #[default]
    Cover = 0,
    /// Scales uniformly to fit entirely inside the destination box, letterboxing if needed.
    Contain = 1,
    /// Stretches independently along X and Y to match the destination box exactly.
    Fill = 2,
    /// Keeps natural pixel dimensions centered in the destination box without scaling.
    None = 3,
    /// Behaves like [`Self::Contain`] when larger than the destination box, or [`Self::None`] otherwise.
    ScaleDown = 4,
}

impl ImageFit {
    /// Parses a CSS/NV `object-fit` / `fit` string token (case-insensitive, trimmed).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use nativeview_media_fit::ImageFit;
    ///
    /// assert_eq!(ImageFit::parse("contain"), Some(ImageFit::Contain));
    /// assert_eq!(ImageFit::parse("stretch"), Some(ImageFit::Fill));
    /// assert_eq!(ImageFit::parse("unknown"), None);
    /// ```
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("cover") {
            Some(Self::Cover)
        } else if s.eq_ignore_ascii_case("contain") {
            Some(Self::Contain)
        } else if s.eq_ignore_ascii_case("fill") || s.eq_ignore_ascii_case("stretch") {
            Some(Self::Fill)
        } else if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("center") {
            Some(Self::None)
        } else if s.eq_ignore_ascii_case("scale-down") || s.eq_ignore_ascii_case("scaledown") {
            Some(Self::ScaleDown)
        } else {
            None
        }
    }
}

/// Image and external-texture resampling filter policy.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{resolve_sampling_mode, ImageSampling, ResolvedSampling};
///
/// assert_eq!(ImageSampling::parse("pixelated"), Some(ImageSampling::Nearest));
/// assert_eq!(
///     resolve_sampling_mode(ImageSampling::High, false, false),
///     ResolvedSampling::Cubic,
/// );
/// ```
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageSampling {
    /// Chooses nearest for exact 1:1 draws, trilinear when minifying, and linear when magnifying.
    #[default]
    Auto = 0,
    /// Always uses nearest-neighbor sampling (crisp pixel art / integer scaling).
    Nearest = 1,
    /// Always uses bilinear filtering.
    Linear = 2,
    /// Chooses nearest for 1:1 draws, trilinear when minifying, and cubic filtering when magnifying.
    High = 3,
}

impl ImageSampling {
    /// Parses a CSS/NV `image-rendering` / `sampling` string token (case-insensitive, trimmed).
    ///
    /// # Examples
    ///
    /// ```rust
    /// use nativeview_media_fit::ImageSampling;
    ///
    /// assert_eq!(ImageSampling::parse("crisp-edges"), Some(ImageSampling::Nearest));
    /// assert_eq!(ImageSampling::parse("high-quality"), Some(ImageSampling::High));
    /// assert_eq!(ImageSampling::parse("invalid"), None);
    /// ```
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("nearest")
            || s.eq_ignore_ascii_case("pixelated")
            || s.eq_ignore_ascii_case("crisp-edges")
        {
            Some(Self::Nearest)
        } else if s.eq_ignore_ascii_case("linear") || s.eq_ignore_ascii_case("smooth") {
            Some(Self::Linear)
        } else if s.eq_ignore_ascii_case("high") || s.eq_ignore_ascii_case("high-quality") {
            Some(Self::High)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod image_sampling_tests {
    use super::*;

    #[test]
    fn image_fit_abi_discriminants_and_parse() {
        assert_eq!(ImageFit::Cover.to_word(), 0);
        assert_eq!(ImageFit::Contain.to_word(), 1);
        assert_eq!(ImageFit::Fill.to_word(), 2);
        assert_eq!(ImageFit::None.to_word(), 3);
        assert_eq!(ImageFit::ScaleDown.to_word(), 4);
        assert_eq!(ImageFit::default(), ImageFit::Cover);
        assert_eq!(ImageFit::VALUE_SET.name, "ImageFit");
        assert_eq!(
            ImageFit::VALUE_SET.values,
            &[("Cover", 0), ("Contain", 1), ("Fill", 2), ("None", 3), ("ScaleDown", 4)]
        );

        assert_eq!(ImageFit::parse("cover"), Some(ImageFit::Cover));
        assert_eq!(ImageFit::parse("  CONTAIN  "), Some(ImageFit::Contain));
        assert_eq!(ImageFit::parse("fill"), Some(ImageFit::Fill));
        assert_eq!(ImageFit::parse("stretch"), Some(ImageFit::Fill));
        assert_eq!(ImageFit::parse("none"), Some(ImageFit::None));
        assert_eq!(ImageFit::parse("center"), Some(ImageFit::None));
        assert_eq!(ImageFit::parse("scale-down"), Some(ImageFit::ScaleDown));
        assert_eq!(ImageFit::parse("scaledown"), Some(ImageFit::ScaleDown));
        assert_eq!(ImageFit::parse("bogus"), None);
    }

    #[test]
    fn image_sampling_abi_discriminants_and_parse() {
        assert_eq!(ImageSampling::Auto.to_word(), 0);
        assert_eq!(ImageSampling::Nearest.to_word(), 1);
        assert_eq!(ImageSampling::Linear.to_word(), 2);
        assert_eq!(ImageSampling::High.to_word(), 3);
        assert_eq!(ImageSampling::default(), ImageSampling::Auto);
        assert_eq!(ImageSampling::VALUE_SET.name, "ImageSampling");
        assert_eq!(
            ImageSampling::VALUE_SET.values,
            &[("Auto", 0), ("Nearest", 1), ("Linear", 2), ("High", 3)]
        );

        assert_eq!(ImageSampling::parse("auto"), Some(ImageSampling::Auto));
        assert_eq!(ImageSampling::parse("NEAREST"), Some(ImageSampling::Nearest));
        assert_eq!(ImageSampling::parse("pixelated"), Some(ImageSampling::Nearest));
        assert_eq!(ImageSampling::parse("crisp-edges"), Some(ImageSampling::Nearest));
        assert_eq!(ImageSampling::parse("linear"), Some(ImageSampling::Linear));
        assert_eq!(ImageSampling::parse("smooth"), Some(ImageSampling::Linear));
        assert_eq!(ImageSampling::parse("high"), Some(ImageSampling::High));
        assert_eq!(ImageSampling::parse("high-quality"), Some(ImageSampling::High));
        assert_eq!(ImageSampling::parse("invalid"), None);
    }
}
