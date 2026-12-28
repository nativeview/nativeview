//! Pure, zero-platform-dependency media placement, texture downscaling, and resampling math for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-media-fit` defines the canonical [`ImageFit`] and [`ImageSampling`] enums, the
//! [`Framing`] of content in a box (fit, [`ObjectPosition`], [`ViewBox`] crop), and the placement,
//! downscale-dimension, and resampling helpers shared by `nativeview-image`, `nativeview-video`,
//! `nativeview-camera`, and every native rendering host.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_media_fit::{
//!     compute_placement, compute_scaled_dimensions, resolve_sampling_mode, Framing, ImageFit,
//!     ImageSampling, ObjectPosition, ResolvedSampling, ViewBox,
//! };
//!
//! let placement = compute_placement(0.0, 0.0, 100.0, 100.0, 200.0, 100.0, ImageFit::Cover)
//!     .expect("valid positive dimensions");
//! assert_eq!((placement.src_x, placement.src_w), (50.0, 100.0));
//! assert_eq!((placement.dst_w, placement.dst_h), (100.0, 100.0));
//!
//! // Crop to the top-left quarter and pin it to the box's top edge.
//! let framing = Framing::new(ImageFit::Contain)
//!     .with_view_box(ViewBox::new(0.0, 0.0, 0.5, 0.5))
//!     .with_position(ObjectPosition::TOP);
//! let p = compute_placement(0.0, 0.0, 100.0, 100.0, 200.0, 100.0, framing).unwrap();
//! assert_eq!((p.src_w, p.src_h), (100.0, 50.0));
//! assert_eq!((p.dst_y, p.dst_w, p.dst_h), (0.0, 100.0, 50.0));
//!
//! assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));
//! assert_eq!(
//!     resolve_sampling_mode(ImageSampling::Auto, false, true),
//!     ResolvedSampling::Trilinear,
//! );
//! ```
//!
//! ## Platforms & Features
//!
//! - **Platforms**: Pure Rust with no `#[cfg]` target gates (Skia desktop, Web/WASM, headless
//!   tests), mirrored by C++20 (`nv/media_fit/placement.hpp`), Swift 6 (`NativeViewMediaFit`),
//!   Android Java (`MediaFitPlacement`), and pure Dart (`nativeview_media_fit_dart`).
//! - **`serde`** *(optional)*: Enables `Serialize` and `Deserialize` on [`ImageFit`] and
//!   [`ImageSampling`].
//!
//! ## Guides & Example
//!
//! - Full guide (recipes, anchor alignment, matrix sampling, platform table, troubleshooting):
//!   colocated in `packages/modules/media-fit/docs/index.mdx`.
//! - Interactive showcase: `packages/modules/media-fit/example/`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod direct;
pub mod framing;
pub mod place;
pub mod runtime_service;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

use nativeview_store::{OptWord, WordValue};

pub use direct::DirectMediaFitEngine;
pub use framing::{Framing, ObjectPosition, ViewBox};
pub use place::{
    compute_matrix_sampling_flags, compute_placement, compute_placement_scaled,
    compute_scaled_dimensions, resolve_sampling_mode, ImagePlacement, ResolvedSampling, MIN_VISIBLE,
};
pub use runtime_service::{
    media_fit_runtime_service, register_media_fit_direct_service,
    unregister_media_fit_direct_service, wire_to_direct_media_fit_service,
    MediaFitRuntimeServiceHandle, MediaFitRuntimeServiceOps,
};

