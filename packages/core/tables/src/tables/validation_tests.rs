use std::sync::Arc;

use nativeview_store::{FlatResource, Rgba};

use crate::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit};
use crate::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};

use super::*;

#[test]
fn background_fill_and_grid_tracks_reject_non_finite_and_negative_domain_floats() {
    let red = nativeview_abi::ColorRgba::rgb(255, 0, 0);
    let blue = nativeview_abi::ColorRgba::rgb(0, 0, 255);
    let ok_stops = Arc::from([GradientStop::new(0.0, red), GradientStop::new(1.0, blue)]);

    // 1. BackgroundFillRes: NaN, +inf, -inf in angle / center / radius / stop offset, and negative radius.
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        // Wire validation rejects non-finite linear angle and stop offset.
        assert!(!BackgroundFillRes::validate(&[1, bad.to_bits(), 0]));
        assert!(!BackgroundFillRes::validate(&[
            1,
            90.0f32.to_bits(),
            1,
            bad.to_bits(),
            red.to_u32(),
        ]));
        // Wire validation rejects non-finite radial center_x, center_y, radius, and stop offset.
        assert!(!BackgroundFillRes::validate(&[
            2,
            bad.to_bits(),
            0.5f32.to_bits(),
            1.0f32.to_bits(),
            0,
        ]));
        assert!(!BackgroundFillRes::validate(&[
            2,
            0.5f32.to_bits(),
            bad.to_bits(),
            1.0f32.to_bits(),
            0,
        ]));
        assert!(!BackgroundFillRes::validate(&[
            2,
            0.5f32.to_bits(),
            0.5f32.to_bits(),
            bad.to_bits(),
            0,
        ]));
        assert!(!BackgroundFillRes::validate(&[
            2,
            0.5f32.to_bits(),
            0.5f32.to_bits(),
            1.0f32.to_bits(),
            1,
            bad.to_bits(),
            red.to_u32(),
        ]));

        // Producer `write_words` rejects directly-constructed invalid fills and leaves `out` untouched.
        let mut out = vec![0xDEAD_BEEFu32];
        let bad_lin = BackgroundFillRes(BackgroundFill::Linear(LinearGradient {
            angle_deg: bad,
            stops: Arc::clone(&ok_stops),
        }));
        assert!(!bad_lin.write_words(&mut out));
        assert_eq!(out, vec![0xDEAD_BEEF]);

        let bad_stop = BackgroundFillRes(BackgroundFill::Linear(LinearGradient {
            angle_deg: 45.0,
            stops: Arc::from([GradientStop { offset: bad, color: red }]),
        }));
        assert!(!bad_stop.write_words(&mut out));
        assert_eq!(out, vec![0xDEAD_BEEF]);

        let bad_rad = BackgroundFillRes(BackgroundFill::Radial(RadialGradient {
            center_x: 0.5,
            center_y: 0.5,
            radius: bad,
            stops: Arc::clone(&ok_stops),
        }));
        assert!(!bad_rad.write_words(&mut out));
        assert_eq!(out, vec![0xDEAD_BEEF]);
    }

    // Negative radial radius rejected on both wire validate and producer write_words
    // (without reserving capacity on an empty output buffer).
    assert!(!BackgroundFillRes::validate(&[
        2,
        0.5f32.to_bits(),
        0.5f32.to_bits(),
        (-0.01f32).to_bits(),
        0,
    ]));
    let mut empty_out = Vec::new();
    let neg_rad = BackgroundFillRes(BackgroundFill::Radial(RadialGradient {
        center_x: 0.5,
        center_y: 0.5,
        radius: -1.0,
        stops: ok_stops,
    }));
    assert!(!neg_rad.write_words(&mut empty_out));
    assert_eq!(empty_out.capacity(), 0, "pre-validation must not reserve on invalid fill");
    let mut out = vec![7u32];
    assert!(!neg_rad.write_words(&mut out));
    assert_eq!(out, vec![7]);

    // Zero radial radius (degenerate point gradient) stays valid.
    assert!(BackgroundFillRes::validate(&[
        2,
        0.5f32.to_bits(),
        0.5f32.to_bits(),
        0.0f32.to_bits(),
        0,
    ]));

    // WideSolid (tag = 3): valid Display P3 & HDR LinearSrgb round-trip; rejects bad space,
    // NaN/Inf, -0.0, wrong word length, and out-of-range alpha.
    use crate::wide_color::{ColorSpace, WideColor};
    let mut wide_words = Vec::new();
    let hdr_p3 = BackgroundFillRes(BackgroundFill::WideSolid(WideColor::new(
        1.5,
        -0.0,
        0.25,
        0.75,
        ColorSpace::LinearDisplayP3,
    )));
    assert!(hdr_p3.write_words(&mut wide_words));
    assert_eq!(wide_words.len(), 6);
    assert_eq!(wide_words[3], 0.0f32.to_bits(), "-0.0 must canonicalize to +0.0");
    assert!(BackgroundFillRes::validate(&wide_words));
    assert!(!BackgroundFillRes::validate(&[3, 99, 0, 0, 0, 1.0f32.to_bits()]));
    assert!(!BackgroundFillRes::validate(&[3, 1, (-0.0f32).to_bits(), 0, 0, 1.0f32.to_bits()]));
    assert!(!BackgroundFillRes::validate(&[3, 1, f32::NAN.to_bits(), 0, 0, 1.0f32.to_bits()]));
    assert!(!BackgroundFillRes::validate(&[3, 1, 0, 0, 0, 1.5f32.to_bits()]));
    assert!(!BackgroundFillRes::validate(&[3, 1, 0, 0, 0]));
    let bad_wide = BackgroundFillRes(BackgroundFill::WideSolid(WideColor {
        r: f32::INFINITY,
        g: 0.0,
        b: 0.0,
        a: 1.0,
        space: ColorSpace::DisplayP3,
    }));
    assert!(!bad_wide.write_words(&mut Vec::new()));

    // 2. GridTracks: NaN, +inf, -inf in Px/Percent/Fr and negative Fr (top-level, MinMax, Repeat).
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        // Raw wire words: tag 1 (Px), tag 2 (Percent), tag 3 (Fr), tag 4 (MinMax), tag 5 (Repeat).
        for tag in 1u32..=3 {
            assert!(!GridTracks::validate(&[1, tag, bad.to_bits(), 0]));
            assert!(!GridTracks::validate(&[
                1,
                5 | (tag << 4) | (2u32 << 16),
                bad.to_bits(),
                0,
            ]));
            assert!(!GridTracks::validate(&[
                1,
                4 | (tag << 7) | (1u32 << 10),
                bad.to_bits(),
                10.0f32.to_bits(),
            ]));
            assert!(!GridTracks::validate(&[
                1,
                4 | (1u32 << 7) | (tag << 10),
                10.0f32.to_bits(),
                bad.to_bits(),
            ]));
        }

        // Producer `write_words` rejects non-finite tracks and truncates back cleanly.
        for track in [
            GridTrack::Px(bad),
            GridTrack::Percent(bad),
            GridTrack::Fr(bad),
            GridTrack::MinMax(GridTrackUnit::Px(bad), GridTrackUnit::Fr(1.0)),
            GridTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(bad)),
            GridTrack::Repeat(2, GridSingleTrack::Px(bad)),
            GridTrack::Repeat(2, GridSingleTrack::Fr(bad)),
            GridTrack::Repeat(
                2,
                GridSingleTrack::MinMax(GridTrackUnit::Percent(bad), GridTrackUnit::Auto),
            ),
        ] {
            let mut buf = vec![42u32];
            assert!(!GridTracks::new(vec![track]).write_words(&mut buf));
            assert_eq!(buf, vec![42]);
        }
    }

    // Negative Px/Percent/Fr breadths and Repeat(0, ...) rejected everywhere (wire & write_words).
    for tag in 1u32..=3 {
        assert!(!GridTracks::validate(&[1, tag, (-50.0f32).to_bits(), 0]));
        assert!(!GridTracks::validate(&[
            1,
            5 | (tag << 4) | (3u32 << 16),
            (-10.0f32).to_bits(),
            0,
        ]));
        assert!(!GridTracks::validate(&[
            1,
            4 | (tag << 7) | (1u32 << 10),
            (-1.0f32).to_bits(),
            10.0f32.to_bits(),
        ]));
        assert!(!GridTracks::validate(&[
            1,
            4 | (1u32 << 7) | (tag << 10),
            0.0f32.to_bits(),
            (-2.0f32).to_bits(),
        ]));
    }
    // Repeat(0, ...) rejected on wire for every single-track variant.
    assert!(!GridTracks::validate(&[1, 5, 0, 0])); // Repeat(0, Auto)
    assert!(!GridTracks::validate(&[1, 5 | (1 << 4), 100.0f32.to_bits(), 0])); // Repeat(0, Px)
    assert!(!GridTracks::validate(&[1, 5 | (3 << 4), 1.0f32.to_bits(), 0])); // Repeat(0, Fr)
    assert!(!GridTracks::validate(&[
        1,
        5 | (4 << 4) | (1 << 7) | (3 << 10),
        10.0f32.to_bits(),
        1.0f32.to_bits(),
    ])); // Repeat(0, MinMax)

    for invalid_track in [
        GridTrack::Px(-50.0),
        GridTrack::Percent(-10.0),
        GridTrack::Fr(-1.0),
        GridTrack::MinMax(GridTrackUnit::Px(-50.0), GridTrackUnit::Fr(1.0)),
        GridTrack::MinMax(GridTrackUnit::Percent(-10.0), GridTrackUnit::Auto),
        GridTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(-0.25)),
        GridTrack::Repeat(2, GridSingleTrack::Px(-50.0)),
        GridTrack::Repeat(2, GridSingleTrack::Percent(-10.0)),
        GridTrack::Repeat(3, GridSingleTrack::Fr(-1.0)),
        GridTrack::Repeat(
            3,
            GridSingleTrack::MinMax(GridTrackUnit::Fr(-0.1), GridTrackUnit::Auto),
        ),
        GridTrack::Repeat(0, GridSingleTrack::Auto),
        GridTrack::Repeat(0, GridSingleTrack::Px(100.0)),
        GridTrack::Repeat(0, GridSingleTrack::Fr(1.0)),
    ] {
        let mut empty_buf = Vec::new();
        assert!(!GridTracks::new(vec![invalid_track]).write_words(&mut empty_buf));
        assert_eq!(
            empty_buf.capacity(),
            0,
            "pre-validation must not reserve on invalid track {invalid_track:?}"
        );
        let mut buf = vec![99u32];
        assert!(!GridTracks::new(vec![invalid_track]).write_words(&mut buf));
        assert_eq!(buf, vec![99]);
    }

    // Valid finite tracks including 0px / 0% / 0fr / Repeat(1, ...) pass both write_words and validate.
    let valid_tracks = GridTracks::new(vec![
        GridTrack::Px(0.0),
        GridTrack::Px(100.0),
        GridTrack::Percent(0.0),
        GridTrack::Percent(25.0),
        GridTrack::Fr(0.0),
        GridTrack::Fr(1.5),
        GridTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(1.0)),
        GridTrack::Repeat(1, GridSingleTrack::Auto),
        GridTrack::Repeat(3, GridSingleTrack::Fr(1.0)),
    ]);
    let mut valid_buf = Vec::new();
    assert!(valid_tracks.write_words(&mut valid_buf));
    assert!(GridTracks::validate(&valid_buf));

    // 3. BoxShadows: NaN/+inf/-inf geometry, negative blur_radius, invalid wire inset > 1,
    //    and zero-reserve pre-validation on invalid producer inputs.
    let black = Rgba::BLACK;
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for field_idx in 0..4usize {
            let mut raw = [1u32, 0, 0, 0, 0, black.0, 0];
            raw[1 + field_idx] = bad.to_bits();
            assert!(!BoxShadows::validate(&raw));
        }
        for bad_shadow in [
            BoxShadow { offset_x: bad, offset_y: 0.0, blur_radius: 0.0, spread_radius: 0.0, color: black, inset: false },
            BoxShadow { offset_x: 0.0, offset_y: bad, blur_radius: 0.0, spread_radius: 0.0, color: black, inset: false },
            BoxShadow { offset_x: 0.0, offset_y: 0.0, blur_radius: bad, spread_radius: 0.0, color: black, inset: false },
            BoxShadow { offset_x: 0.0, offset_y: 0.0, blur_radius: 0.0, spread_radius: bad, color: black, inset: false },
        ] {
            let mut empty_out = Vec::new();
            assert!(!BoxShadows::new(vec![bad_shadow]).write_words(&mut empty_out));
            assert_eq!(empty_out.capacity(), 0, "BoxShadows::write_words must not reserve on invalid float");
            let mut out = vec![0xCAFEu32];
            assert!(!BoxShadows::new(vec![bad_shadow]).write_words(&mut out));
            assert_eq!(out, vec![0xCAFE]);
        }
    }
    // Negative blur_radius rejected on wire validate and producer write_words without reserving.
    assert!(!BoxShadows::validate(&[
        1,
        0,
        0,
        (-0.5f32).to_bits(),
        0,
        black.0,
        0,
    ]));
    let neg_blur = BoxShadow {
        offset_x: 1.0,
        offset_y: 2.0,
        blur_radius: -0.5,
        spread_radius: 0.0,
        color: black,
        inset: false,
    };
    let mut empty_sh = Vec::new();
    assert!(!BoxShadows::new(vec![neg_blur]).write_words(&mut empty_sh));
    assert_eq!(empty_sh.capacity(), 0, "BoxShadows::write_words must not reserve on negative blur");
    let mut non_empty_sh = vec![123u32];
    assert!(!BoxShadows::new(vec![neg_blur]).write_words(&mut non_empty_sh));
    assert_eq!(non_empty_sh, vec![123]);

    // Invalid wire inset flag (> 1) rejected by BoxShadows::validate.
    assert!(!BoxShadows::validate(&[1, 0, 0, 0, 0, black.0, 2]));
    assert!(!BoxShadows::validate(&[1, 0, 0, 0, 0, black.0, u32::MAX]));

    // Multi-element [valid, invalid] list fails pre-validation without reserving or partial writes.
    assert!(!BoxShadows::validate(&[
        2,
        0, 0, 0, 0, black.0, 0,
        0, 0, (-1.0f32).to_bits(), 0, black.0, 0,
    ]));
    let mixed_shadows = BoxShadows::new(vec![BoxShadow::new(0.0, 4.0, 8.0, black), neg_blur]);
    let mut empty_mixed = Vec::new();
    assert!(!mixed_shadows.write_words(&mut empty_mixed));
    assert_eq!(empty_mixed.capacity(), 0, "multi-element invalid tail must not reserve");
    let mut existing_mixed = vec![0xBEEFu32];
    assert!(!mixed_shadows.write_words(&mut existing_mixed));
    assert_eq!(existing_mixed, vec![0xBEEF]);

    // Valid BoxShadows including 0 blur, negative offsets/spread, and inset=true pass.
    let valid_shadows = BoxShadows::new(vec![
        BoxShadow {
            offset_x: -4.0,
            offset_y: -2.0,
            blur_radius: 0.0,
            spread_radius: -1.5,
            color: Rgba::new(10, 20, 30, 128),
            inset: true,
        },
        BoxShadow::new(0.0, 4.0, 12.0, Rgba::BLACK),
    ]);
    let mut valid_sh_buf = Vec::new();
    assert!(valid_shadows.write_words(&mut valid_sh_buf));
    assert!(BoxShadows::validate(&valid_sh_buf));
}
