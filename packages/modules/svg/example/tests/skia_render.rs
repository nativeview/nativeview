//! Integration tests verifying cropped `<Svg>` interior CPU-Skia pixels across all 4 scenes,
//! explicit + inherited `currentColor` tinting, genuine LTR->RTL horizontal mirroring, zoom
//! changes, bare-backend non-vacuity, and flat-word `SvgPicture` validation.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_store::FlatResource;
use nativeview_svg::{FillRule, StrokeCap, StrokeJoin, SvgPicture, VectorPathCmd};
use nativeview_svg_showcase::desktop::{
    has_non_uniform_pixels, press_test_id, render_svg_interior, run_headless_smoke, WINDOW_HEIGHT,
    WINDOW_WIDTH,
};
use nativeview_svg_showcase::{
    build_showcase_picture, create_showcase_surface, SceneParams, ShowcaseScene, ShowcaseTint,
    SVG_HEIGHT, SVG_WIDTH, ZOOM_LEVELS,
};
use nativeview_svg_skia::SvgSkiaSystem;

#[test]
fn every_scene_svg_picture_validates_flat_words_and_covers_all_vector_features() {
    let mut saw_even_odd = false;
    let mut saw_non_zero = false;
    let mut saw_cubic = false;
    let mut saw_quad = false;
    let mut saw_caps = [false; 3];
    let mut saw_joins = [false; 3];

    for scene in ShowcaseScene::ALL {
        for zoom_percent in ZOOM_LEVELS {
            let params = SceneParams {
                scene,
                tint: ShowcaseTint::Ocean,
                is_rtl: false,
                zoom_percent,
            };
            let pic = build_showcase_picture(&params);
            assert!(pic.has_current_color(), "scene {:?} must exercise currentColor", scene);
            assert!(!pic.shapes().is_empty(), "scene {:?} must emit shapes", scene);

            let mut words = Vec::new();
            assert!(pic.write_words(&mut words), "scene {:?} must serialize flat words", scene);
            assert!(
                SvgPicture::validate(&words),
                "scene {:?} emitted invalid flat SvgPicture words",
                scene
            );

            for shape in pic.shapes().iter() {
                match shape.fill_rule {
                    FillRule::EvenOdd => saw_even_odd = true,
                    FillRule::NonZero => saw_non_zero = true,
                }
                match shape.stroke_cap {
                    StrokeCap::Round => saw_caps[0] = true,
                    StrokeCap::Butt => saw_caps[1] = true,
                    StrokeCap::Square => saw_caps[2] = true,
                }
                match shape.stroke_join {
                    StrokeJoin::Round => saw_joins[0] = true,
                    StrokeJoin::Miter => saw_joins[1] = true,
                    StrokeJoin::Bevel => saw_joins[2] = true,
                }
                for cmd in shape.path.iter() {
                    match cmd {
                        VectorPathCmd::CubicTo(..) => saw_cubic = true,
                        VectorPathCmd::QuadTo(..) => saw_quad = true,
                        _ => {}
                    }
                }
            }
        }
    }

    assert!(saw_even_odd, "missing EvenOdd fill rule");
    assert!(saw_non_zero, "missing NonZero fill rule");
    assert!(saw_cubic, "missing CubicTo Bezier curve");
    assert!(saw_quad, "missing QuadTo Bezier curve");
    assert!(saw_caps.iter().all(|&b| b), "missing StrokeCap variant: {saw_caps:?}");
    assert!(saw_joins.iter().all(|&b| b), "missing StrokeJoin variant: {saw_joins:?}");
}

