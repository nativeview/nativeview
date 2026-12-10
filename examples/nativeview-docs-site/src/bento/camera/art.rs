//! Compile-time baked `.svg` icons (`svg_picture!`) and reactive optical exposure ruler for the
//! Apple Keynote `nativeview-camera` mosaic.

use nativeview_abi::ColorRgba;
use nativeview_svg::{SvgPicture, VectorPathCmd, VectorShape};
use nativeview_svg_macros::svg_picture;

use crate::bento::primitives::{alpha, circle_cmds, line_cmds, rounded_rect_cmds};

/// Center Stage framing icon baked at compile time from `assets/bento/camera/center-stage.svg`.
pub const ICON_CENTER_STAGE: SvgPicture = svg_picture!("assets/bento/camera/center-stage.svg");

/// Portrait 6-blade aperture icon baked at compile time from `assets/bento/camera/portrait.svg`.
pub const ICON_PORTRAIT: SvgPicture = svg_picture!("assets/bento/camera/portrait.svg");

/// Optical camera lens emblem baked at compile time from `assets/bento/camera/camera-lens.svg`.
pub const ICON_CAMERA_LENS: SvgPicture = svg_picture!("assets/bento/camera/camera-lens.svg");

/// Iconic AF/AE focus reticle + EV sun baked at compile time from `assets/bento/camera/af-reticle.svg`.
pub const ICON_AF_RETICLE: SvgPicture = svg_picture!("assets/bento/camera/af-reticle.svg");

#[inline]
pub fn icon_center_stage() -> SvgPicture {
    ICON_CENTER_STAGE.clone()
}

#[inline]
pub fn icon_portrait() -> SvgPicture {
    ICON_PORTRAIT.clone()
}

#[inline]
pub fn icon_camera_lens() -> SvgPicture {
    ICON_CAMERA_LENS.clone()
}

#[inline]
pub fn icon_af_reticle() -> SvgPicture {
    ICON_AF_RETICLE.clone()
}

fn stroked(cmds: Vec<VectorPathCmd>, color: ColorRgba, width: f32) -> VectorShape {
    VectorShape::stroked(cmds, color, width)
}

fn filled(cmds: Vec<VectorPathCmd>, color: ColorRgba) -> VectorShape {
    VectorShape::filled(cmds, color)
}

/// Ultra-clean floating Apple Camera aperture / exposure tick ruler (`460 × 30`, zero box rail).
///
/// Parametric so the golden needle tracks the live active focal/exposure preset cleanly.
pub fn minimal_exposure_ruler(is_dark: bool, active_ratio: f32) -> SvgPicture {
    let w = 460.0_f32;
    let h = 30.0_f32;
    let amber = if is_dark {
        ColorRgba::rgb(251, 191, 36)
    } else {
        ColorRgba::rgb(194, 88, 10)
    };
    let tick_minor = if is_dark {
        ColorRgba::rgba(255, 255, 255, 58)
    } else {
        ColorRgba::rgba(29, 29, 31, 56)
    };
    let tick_major = if is_dark {
        ColorRgba::rgba(255, 255, 255, 165)
    } else {
        ColorRgba::rgba(29, 29, 31, 165)
    };

    let mut s = Vec::with_capacity(56);
    let pad_x = 14.0;
    let usable = w - pad_x * 2.0;
    let needle_x = pad_x + usable * active_ratio.clamp(0.10, 0.90);

    let count = 48usize;
    for i in 0..=count {
        let t = i as f32 / count as f32;
        let x = pad_x + usable * t;
        let is_major = i % 8 == 0;
        let is_center = i == count / 2;
        let edge_dist = (t * 2.0 - 1.0).abs();
        let edge_fade = (1.0 - edge_dist * 0.55).clamp(0.25, 1.0);
        let tick_h = if is_center {
            18.0
        } else if is_major {
            14.0
        } else {
            8.0
        };
        let y0 = h - tick_h - 2.0;
        let near_needle = (x - needle_x).abs() < 12.0;
        let base_col = if near_needle {
            amber
        } else if is_major || is_center {
            tick_major
        } else {
            tick_minor
        };
        let faded = alpha(base_col, ((base_col.a as f32) * edge_fade).round() as u8);
        s.push(stroked(
            line_cmds(x, y0, x, y0 + tick_h),
            faded,
            if is_center {
                1.7
            } else if is_major {
                1.35
            } else {
                1.0
            },
        ));
    }

    s.push(filled(
        rounded_rect_cmds(needle_x - 1.5, 5.0, 3.0, h - 7.0, 1.5),
        amber,
    ));
    s.push(filled(circle_cmds(needle_x, 3.0, 2.4), amber));

    SvgPicture::new((0.0, 0.0, w, h), s)
}
