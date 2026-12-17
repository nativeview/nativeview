use nativeview_store::Rgba;
use nativeview_tables::filter::{ColorMatrix, Filter, FilterList};

use super::*;

fn value(list: &[Filter]) -> String {
    let mut out = String::new();
    write_filter_value(&FilterList::from_slice(list), &mut out);
    out
}

#[test]
fn css_functions() {
    assert_eq!(value(&[]), "none");
    assert_eq!(value(&[Filter::Blur(4.0), Filter::Blur(0.0)]), "blur(4px) blur(0)");
    assert_eq!(
        value(&[
            Filter::Brightness(1.5),
            Filter::Contrast(0.8),
            Filter::Grayscale(1.0),
            Filter::HueRotate(-90.0),
            Filter::Invert(0.25),
            Filter::Opacity(0.5),
            Filter::Saturate(2.0),
            Filter::Sepia(0.75),
        ]),
        "brightness(1.5) contrast(0.8) grayscale(1) hue-rotate(-90deg) invert(0.25) opacity(0.5) saturate(2) sepia(0.75)"
    );
    assert_eq!(
        value(&[Filter::DropShadow { x: -2.0, y: 4.0, blur: 6.0, spread: 0.0, color: Rgba::new(1, 2, 3, 255) }]),
        "drop-shadow(-2px 4px 6px #010203)"
    );
}

#[test]
fn values_are_sanitized_so_the_declaration_stays_valid() {
    // A negative blur or amount would invalidate the whole CSS declaration.
    assert_eq!(value(&[Filter::Blur(-3.0), Filter::Brightness(f32::NAN), Filter::Grayscale(2.0)]), "blur(0) brightness(1) grayscale(1)");
    assert_eq!(value(&[Filter::HueRotate(720.0)]), "hue-rotate(720deg)");
}

#[test]
fn matrices_use_an_svg_color_matrix_data_url() {
    let mut swap = ColorMatrix::IDENTITY;
    swap.0[0] = 0.0;
    swap.0[2] = 1.0;
    let v = value(&[Filter::Matrix(swap), Filter::Blur(2.0)]);
    assert!(v.starts_with("url(\"data:image/svg+xml,"), "{v}");
    assert!(v.contains("color-interpolation-filters='sRGB'"), "{v}");
    assert!(v.contains("values='0 0 1 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 1 0'"), "{v}");
    assert!(v.ends_with("#f\") blur(2px)"), "{v}");
}

#[test]
fn declarations_and_prefixes() {
    let mut out = String::new();
    write_filter_decl(FilterProperty::Backdrop, &FilterList::from([Filter::Blur(14.0), Filter::Saturate(1.8)]), false, &mut out);
    assert_eq!(out, "backdrop-filter:blur(14px) saturate(1.8);-webkit-backdrop-filter:blur(14px) saturate(1.8);");
    out.clear();
    write_filter_decl(FilterProperty::Filter, &FilterList::NONE, false, &mut out);
    assert_eq!(out, "");
    write_filter_decl(FilterProperty::Filter, &FilterList::NONE, true, &mut out);
    assert_eq!(out, "filter:none;");
}

#[test]
fn morphology_directional_blur_and_spread_shadows_use_svg_primitives() {
    let d = value(&[Filter::Dilate { x: 3.0, y: 1.0 }]);
    assert!(d.contains("feMorphology in='SourceGraphic' operator='dilate' radius='3 1'"), "{d}");
    let e = value(&[Filter::Erode { x: 2.0, y: 2.0 }]);
    assert!(e.contains("operator='erode' radius='2 2'"), "{e}");
    // Axis-aligned directional blurs are one-axis Gaussians.
    let v = value(&[Filter::DirectionalBlur { angle: 90.0, blur: 4.0 }]);
    assert!(v.contains("feGaussianBlur stdDeviation='0 4'"), "{v}");
    let h = value(&[Filter::DirectionalBlur { angle: 180.0, blur: 2.0 }]);
    assert!(h.contains("stdDeviation='2 0'"), "{h}");
    // Other angles use a line kernel with a bounded order.
    let k = value(&[Filter::DirectionalBlur { angle: 45.0, blur: 10.0 }]);
    assert!(k.contains("feConvolveMatrix order='25'"), "{k}");
    // A spread shadow (sticker outline) dilates the alpha, floods, and merges under the source.
    let s = value(&[Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 6.0, color: Rgba::WHITE }]);
    assert!(s.contains("feMorphology in='SourceAlpha' operator='dilate' radius='6 6'"), "{s}");
    assert!(s.contains("flood-color='rgb(255,255,255)'"), "{s}");
    assert!(s.contains("feMergeNode in='SourceGraphic'"), "{s}");
    // Without a spread a shadow stays the CSS shorthand.
    assert!(value(&[Filter::DropShadow { x: 1.0, y: 1.0, blur: 1.0, spread: 0.0, color: Rgba::BLACK }]).starts_with("drop-shadow("));
}

#[test]
fn svg_functions_at_their_identity_are_left_out_so_css_functions_keep_animating() {
    // A `url()` in either end of a transition makes browsers swap the whole list discretely.
    let off = [Filter::Blur(0.0), Filter::DirectionalBlur { angle: 90.0, blur: 0.0 }, Filter::Dilate { x: 0.0, y: 0.0 }];
    assert_eq!(value(&off), "blur(0)");
    assert_eq!(value(&[Filter::Matrix(ColorMatrix::IDENTITY), Filter::Erode { x: 0.0, y: 0.0 }]), "none");
    // A spread shadow at zero spread is the CSS shorthand; a transparent one is kept (no url()).
    let shadow = Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: Rgba::TRANSPARENT };
    assert!(value(&[shadow]).starts_with("drop-shadow("));
    // Non-identity values still write their primitive, after the CSS functions before them.
    let on = value(&[Filter::Blur(2.0), Filter::DirectionalBlur { angle: 90.0, blur: 6.0 }]);
    assert!(on.starts_with("blur(2px) url(\"data:"), "{on}");
    assert!(on.contains("stdDeviation='0 6'"), "{on}");
}