/// Generates canonical `framing(self, Framing)` and `with_framing(self, Framing)` helpers on
/// `NvTable` writer/value pairs that store `fit`, `position_x/y`, and `view_x/y/w/h`.
#[macro_export]
macro_rules! impl_framing_table {
    ($ref_ty:ident, $mut_ty:ident, $val_ty:ident, $fit_ty:ident) => {
        impl $ref_ty<'_> {
            /// The row's shared [`Framing`]($crate::Framing): `fit`, `position_*`, and `view_*`.
            #[inline]
            pub fn framing(&self) -> $crate::Framing {
                $crate::Framing::new(self.fit().to_image_fit())
                    .with_position($crate::ObjectPosition::new(
                        self.position_x(),
                        self.position_y(),
                    ))
                    .with_view_box($crate::ViewBox::new(
                        self.view_x(),
                        self.view_y(),
                        self.view_w(),
                        self.view_h(),
                    ))
            }
        }
        $crate::impl_framing_table!($mut_ty, $val_ty, $fit_ty);
    };
    ($mut_ty:ident, $val_ty:ident, $fit_ty:ident) => {
        impl $mut_ty<'_> {
            /// Writes `framing` into `fit`, `position_*`, and `view_*`.
            #[inline]
            pub fn framing(self, framing: $crate::Framing) -> Self {
                let (p, v) = (framing.position, framing.view_box);
                self.fit($fit_ty::from_image_fit(framing.fit))
                    .position_x(p.x)
                    .position_y(p.y)
                    .view_x(v.x)
                    .view_y(v.y)
                    .view_w(v.w)
                    .view_h(v.h)
            }
        }

        impl $val_ty {
            /// Returns `self` with `framing` written into `fit`, `position_*`, and `view_*`.
            #[inline]
            #[must_use]
            pub fn with_framing(mut self, framing: $crate::Framing) -> Self {
                let (p, v) = (framing.position, framing.view_box);
                self.fit = $fit_ty::from_image_fit(framing.fit);
                (self.position_x, self.position_y) = (p.x, p.y);
                (self.view_x, self.view_y, self.view_w, self.view_h) = (v.x, v.y, v.w, v.h);
                self
            }
        }
    };
}

#[cfg(feature = "serde")]
fn deserialize_unit_enum<'de, T, D>(
    deserializer: D,
    name: &'static str,
    variants: &'static [&'static str],
    all: &'static [T],
    label: fn(T) -> &'static str,
    try_from_u32: fn(u32) -> Option<T>,
) -> Result<T, D::Error>
where
    T: Copy + 'static,
    D: serde::Deserializer<'de>,
{
    struct FieldVisitor<T: Copy + 'static> {
        name: &'static str,
        variants: &'static [&'static str],
        all: &'static [T],
        label: fn(T) -> &'static str,
        try_from_u32: fn(u32) -> Option<T>,
    }
    impl<T: Copy + 'static> serde::de::Visitor<'_> for FieldVisitor<T> {
        type Value = T;
        fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            write!(f, "a {} variant", self.name)
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            u32::try_from(v)
                .ok()
                .and_then(self.try_from_u32)
                .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Unsigned(v), &self))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            self.all
                .iter()
                .copied()
                .find(|&m| (self.label)(m) == v)
                .ok_or_else(|| E::unknown_variant(v, self.variants))
        }
    }
    struct VariantSeed<T: Copy + 'static>(FieldVisitor<T>);
    impl<'de, T: Copy + 'static> serde::de::DeserializeSeed<'de> for VariantSeed<T> {
        type Value = T;
        fn deserialize<D2: serde::Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_identifier(self.0)
        }
    }
    struct EnumVisitor<T: Copy + 'static>(FieldVisitor<T>);
    impl<'de, T: Copy + 'static> serde::de::Visitor<'de> for EnumVisitor<T> {
        type Value = T;
        fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            write!(f, "a {} enum variant", self.0.name)
        }
        fn visit_enum<A: serde::de::EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
            use serde::de::VariantAccess as _;
            let (val, variant) = data.variant_seed(VariantSeed(self.0))?;
            variant.unit_variant()?;
            Ok(val)
        }
    }
    deserializer.deserialize_enum(
        name,
        variants,
        EnumVisitor(FieldVisitor { name, variants, all, label, try_from_u32 }),
    )
}

