//! CPU-Skia verification of `packages/modules/native-component/example`:
//! - Non-blank paint, `RatingCard` Skia painter pixel diffs on prop mutation, magenta placeholder
//!   pixels for the unregistered component, and typed `onRate`/`onReset` event roundtrip.
//! - Direct `decode_rating_card_props` roundtrip from `rating_card::RatingCardProps::encode_props`.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::ColorRgba;
use nativeview_example_native_component::desktop::{
    decode_rating_card_props, run_native_component_smoke,
};
use nativeview_example_native_component::rating_card::{RatingCardProps, RatingCardVariant};

#[test]
fn skia_headless_smoke_renders_diffs_and_roundtrips_events() {
    let report = run_native_component_smoke(None).expect("Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.card_pixels_distinct);
    assert!(report.placeholder_pixels_ok);
    assert!(report.events_roundtrip_ok);
}

#[test]
fn skia_decoder_matches_generated_rating_card_props_encoder() {
    let accent = ColorRgba::rgb(16, 185, 129);
    let bytes = RatingCardProps::new()
        .with_title("Skia Painter")
        .with_rating(4)
        .with_max_rating(6)
        .with_interactive(false)
        .with_variant(RatingCardVariant::Compact)
        .with_accent_color(accent)
        .with_highlight_opacity(0.75)
        .encode_props()
        .expect("encode RatingCardProps");

    let decoded = decode_rating_card_props(&bytes);
    assert_eq!(decoded.title, "Skia Painter");
    assert_eq!(decoded.rating, 4);
    assert_eq!(decoded.max_rating, 6);
    assert!(!decoded.interactive);
    assert_eq!(decoded.variant, "compact");
    assert_eq!(decoded.accent_rgba, accent.to_u32());
    assert!((decoded.highlight_opacity - 0.75).abs() < 1e-6);
}

#[test]
fn skia_decoder_guards_non_finite_opacity() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let bytes = RatingCardProps::new()
            .with_title("Bad Opacity")
            .with_highlight_opacity(bad)
            .encode_props()
            .expect("encode RatingCardProps");
        let decoded = decode_rating_card_props(&bytes);
        assert!(decoded.highlight_opacity.is_finite());
        assert!((decoded.highlight_opacity - 1.0).abs() < 1e-6);
    }
}
