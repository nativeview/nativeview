use std::sync::Arc;

use nativeview_store::{FlatResource, Length, Rgba, ValidatedWords};

use crate::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit, RepeatCount};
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

    // 2. GridTracks: NaN, +inf, -inf in Px/Percent/Fr/FitContent and negative breadths
    //    (top-level, MinMax, Repeat), plus dynamic auto-fill/auto-fit, multi-track repeat,
    //    nested min()/max(), and the S6 subgrid sentinel.
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        // Raw wire words: tags 1 (Px), 2 (Percent), 3 (Fr), 6 (FitContentPx), 7 (FitContentPct),
        // tag 8 (MinMax), tag 15 (Repeat).
        for tag in [1u32, 2, 3, 6, 7] {
            assert!(!GridTracks::validate(&[1, tag, bad.to_bits()]));
            assert!(!GridTracks::validate(&[
                1,
                15 | (1u32 << 6) | (2u32 << 16),
                2,
                tag,
                bad.to_bits(),
            ]));
        }
        for unit in 1u32..=3 {
            assert!(!GridTracks::validate(&[
                1,
                8 | (unit << 4) | (1u32 << 8),
                bad.to_bits(),
                10.0f32.to_bits(),
            ]));
            assert!(!GridTracks::validate(&[
                1,
                8 | (1u32 << 4) | (unit << 8),
                10.0f32.to_bits(),
                bad.to_bits(),
            ]));
        }

        // Producer `write_words` rejects non-finite tracks and truncates back cleanly.
        for track in [
            GridTrack::Px(bad),
            GridTrack::Percent(bad),
            GridTrack::Fr(bad),
            GridTrack::FitContentPx(bad),
            GridTrack::FitContentPercent(bad),
            GridTrack::MinMax(GridTrackUnit::Px(bad), GridTrackUnit::Fr(1.0)),
            GridTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(bad)),
            GridTrack::repeat(2, GridSingleTrack::Px(bad)),
            GridTrack::repeat(2, GridSingleTrack::Fr(bad)),
            GridTrack::repeat(
                2,
                GridSingleTrack::MinMax(GridTrackUnit::Percent(bad), GridTrackUnit::Auto),
            ),
            GridTrack::repeat_auto_fill([GridSingleTrack::Px(bad)]),
        ] {
            let mut buf = vec![42u32];
            assert!(!GridTracks::new(vec![track]).write_words(&mut buf));
            assert_eq!(buf, vec![42]);
        }
    }

    // Negative Px/Percent/Fr/FitContent breadths and Repeat(Fixed(0), ...) rejected everywhere.
    for tag in [1u32, 2, 3, 6, 7] {
        assert!(!GridTracks::validate(&[1, tag, (-50.0f32).to_bits()]));
        assert!(!GridTracks::validate(&[
            1,
            15 | (1u32 << 6) | (3u32 << 16),
            2,
            tag,
            (-10.0f32).to_bits(),
        ]));
    }
    for unit in 1u32..=3 {
        assert!(!GridTracks::validate(&[
            1,
            8 | (unit << 4) | (1u32 << 8),
            (-1.0f32).to_bits(),
            10.0f32.to_bits(),
        ]));
        assert!(!GridTracks::validate(&[
            1,
            8 | (1u32 << 4) | (unit << 8),
            0.0f32.to_bits(),
            (-2.0f32).to_bits(),
        ]));
    }
    // Repeat(Fixed(0), ...), AutoFill with non-zero rep count, empty pattern, and bad subgrid rejected.
    assert!(!GridTracks::validate(&[1, 15 | (1 << 6), 1, 0])); // Fixed(0)
    assert!(!GridTracks::validate(&[1, 15 | (1 << 4) | (1 << 6) | (2 << 16), 1, 0])); // AutoFill with count=2
    assert!(!GridTracks::validate(&[1, 15 | (1 << 4), 0])); // pattern_len=0
    assert!(!GridTracks::validate(&[GRID_TRACKS_FLAG_SUBGRID, 0])); // subgrid trailing word
    assert!(!GridTracks::validate(&[GRID_TRACKS_FLAG_SUBGRID | 1])); // subgrid non-zero count

    for invalid_track in [
        GridTrack::Px(-50.0),
        GridTrack::Percent(-10.0),
        GridTrack::Fr(-1.0),
        GridTrack::FitContentPx(-5.0),
        GridTrack::FitContentPercent(-1.0),
        GridTrack::Min(Length::AUTO, Length::percent(100.0)),
        GridTrack::Min(Length::points(-10.0), Length::percent(100.0)),
        GridTrack::MinMax(GridTrackUnit::Px(-50.0), GridTrackUnit::Fr(1.0)),
        GridTrack::MinMax(GridTrackUnit::Percent(-10.0), GridTrackUnit::Auto),
        GridTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(-0.25)),
        GridTrack::Repeat(RepeatCount::Fixed(2), Arc::from([GridSingleTrack::Px(-50.0)])),
        GridTrack::Repeat(RepeatCount::Fixed(2), Arc::from([GridSingleTrack::Percent(-10.0)])),
        GridTrack::Repeat(RepeatCount::Fixed(3), Arc::from([GridSingleTrack::Fr(-1.0)])),
        GridTrack::Repeat(
            RepeatCount::Fixed(3),
            Arc::from([GridSingleTrack::MinMax(GridTrackUnit::Fr(-0.1), GridTrackUnit::Auto)]),
        ),
        GridTrack::Repeat(RepeatCount::Fixed(0), Arc::from([GridSingleTrack::Auto])),
        GridTrack::Repeat(RepeatCount::AutoFill, Arc::from([])),
    ] {
        let mut empty_buf = Vec::new();
        assert!(!GridTracks::new(vec![invalid_track.clone()]).write_words(&mut empty_buf));
        assert_eq!(
            empty_buf.capacity(),
            0,
            "pre-validation must not reserve on invalid track {invalid_track:?}"
        );
        let mut buf = vec![99u32];
        assert!(!GridTracks::new(vec![invalid_track]).write_words(&mut buf));
        assert_eq!(buf, vec![99]);
    }

    // Valid finite tracks including dynamic auto-fill/auto-fit, multi-track repeat, nested min/max,
    // fit-content, min-content, max-content, and the S6 subgrid sentinel pass write_words & validate.
    let valid_tracks = GridTracks::new(vec![
        GridTrack::Px(0.0),
        GridTrack::Px(100.0),
        GridTrack::Percent(0.0),
        GridTrack::Percent(25.0),
        GridTrack::Fr(0.0),
        GridTrack::Fr(1.5),
        GridTrack::MinContent,
        GridTrack::MaxContent,
        GridTrack::FitContentPx(200.0),
        GridTrack::FitContentPercent(50.0),
        GridTrack::Min(Length::points(240.0), Length::percent(100.0)),
        GridTrack::MinMax(
            GridTrackUnit::Min(Length::points(240.0), Length::percent(100.0)),
            GridTrackUnit::Fr(1.0),
        ),
        GridTrack::repeat(1, GridSingleTrack::Auto),
        GridTrack::repeat_many(
            RepeatCount::Fixed(2),
            [GridSingleTrack::px(80.0), GridSingleTrack::fr(1.0)],
        ),
        GridTrack::repeat_auto_fill([GridSingleTrack::MinMax(
            GridTrackUnit::Min(Length::points(240.0), Length::percent(100.0)),
            GridTrackUnit::Fr(1.0),
        )]),
        GridTrack::repeat_auto_fit([GridSingleTrack::minmax(
            GridTrackUnit::Px(180.0),
            GridTrackUnit::Fr(1.0),
        )]),
    ]);
    let mut valid_buf = Vec::new();
    assert!(valid_tracks.write_words(&mut valid_buf));
    assert!(GridTracks::validate(&valid_buf));
    let view = GridTracks::view(ValidatedWords::try_new(&valid_buf).expect("valid"));
    assert!(!view.is_subgrid());
    assert_eq!(view.len(), 16);

    let mut subgrid_buf = Vec::new();
    assert!(GridTracks::subgrid().write_words(&mut subgrid_buf));
    assert_eq!(subgrid_buf, vec![GRID_TRACKS_FLAG_SUBGRID]);
    assert!(GridTracks::validate(&subgrid_buf));
    let subgrid_view = GridTracks::view(ValidatedWords::try_new(&subgrid_buf).expect("subgrid"));
    assert!(subgrid_view.is_subgrid());
    assert!(!subgrid_view.is_empty());
    assert_eq!(subgrid_view.len(), 0);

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