macro_rules! impl_spec_word_enum {
    (
        $ty:ident,
        default = $def:ident,
        bits = $bits:expr,
        opt_bits = $opt_bits:expr,
        variants = [$($var:ident = $disc:expr),+ $(,)?]
    ) => {
        impl $ty {
            /// Minimum bit width required to pack this enum into a word table.
            pub const BITS: u8 = $bits;
            /// Named variants mirrored to hosts as shared value-set constants.
            pub const VALUE_SET: nativeview_store::__private::ValueSetDesc =
                nativeview_store::__private::ValueSetDesc {
                    name: stringify!($ty),
                    flags: false,
                    values: &[$((stringify!($var), $disc)),+],
                };

            /// Encodes this variant as its raw `u32` word discriminant.
            #[inline(always)]
            pub const fn to_word(self) -> u32 { self as u32 }

            /// Decodes a raw `u32` word discriminant, returning `None` if out of range.
            #[inline(always)]
            pub const fn try_from_word(bits: u32) -> Option<Self> { Self::try_from_u32(bits) }

            /// Decodes a raw `u32` word discriminant, falling back to default if out of range.
            #[inline(always)]
            pub const fn from_word(bits: u32) -> Self {
                match Self::try_from_u32(bits) {
                    Some(v) => v,
                    None => Self::$def,
                }
            }

            /// Encodes an optional variant (`None` as `0`, `Some(v)` as `v + 1`).
            #[inline(always)]
            pub const fn opt_to_word(v: Option<Self>) -> u32 {
                match v {
                    None => 0,
                    Some(x) => (x as u32) + 1,
                }
            }
        }

        impl WordValue for $ty {
            const BITS: u8 = Self::BITS;
            const KIND: nativeview_store::__private::FieldKind =
                nativeview_store::__private::FieldKind::Enum;
            const VALUES: Option<&'static nativeview_store::__private::ValueSetDesc> =
                Some(&Self::VALUE_SET);

            #[inline(always)]
            fn to_bits(self) -> u32 { self as u32 }

            #[inline(always)]
            fn from_bits(bits: u32) -> Self { Self::from_word(bits) }
        }

        impl OptWord for $ty {
            const OPT_BITS: u8 = $opt_bits;
            const OPT_KIND: nativeview_store::__private::FieldKind =
                nativeview_store::__private::FieldKind::Enum;
            const OPT_ENCODING: nativeview_store::__private::OptEncoding =
                nativeview_store::__private::OptEncoding::PlusOne;
            const VALUES: Option<&'static nativeview_store::__private::ValueSetDesc> =
                Some(&Self::VALUE_SET);

            #[inline(always)]
            fn opt_to_bits(v: Option<Self>) -> u32 { Self::opt_to_word(v) }

            #[inline(always)]
            fn opt_from_bits(bits: u32) -> Option<Self> {
                Self::try_from_word(bits.wrapping_sub(1))
            }
        }

        #[cfg(feature = "serde")]
        impl serde::Serialize for $ty {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_unit_variant(stringify!($ty), *self as u32, self.label())
            }
        }

        #[cfg(feature = "serde")]
        impl<'de> serde::Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                deserialize_unit_enum(
                    deserializer,
                    stringify!($ty),
                    &[$(stringify!($var)),+],
                    &Self::ALL,
                    Self::label,
                    Self::try_from_u32,
                )
            }
        }
    };
}

/// Aspect-preserving media fit mode shared across `nv.image`, video, and camera surfaces.
///
/// Unified directly onto [`crate::spec::ImageFit`] so Rust and all 6 Direct-FFI SDKs share one
/// canonical enum definition.
pub use crate::spec::{ImageFit, ImageSampling};

impl_spec_word_enum!(
    ImageFit,
    default = Cover,
    bits = 3,
    opt_bits = 3,
    variants = [Cover = 0u32, Contain = 1u32, Fill = 2u32, None = 3u32, ScaleDown = 4u32]
);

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

    /// Short display label (`"Cover"`, `"Contain"`, `"Fill"`, `"None"`, `"ScaleDown"`).
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cover => "Cover",
            Self::Contain => "Contain",
            Self::Fill => "Fill",
            Self::None => "None",
            Self::ScaleDown => "ScaleDown",
        }
    }

    /// Canonical CSS `object-fit` keyword (`"cover"`, `"contain"`, `"fill"`, `"none"`, `"scale-down"`).
    #[inline]
    #[must_use]
    pub const fn css_keyword(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
            Self::Fill => "fill",
            Self::None => "none",
            Self::ScaleDown => "scale-down",
        }
    }

    /// Stable `fit-*` test identifier for selector controls.
    #[inline]
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Cover => "fit-cover",
            Self::Contain => "fit-contain",
            Self::Fill => "fit-fill",
            Self::None => "fit-none",
            Self::ScaleDown => "fit-scale-down",
        }
    }
}

impl_spec_word_enum!(
    ImageSampling,
    default = Auto,
    bits = 2,
    opt_bits = 3,
    variants = [Auto = 0u32, Nearest = 1u32, Linear = 2u32, High = 3u32]
);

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

    /// Short display label (`"Auto"`, `"Nearest"`, `"Linear"`, `"High"`).
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Nearest => "Nearest",
            Self::Linear => "Linear",
            Self::High => "High",
        }
    }

    /// Stable `sampling-*` test identifier for selector controls.
    #[inline]
    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Auto => "sampling-auto",
            Self::Nearest => "sampling-nearest",
            Self::Linear => "sampling-linear",
            Self::High => "sampling-high",
        }
    }
}

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;

    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStartedMdx;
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
