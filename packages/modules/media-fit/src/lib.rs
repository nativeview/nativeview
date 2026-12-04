//! Zero-platform-dependency shared [`ImageFit`], [`ImageSampling`], and pure placement/sampling
//! math consumed by `nativeview-image`, `nativeview-video`, `nativeview-camera`, and native hosts.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod place;

use nativeview_store::WordEnum;

pub use place::{
    compute_matrix_sampling_flags, compute_placement, compute_placement_scaled,
    compute_scaled_dimensions, resolve_sampling_mode, unclipped_image_dest_rect, ImagePlacement,
    ResolvedSampling,
};

/// Aspect-preserving media fit mode shared across `nv.image`, video, and camera surfaces.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageFit {
    #[default]
    Cover = 0,
    Contain = 1,
    Fill = 2,
    None = 3,
    ScaleDown = 4,
}

impl ImageFit {
    /// Parses a CSS/NV `object-fit` / `fit` string token.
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
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ImageSampling {
    #[default]
    Auto = 0,
    Nearest = 1,
    Linear = 2,
    High = 3,
}

impl ImageSampling {
    /// Parses a CSS/NV `image-rendering` / `sampling` string token.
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
