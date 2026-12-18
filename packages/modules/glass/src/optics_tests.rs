use crate::{
    resolve_glass_corner_radius, sanitize_glass_unit, sanitize_merge_spacing, sdf, GlassVariant,
    GLASS_DEFAULT_MERGE_SPACING,
};

#[test]
fn glass_variant_optics_and_sanitizing() {
    let reg = GlassVariant::Regular.resolve_optics(-1.0, -1.0, false);
    assert_eq!(reg.blur_sigma, 12.0);
    assert_eq!(reg.saturation, 1.45);
    assert_eq!(reg.refraction, 0.70);
    assert_eq!(reg.specular, 0.85);

    let clear = GlassVariant::Clear.resolve_optics(-1.0, -1.0, true);
    assert_eq!(clear.blur_sigma, 4.0);
    assert_eq!(clear.refraction, 0.85);
    assert!(clear.specular > GlassVariant::Clear.default_specular());
    assert!(clear.brightness > reg.brightness);

    let tinted = GlassVariant::Tinted.resolve_optics(0.25, 0.5, false);
    assert_eq!(tinted.refraction, 0.25);
    assert_eq!(tinted.specular, 0.5);
    assert!(GlassVariant::Tinted.effective_tint(None).is_some());
    assert!(GlassVariant::Regular.effective_tint(None).is_none());

    let container = GlassVariant::Container.resolve_optics(1.0, 1.0, true);
    assert_eq!(container.blur_sigma, 0.0);
    assert_eq!(container.refraction, 0.0);
    assert!(GlassVariant::Container.is_container());

    assert_eq!(sanitize_glass_unit(f32::NAN, 0.7), 0.7);
    assert_eq!(sanitize_glass_unit(2.5, 0.7), 1.0);
    assert_eq!(sanitize_merge_spacing(-5.0), GLASS_DEFAULT_MERGE_SPACING);
    assert_eq!(sanitize_merge_spacing(250.0), 128.0);
    assert_eq!(resolve_glass_corner_radius(-1.0, 30.0, 40.0, 20.0), 10.0);
    assert_eq!(resolve_glass_corner_radius(6.0, 30.0, 40.0, 20.0), 6.0);
}

#[test]
fn sdf_rounded_box_and_smooth_union() {
    // Center of a 100x40 pill (r=20) is at distance -20.
    let center = sdf::sd_rounded_box(0.0, 0.0, 50.0, 20.0, 20.0);
    assert!((center - (-20.0)).abs() < 1e-4);
    // Boundary point on right edge is at distance 0.
    let edge = sdf::sd_rounded_box(50.0, 0.0, 50.0, 20.0, 20.0);
    assert!(edge.abs() < 1e-4);
    // Superellipse matches circular at exponent=2.
    let se2 = sdf::sd_superellipse_box(42.0, 12.0, 50.0, 20.0, 20.0, 2.0);
    let circ = sdf::sd_rounded_box(42.0, 12.0, 50.0, 20.0, 20.0);
    assert!((se2 - circ).abs() < 1e-4);

    // Smooth-union strictly bridges two nearby shapes separated by 8 px when k = 24 px.
    let d_left = sdf::sd_rounded_box(24.0, 0.0, 20.0, 20.0, 20.0); // 4 px outside left pill
    let d_right = sdf::sd_rounded_box(-24.0, 0.0, 20.0, 20.0, 20.0); // 4 px outside right pill
    let hard = d_left.min(d_right);
    let merged = sdf::smin_poly(d_left, d_right, 24.0);
    assert!(hard > 0.0);
    assert!(merged < 0.0, "smooth union must bridge midpoint between nearby glass pills: {merged}");
}

#[test]
fn lens_displacement_and_png_encoding() {
    // Center is flat (zero displacement); near left edge bends inward (+x).
    let (cx, cy) = sdf::lens_displacement_at(60.0, 30.0, 120.0, 60.0, 20.0, true, 0.8);
    assert_eq!((cx, cy), (0.0, 0.0));
    let (lx, _ly) = sdf::lens_displacement_at(3.0, 30.0, 120.0, 60.0, 20.0, true, 0.8);
    assert!(lx > 0.1, "left bevel must refract inward (+x), got {lx}");
    let (rx, _ry) = sdf::lens_displacement_at(117.0, 30.0, 120.0, 60.0, 20.0, true, 0.8);
    assert!(rx < -0.1, "right bevel must refract inward (-x), got {rx}");

    let png = sdf::encode_lens_displacement_png(32, 16, 120.0, 60.0, 20.0, true, 0.8);
    assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
}
