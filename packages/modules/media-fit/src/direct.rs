//! Stateless Direct-First [`MediaFitHybrid`](crate::spec::MediaFitHybrid) implementation delegating
//! directly to `nativeview-media-fit`'s zero-allocation placement and sampling math.

use crate::spec::{
    Framing as WireFraming, ImageFit as WireImageFit, ImagePlacement as WireImagePlacement,
    ImageSampling as WireImageSampling, MatrixSamplingFlags, MediaFitHybrid,
    ObjectPosition as WireObjectPosition, ResolvedSampling as WireResolvedSampling,
    ScaledDimensions, ViewBox as WireViewBox,
};

#[inline]
const fn from_wire_fit(fit: WireImageFit) -> crate::ImageFit {
    match fit {
        WireImageFit::Cover => crate::ImageFit::Cover,
        WireImageFit::Contain => crate::ImageFit::Contain,
        WireImageFit::Fill => crate::ImageFit::Fill,
        WireImageFit::None => crate::ImageFit::None,
        WireImageFit::ScaleDown => crate::ImageFit::ScaleDown,
    }
}

#[inline]
const fn to_wire_fit(fit: crate::ImageFit) -> WireImageFit {
    match fit {
        crate::ImageFit::Cover => WireImageFit::Cover,
        crate::ImageFit::Contain => WireImageFit::Contain,
        crate::ImageFit::Fill => WireImageFit::Fill,
        crate::ImageFit::None => WireImageFit::None,
        crate::ImageFit::ScaleDown => WireImageFit::ScaleDown,
    }
}

#[inline]
const fn from_wire_sampling(sampling: WireImageSampling) -> crate::ImageSampling {
    match sampling {
        WireImageSampling::Auto => crate::ImageSampling::Auto,
        WireImageSampling::Nearest => crate::ImageSampling::Nearest,
        WireImageSampling::Linear => crate::ImageSampling::Linear,
        WireImageSampling::High => crate::ImageSampling::High,
    }
}

#[inline]
const fn to_wire_sampling(sampling: crate::ImageSampling) -> WireImageSampling {
    match sampling {
        crate::ImageSampling::Auto => WireImageSampling::Auto,
        crate::ImageSampling::Nearest => WireImageSampling::Nearest,
        crate::ImageSampling::Linear => WireImageSampling::Linear,
        crate::ImageSampling::High => WireImageSampling::High,
    }
}

#[inline]
const fn to_wire_resolved(resolved: crate::ResolvedSampling) -> WireResolvedSampling {
    match resolved {
        crate::ResolvedSampling::Nearest => WireResolvedSampling::Nearest,
        crate::ResolvedSampling::Linear => WireResolvedSampling::Linear,
        crate::ResolvedSampling::Trilinear => WireResolvedSampling::Trilinear,
        crate::ResolvedSampling::Cubic => WireResolvedSampling::Cubic,
    }
}

#[inline]
const fn from_wire_framing(framing: &WireFraming) -> crate::Framing {
    crate::Framing {
        fit: from_wire_fit(framing.fit),
        position: crate::ObjectPosition {
            x: framing.position.x,
            y: framing.position.y,
        },
        view_box: crate::ViewBox {
            x: framing.view_box.x,
            y: framing.view_box.y,
            w: framing.view_box.w,
            h: framing.view_box.h,
        },
    }
}

#[inline]
const fn to_wire_placement(p: crate::ImagePlacement) -> WireImagePlacement {
    WireImagePlacement {
        src_x: p.src_x,
        src_y: p.src_y,
        src_w: p.src_w,
        src_h: p.src_h,
        dst_x: p.dst_x,
        dst_y: p.dst_y,
        dst_w: p.dst_w,
        dst_h: p.dst_h,
        image_x: p.image_x,
        image_y: p.image_y,
        image_w: p.image_w,
        image_h: p.image_h,
    }
}

/// Converts a crate-root [`crate::Framing`] into the wire [`WireFraming`] struct.
#[inline]
#[must_use]
pub const fn to_wire_framing(framing: crate::Framing) -> WireFraming {
    WireFraming {
        fit: to_wire_fit(framing.fit),
        position: WireObjectPosition {
            x: framing.position.x,
            y: framing.position.y,
        },
        view_box: WireViewBox {
            x: framing.view_box.x,
            y: framing.view_box.y,
            w: framing.view_box.w,
            h: framing.view_box.h,
        },
    }
}

/// Zero-sized stateless Direct-FFI engine implementing [`MediaFitHybrid`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DirectMediaFitEngine;

impl MediaFitHybrid for DirectMediaFitEngine {
    #[inline]
    fn compute_placement(
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
        img_w: f32,
        img_h: f32,
        framing: WireFraming,
    ) -> Option<WireImagePlacement> {
        crate::compute_placement(
            dst_x,
            dst_y,
            dst_w,
            dst_h,
            img_w,
            img_h,
            from_wire_framing(&framing),
        )
        .map(to_wire_placement)
    }

    #[inline]
    fn compute_placement_scaled(
        dst_x: f32,
        dst_y: f32,
        dst_w: f32,
        dst_h: f32,
        nat_w: u32,
        nat_h: u32,
        dec_w: u32,
        dec_h: u32,
        framing: WireFraming,
    ) -> Option<WireImagePlacement> {
        crate::compute_placement_scaled(
            dst_x,
            dst_y,
            dst_w,
            dst_h,
            nat_w,
            nat_h,
            dec_w,
            dec_h,
            from_wire_framing(&framing),
        )
        .map(to_wire_placement)
    }

    #[inline]
    fn compute_scaled_dimensions(nat_w: u32, nat_h: u32, max_edge: u32) -> ScaledDimensions {
        let (width, height) = crate::compute_scaled_dimensions(nat_w, nat_h, max_edge);
        ScaledDimensions { width, height }
    }

    #[inline]
    fn resolve_sampling_mode(
        sampling: WireImageSampling,
        is_exact: bool,
        is_minifying: bool,
    ) -> WireResolvedSampling {
        to_wire_resolved(crate::resolve_sampling_mode(
            from_wire_sampling(sampling),
            is_exact,
            is_minifying,
        ))
    }

    #[inline]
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
    ) -> MatrixSamplingFlags {
        let (is_exact, is_minifying) = crate::compute_matrix_sampling_flags(
            m00,
            m10,
            m01,
            m11,
            m30,
            m31,
            m33,
            dst_w,
            dst_h,
            src_w,
            src_h,
            allow_exact,
        );
        MatrixSamplingFlags {
            is_exact,
            is_minifying,
        }
    }

    #[inline]
    fn parse_image_fit(raw: &str) -> Option<WireImageFit> {
        crate::ImageFit::parse(raw).map(to_wire_fit)
    }

    #[inline]
    fn parse_image_sampling(raw: &str) -> Option<WireImageSampling> {
        crate::ImageSampling::parse(raw).map(to_wire_sampling)
    }
}
