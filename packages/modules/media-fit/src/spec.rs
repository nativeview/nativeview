//! Declarative Hybrid FFI specification for `nativeview-media-fit`.
//!
//! Pure, stateless media placement, texture downscaling, and resampling math shared across
//! Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript via a single Rust implementation.

#![allow(missing_docs)]
#![allow(clippy::too_many_arguments, reason = "numbers cross a language boundary one by one")]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "media_fit")]
pub mod ffi {
    /// Aspect-preserving media fit mode matching CSS `object-fit`.
    #[nv_hybrid_enum]
    pub enum ImageFit {
        /// Scales uniformly to fill the destination box, cropping overflow along one axis.
        Cover = 0,
        /// Scales uniformly to fit entirely inside the destination box, letterboxing if needed.
        Contain = 1,
        /// Stretches independently along X and Y to match the destination box exactly.
        Fill = 2,
        /// Keeps natural pixel dimensions centered in the destination box without scaling.
        None = 3,
        /// Behaves like `ImageFit::Contain` when larger than the destination box, or `ImageFit::None` otherwise.
        ScaleDown = 4,
    }

    /// Semantic resampling filter policy for images and external textures.
    #[nv_hybrid_enum]
    pub enum ImageSampling {
        /// Chooses nearest for exact 1:1 draws, trilinear when minifying, and linear when magnifying.
        Auto = 0,
        /// Always uses nearest-neighbor point sampling.
        Nearest = 1,
        /// Always uses bilinear filtering.
        Linear = 2,
        /// Chooses nearest for 1:1 draws, trilinear when minifying, and cubic when magnifying.
        High = 3,
    }

    /// Concrete resampling filter resolved from an `ImageSampling` policy and draw geometry.
    #[nv_hybrid_enum]
    pub enum ResolvedSampling {
        /// Nearest-neighbor point sampling.
        Nearest = 0,
        /// Bilinear texture filtering.
        Linear = 1,
        /// Linear filtering with mipmap blending for minification.
        Trilinear = 2,
        /// Bicubic resampling for magnification.
        Cubic = 3,
    }

    /// Alignment of fitted content inside its box as fractions (`0.0` = left/top, `0.5` = center, `1.0` = right/bottom).
    #[nv_hybrid_struct]
    pub struct ObjectPosition {
        /// Horizontal alignment fraction.
        pub x: f32,
        /// Vertical alignment fraction.
        pub y: f32,
    }

    /// Normalized crop rectangle of the source content (`0, 0, 1, 1` frames the entire content).
    #[nv_hybrid_struct]
    pub struct ViewBox {
        /// Left edge as a fraction of the natural width.
        pub x: f32,
        /// Top edge as a fraction of the natural height.
        pub y: f32,
        /// Width as a fraction of the natural width.
        pub w: f32,
        /// Height as a fraction of the natural height.
        pub h: f32,
    }

    /// Complete framing specification combining fit mode, alignment position, and source view box.
    #[nv_hybrid_struct]
    pub struct Framing {
        /// How the framed region scales into the destination box.
        pub fit: ImageFit,
        /// Where the scaled region sits inside the destination box.
        pub position: ObjectPosition,
        /// Which normalized region of the source content is framed.
        pub view_box: ViewBox,
    }

    /// Computed source sample rectangle, visible destination rectangle, and unclipped whole-image rectangle.
    #[nv_hybrid_struct]
    pub struct ImagePlacement {
        /// Left offset of the sampled source region in source image pixels.
        pub src_x: f32,
        /// Top offset of the sampled source region in source image pixels.
        pub src_y: f32,
        /// Width of the sampled source region in source image pixels.
        pub src_w: f32,
        /// Height of the sampled source region in source image pixels.
        pub src_h: f32,
        /// Left coordinate of the visible destination rectangle in layout space.
        pub dst_x: f32,
        /// Top coordinate of the visible destination rectangle in layout space.
        pub dst_y: f32,
        /// Width of the visible destination rectangle in layout space.
        pub dst_w: f32,
        /// Height of the visible destination rectangle in layout space.
        pub dst_h: f32,
        /// Left coordinate of the unclipped whole image in layout space.
        pub image_x: f32,
        /// Top coordinate of the unclipped whole image in layout space.
        pub image_y: f32,
        /// Width of the unclipped whole image in layout space.
        pub image_w: f32,
        /// Height of the unclipped whole image in layout space.
        pub image_h: f32,
    }

