//! Stateless Direct-First [`MediaFitHybrid`](crate::spec::MediaFitHybrid) implementation delegating
//! directly to `nativeview-media-fit`'s zero-allocation placement and sampling math.

use crate::spec::{
    Framing as WireFraming, ImageFit, ImagePlacement as WireImagePlacement, ImageSampling,
    MatrixSamplingFlags, MediaFitHybrid, ObjectPosition as WireObjectPosition, ResolvedSampling,
    ScaledDimensions, ViewBox as WireViewBox,
};

#[inline]
const fn from_wire_framing(framing: &WireFraming) -> crate::Framing {
    crate::Framing {
        fit: framing.fit,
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
        fit: framing.fit,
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
        sampling: ImageSampling,
        is_exact: bool,
        is_minifying: bool,
    ) -> ResolvedSampling {
        crate::resolve_sampling_mode(sampling, is_exact, is_minifying)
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
    fn parse_image_fit(raw: &str) -> Option<ImageFit> {
        ImageFit::parse(raw)
    }

    #[inline]
    fn parse_image_sampling(raw: &str) -> Option<ImageSampling> {
        ImageSampling::parse(raw)
    }
}