#[test]
fn svg_interior_renders_non_blank_distinct_scenes_tints_zoom_and_genuine_rtl_mirror() {
    // 1. Non-vacuous bare-backend check: without SvgSkiaSystem, cropped `<Svg>` interior is blank.
    {
        let mut surface = create_showcase_surface(SurfaceId::ROOT);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_svg_interior(
            &mut surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render without SvgSkiaSystem");
        assert_eq!(blank.width, SVG_WIDTH as u32);
        assert_eq!(blank.height, SVG_HEIGHT as u32);
        assert!(
            !has_non_uniform_pixels(&blank.rgba),
            "cropped svg interior must stay uniform when SvgSkiaSystem is unregistered"
        );
    }

    // 2. Full headless smoke verifies all 4 scenes + tint + LTR->RTL mirror flip.
    let report = run_headless_smoke(None).expect("headless smoke should pass");
    assert_eq!(report.scenes_verified, ShowcaseScene::ALL.len());
    assert_eq!(report.distinct_scene_frames, ShowcaseScene::ALL.len());
    assert!(report.rtl_mirrored);

    // 3. Detailed cropped `<Svg>` interior verification across tints, inherited text color, zoom, and RTL.
    let mut surface = create_showcase_surface(SurfaceId::ROOT);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);

    let mut frame_id = FrameId(1);
    let ocean =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render Ocean");
    assert_eq!(ocean.width, SVG_WIDTH as u32);
    assert_eq!(ocean.height, SVG_HEIGHT as u32);
    assert!(has_non_uniform_pixels(&ocean.rgba));

    // All 4 tint modes (Ocean, Sunset, Forest, Inherited) must produce 4 distinct interior frames.
    let mut tint_frames = vec![ocean.rgba.clone()];
    for tint in ShowcaseTint::ALL.into_iter().skip(1) {
        press_test_id(&mut surface, tint.test_id()).expect("select tint");
        frame_id = frame_id.next();
        let rendered =
            render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
                .expect("render tint");
        assert!(has_non_uniform_pixels(&rendered.rgba));
        assert!(
            !tint_frames.contains(&rendered.rgba),
            "tint `{}` must produce distinct cropped svg interior pixels",
            tint.label()
        );
        tint_frames.push(rendered.rgba);
    }

    // Cycling zoom (100% -> 125% -> 75%) must produce 3 distinct cropped interior frames.
    let zoom_100 = tint_frames.last().expect("zoom 100").clone();
    press_test_id(&mut surface, "cycle-zoom-btn").expect("zoom 125");
    frame_id = frame_id.next();
    let zoom_125 =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render zoom 125");
    assert_ne!(zoom_125.rgba, zoom_100, "zoom 125% must change cropped svg pixels");

    press_test_id(&mut surface, "cycle-zoom-btn").expect("zoom 75");
    frame_id = frame_id.next();
    let zoom_75 =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render zoom 75");
    assert_ne!(zoom_75.rgba, zoom_125.rgba, "zoom 75% must change cropped svg pixels");
    assert_ne!(zoom_75.rgba, zoom_100, "zoom 75% must differ from 100%");

    // Reset zoom to 100%, switch to RTL Mirroring scene, verify genuine horizontal flip!
    press_test_id(&mut surface, "cycle-zoom-btn").expect("zoom back to 100");
    press_test_id(&mut surface, ShowcaseScene::RtlMirroring.test_id()).expect("select RTL scene");
    frame_id = frame_id.next();
    let ltr =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render RTL scene in LTR");
    let (ltr_left, ltr_right) = ltr.horizontal_ink_balance();
    assert!(
        ltr_left > ltr_right * 2,
        "LTR directional artwork must be left-heavy: left={ltr_left} right={ltr_right}"
    );

    press_test_id(&mut surface, "toggle-dir-btn").expect("toggle to RTL");
    frame_id = frame_id.next();
    let rtl =
        render_svg_interior(&mut surface, &mut backend, frame_id, WINDOW_WIDTH, WINDOW_HEIGHT)
            .expect("render RTL scene in RTL");
    let (rtl_left, rtl_right) = rtl.horizontal_ink_balance();
    assert_ne!(rtl.rgba, ltr.rgba);
    assert!(
        rtl_right > rtl_left * 2,
        "RTL mirrored artwork must flip right-heavy: left={rtl_left} right={rtl_right}"
    );
}