    /// Aspect-preserving target dimensions capped at a maximum edge length.
    #[nv_hybrid_struct]
    pub struct ScaledDimensions {
        /// Target width in pixels.
        pub width: u32,
        /// Target height in pixels.
        pub height: u32,
    }

    /// Pixel-alignment and minification flags computed from a 4x4 local-to-device transform matrix.
    #[nv_hybrid_struct]
    pub struct MatrixSamplingFlags {
        /// True when the draw is an axis-aligned 1:1 pixel copy.
        pub is_exact: bool,
        /// True when the draw downscales along at least one axis.
        pub is_minifying: bool,
    }

    /// Stateless media placement, texture downscaling, and resampling math service.
    #[nv_hybrid_module(
        name = "MediaFit",
        binding = "direct",
        impl = "rust",
        stateless = true
    )]
    pub trait MediaFitSpec {
        /// Frames an image of size `(img_w, img_h)` into the destination box `(dst_x, dst_y, dst_w, dst_h)` under `framing`.
        /// Returns empty when dimensions are non-positive or non-finite, or when no visible pixels land inside the box.
        fn compute_placement(
            dst_x: f32,
            dst_y: f32,
            dst_w: f32,
            dst_h: f32,
            img_w: f32,
            img_h: f32,
            framing: Framing,
        ) -> Option<ImagePlacement>;

        /// Frames a downscaled decoded texture `(dec_w, dec_h)` whose natural image size is `(nat_w, nat_h)` into `(dst_x, dst_y, dst_w, dst_h)`.
        /// Layout uses the natural size while `src_*` coordinates are returned in decoded texture pixels.
        fn compute_placement_scaled(
            dst_x: f32,
            dst_y: f32,
            dst_w: f32,
            dst_h: f32,
            nat_w: u32,
            nat_h: u32,
            dec_w: u32,
            dec_h: u32,
            framing: Framing,
        ) -> Option<ImagePlacement>;

        /// Computes aspect-preserving target dimensions for scaling `(nat_w, nat_h)` down to `max_edge` without upscaling.
        /// Passing `max_edge == 0` returns `(nat_w, nat_h)` unchanged.
        fn compute_scaled_dimensions(nat_w: u32, nat_h: u32, max_edge: u32) -> ScaledDimensions;

        /// Resolves a semantic `ImageSampling` policy into a concrete resampling filter given exact-copy and minification flags.
        fn resolve_sampling_mode(
            sampling: ImageSampling,
            is_exact: bool,
            is_minifying: bool,
        ) -> ResolvedSampling;

        /// Computes exact-copy and minification flags from a 4x4 local-to-device transform's linear and perspective terms.
        fn compute_matrix_sampling_flags(
            m00: f32,
            m10: f32,
            m01: f32,
            m11: f32,
            m30: f32,
            m31: f32,
            m33: f32,
            dst_w: f32,
            dst_h: f32,
            src_w: f32,
            src_h: f32,
            allow_exact: bool,
        ) -> MatrixSamplingFlags;

        /// Parses a trimmed, case-insensitive `object-fit` token (e.g. `"cover"`, `"contain"`, `"stretch"`, `"scale-down"`).
        fn parse_image_fit(raw: String) -> Option<ImageFit>;

        /// Parses a trimmed, case-insensitive `image-rendering` token (e.g. `"auto"`, `"pixelated"`, `"smooth"`, `"high-quality"`).
        fn parse_image_sampling(raw: String) -> Option<ImageSampling>;
    }
}

pub use ffi::*;