#[test]
fn mask_image_res_roundtrip_and_strict_adversarial_validation() {
    use crate::paint::GradientStop;
    use crate::tables::{MaskImage, MaskImageRes, MaskImageView, MaskMode};
    use nativeview_abi::{
        ColorRgba, NV_MASK_IMAGE_TAG_CONIC, NV_MASK_IMAGE_TAG_IMAGE, NV_MASK_IMAGE_TAG_LINEAR,
        NV_MASK_IMAGE_TAG_RADIAL, NV_MASK_MODE_LUMINANCE,
    };

    let stops = [
        GradientStop::new(0.0, ColorRgba::BLACK),
        GradientStop::new(0.5, ColorRgba::rgba(255, 255, 255, 128)),
        GradientStop::new(1.0, ColorRgba::TRANSPARENT),
    ];

    // 1. Valid Linear, Radial, Conic (including off-box center), and Image (Alpha + Luminance).
    let cases = [
        MaskImage::linear(180.0, stops),
        MaskImage::linear(45.0, stops).with_mode(MaskMode::Luminance),
        MaskImage::radial(0.5, 0.5, 1.0, 0.75, stops),
        MaskImage::radial(-0.25, 1.25, 0.0, 0.0, stops).with_mode(MaskMode::Luminance),
        MaskImage::conic_deg(-0.5, 1.5, 90.0, stops),
        MaskImage::image("https://cdn.example.com/mask.png"),
        MaskImage::image("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=").with_mode(MaskMode::Luminance),
    ];
    for mask in &cases {
        let mut buf = Vec::new();
        assert!(MaskImageRes(mask.clone()).write_words(&mut buf), "valid mask failed: {mask:?}");
        assert!(MaskImageRes::validate(&buf), "written words failed validate: {mask:?}");
        let vw = MaskImageRes::view(ValidatedWords::try_new(&buf).expect("valid"));
        assert_eq!(vw.mode(), mask.mode);
        assert_eq!(vw.to_owned(), *mask);
    }

    // Verify exact Image zero-copy view.
    let mut img_buf = Vec::new();
    assert!(MaskImageRes(MaskImage::image("assets/fade.svg")).write_words(&mut img_buf));
    let vw = MaskImageRes::view(ValidatedWords::try_new(&img_buf).unwrap());
    assert!(matches!(vw, MaskImageView::Image { mode: MaskMode::Alpha, uri: "assets/fade.svg" }));

    // 2. Zero-reserve-on-invalid producer inputs.
    let bad_masks = [
        MaskImage::linear(f32::NAN, stops),
        MaskImage::linear(f32::INFINITY, stops),
        MaskImage::linear(180.0, [GradientStop::new(0.0, ColorRgba::BLACK)]),
        MaskImage::linear(180.0, [
            GradientStop::new(0.6, ColorRgba::BLACK),
            GradientStop::new(0.4, ColorRgba::TRANSPARENT),
        ]),
        MaskImage::linear(180.0, [
            GradientStop { offset: -0.1, color: ColorRgba::BLACK },
            GradientStop::new(1.0, ColorRgba::TRANSPARENT),
        ]),
        MaskImage::linear(180.0, [
            GradientStop::new(0.0, ColorRgba::BLACK),
            GradientStop { offset: 1.1, color: ColorRgba::TRANSPARENT },
        ]),
        MaskImage::radial(0.5, 0.5, -0.1, 1.0, stops),
        MaskImage::radial(0.5, 0.5, 1.0, f32::NAN, stops),
        MaskImage::conic(f32::INFINITY, 0.5, 0.0, stops),
        MaskImage::conic(0.5, 0.5, f32::NAN, stops),
        MaskImage::image(""),
        MaskImage::image("a".repeat(4097)),
        MaskImage::image("bad\0null.png"),
        MaskImage::image("bad\nline.png"),
        MaskImage::image("bad)close.png"),
        MaskImage::image("bad\"quote.png"),
        MaskImage::image("bad'sq.png"),
        MaskImage::image("bad\\slash.png"),
        MaskImage::image("bad</style>.png"),
        MaskImage::image("javascript:alert(1)"),
        MaskImage::image("\u{FEFF}javascript:alert(1)"),
        MaskImage::image("  \u{FEFF}/mask.png"),
        MaskImage::image("\u{00A0}javascript:alert(1)"),
        MaskImage::image("\u{2003}javascript:alert(1)"),
        MaskImage::image("   "),
        MaskImage::image("data:text/html,<script>alert(1)</script>"),
        MaskImage::image("  DATA: text/html;base64,PHNjcmlwdD4="),
        MaskImage::image("data:application/xhtml+xml,<svg/>"),
    ];
    for bad in bad_masks {
        let mut empty = Vec::new();
        assert!(!MaskImageRes(bad.clone()).write_words(&mut empty), "must reject {bad:?}");
        assert_eq!(empty.capacity(), 0, "must not reserve on invalid mask {bad:?}");
        let mut sentinel = vec![0xDEAD_BEEFu32];
        assert!(!MaskImageRes(bad).write_words(&mut sentinel));
        assert_eq!(sentinel, vec![0xDEAD_BEEF]);
    }

    // 3. Adversarial wire payloads.
    let s0 = 0.0f32.to_bits();
    let s1 = 1.0f32.to_bits();
    let blk = ColorRgba::BLACK.to_u32();
    // Empty, unknown tag, unknown mode, non-zero reserved upper bits, trailing words.
    assert!(!MaskImageRes::validate(&[]));
    assert!(!MaskImageRes::validate(&[0, s0, 2, s0, blk, s1, blk]));
    assert!(!MaskImageRes::validate(&[6, s0, 2, s0, blk, s1, blk]));
    assert!(!MaskImageRes::validate(&[5, s0, 2, s0, blk, s1, blk]));
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_LINEAR | (2 << 8), s0, 2, s0, blk, s1, blk]));
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_LINEAR | (1 << 16), s0, 2, s0, blk, s1, blk]));
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_LINEAR, s0, 2, s0, blk, s1, blk, 0])); // trailing
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_RADIAL, s0, s0, (-1.0f32).to_bits(), s1, 2, s0, blk, s1, blk]));
    assert!(!MaskImageRes::validate(&[NV_MASK_IMAGE_TAG_CONIC, s0, s0, f32::NAN.to_bits(), 2, s0, blk, s1, blk]));
    // Image with non-zero trailing padding byte or invalid UTF-8.
    let hdr_img = NV_MASK_IMAGE_TAG_IMAGE | (NV_MASK_MODE_LUMINANCE << 8);
    assert!(!MaskImageRes::validate(&[hdr_img, 1, u32::from_le_bytes([b'a', 1, 0, 0])]));
    assert!(!MaskImageRes::validate(&[hdr_img, 2, u32::from_le_bytes([0xFF, 0xFE, 0, 0])]));
    assert!(!MaskImageRes::validate(&[hdr_img, 0]));
    assert!(!MaskImageRes::validate(&[hdr_img, 4097]));
}
