//! CSS `mask-image` / `-webkit-mask-image` / `mask-mode` serialization for [`MaskImageView`].

use nativeview_abi::num::write_f32;
use nativeview_store::{NodeStore, ResourceId};
use nativeview_tables::tables::{MaskImage, MaskImageRes, MaskImageView, MaskMode};

use super::mask_cutout::{write_cutout_mask_decls, write_cutout_mask_value};
use super::{write_conic, write_linear, write_stops};
use crate::css::canonical_f32;

/// Serializes the CSS `<mask-image>` value (`linear-gradient(...)`, `radial-gradient(...)`,
/// `conic-gradient(...)`, or `url("...")`) of `mask` into `out`.
pub fn write_mask_value(mask: &MaskImageView<'_>, out: &mut String) {
    match *mask {
        MaskImageView::Linear { angle_deg, stops, .. } => {
            write_linear(angle_deg, stops.iter(), out);
        }
        MaskImageView::Radial {
            cx,
            cy,
            rx,
            ry,
            stops,
            ..
        } => {
            let pct = |v: f32| if v.is_finite() { v * 100.0 } else { 50.0 };
            let rad_pct = |v: f32| if v.is_finite() { v.max(0.0) * 50.0 } else { 50.0 };
            out.push_str("radial-gradient(");
            write_f32(out, canonical_f32(rad_pct(rx)));
            out.push_str("% ");
            write_f32(out, canonical_f32(rad_pct(ry)));
            out.push_str("% at ");
            write_f32(out, canonical_f32(pct(cx)));
            out.push_str("% ");
            write_f32(out, canonical_f32(pct(cy)));
            out.push('%');
            write_stops(stops.iter(), out);
            out.push(')');
        }
        MaskImageView::Conic {
            cx,
            cy,
            start_angle_rad,
            stops,
            ..
        } => {
            write_conic((cx, cy), start_angle_rad, stops.iter(), out);
        }
        MaskImageView::Image { uri, .. } => {
            if MaskImage::is_valid_uri(uri) {
                out.push_str("url(\"");
                out.push_str(uri);
                out.push_str("\")");
            } else {
                out.push_str("none");
            }
        }
        MaskImageView::Cutout { clip_to_box, shapes, .. } => {
            let _ = write_cutout_mask_value(shapes, clip_to_box, out);
        }
    }
}

/// Emits `mask-image`, `-webkit-mask-image`, optional image sizing/repeat, and `mask-mode`
/// declarations for `mask`.
pub fn write_mask_decls(mask: &MaskImageView<'_>, is_patch: bool, out: &mut String) {
    if let MaskImageView::Cutout { clip_to_box, shapes, .. } = *mask {
        write_cutout_mask_decls(shapes, clip_to_box, is_patch, out);
        return;
    }
    out.push_str("mask-image:");
    write_mask_value(mask, out);
    out.push_str(";-webkit-mask-image:");
    write_mask_value(mask, out);
    out.push(';');
    if is_patch {
        out.push_str(
            "mask-size:100% 100%;-webkit-mask-size:100% 100%;mask-position:0 0;-webkit-mask-position:0 0;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add;-webkit-mask-composite:source-over;mask-clip:border-box;-webkit-mask-clip:border-box;",
        );
    } else if matches!(mask, MaskImageView::Image { .. }) {
        out.push_str(
            "mask-size:100% 100%;-webkit-mask-size:100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;",
        );
    }
    match mask.mode() {
        MaskMode::Luminance => out.push_str("mask-mode:luminance;"),
        MaskMode::Alpha if is_patch => out.push_str("mask-mode:alpha;"),
        MaskMode::Alpha => {}
    }
}

/// Emits CSS mask declarations for a `Visual::MASK_IMAGE` resource id.
pub fn write_mask_res_decls(
    store: &NodeStore,
    rid: ResourceId,
    is_patch: bool,
    out: &mut String,
) {
    if rid.is_none() {
        if is_patch {
            out.push_str(
                "mask-image:none;-webkit-mask-image:none;mask-size:100% 100%;-webkit-mask-size:100% 100%;mask-position:0 0;-webkit-mask-position:0 0;mask-composite:add;-webkit-mask-composite:source-over;mask-clip:border-box;-webkit-mask-clip:border-box;",
            );
        }
        return;
    }
    if let Some(mask) = store.resource::<MaskImageRes>(rid) {
        write_mask_decls(&mask, is_patch, out);
    }
}
