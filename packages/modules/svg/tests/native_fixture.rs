//! Shared cross-host `nve.svg` fixture: `tests/fixtures/native_paint.svgpic` holds the canonical
//! flat words of [`native_paint`] (little-endian `u32`s), and `native_paint.expect` lists the
//! pixels every native host renderer must produce for it at 100x100 untinted. Host suites
//! (C++/Apple/GTK/Qt/D2D, SwiftUI, Android/Compose, Flutter) load both files; this test keeps the
//! bytes identical to what the runtime publishes. Re-bless with `NVE_UPDATE_GOLDENS=1` (refused
//! under `CI`).

use nve_store::FlatResource;
use nve_svg::{
    parse_svg_path_data, ColorRgba, FillRule, SvgPicture, SvgPictureView, VectorShape,
};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/native_paint.svgpic");

/// Even-odd ring, non-zero ring, open stroke, quadratic and cubic caps whose control polygons
/// cover pixels the true curves leave empty, plus an unpainted shape and an empty path.
fn native_paint() -> SvgPicture {
    let ring = "M{a} 10 L{b} 10 L{b} 40 L{a} 40 Z M{c} 20 L{d} 20 L{d} 30 L{c} 30 Z";
    let ring = |a: u32, c: u32| {
        ring.replace("{a}", &a.to_string())
            .replace("{b}", &(a + 30).to_string())
            .replace("{c}", &c.to_string())
            .replace("{d}", &(c + 10).to_string())
    };
    let p = |d: &str| parse_svg_path_data(d);
    SvgPicture::new(
        (0.0, 0.0, 100.0, 100.0),
        vec![
            VectorShape::filled(p(&ring(10, 20)), ColorRgba::rgb(255, 0, 0))
                .with_fill_rule(FillRule::EvenOdd),
            VectorShape::filled(p(&ring(60, 70)), ColorRgba::rgb(0, 255, 0)),
            VectorShape::stroked(p("M10 60 L40 60"), ColorRgba::rgb(0, 0, 255), 4.0),
            VectorShape::filled(p("M60 95 Q75 45 90 95 Z"), ColorRgba::rgb(255, 128, 0)),
            VectorShape::filled(p("M10 95 C10 65 40 65 40 95 Z"), ColorRgba::rgb(255, 0, 255)),
            VectorShape {
                fill: None,
                ..VectorShape::filled(p("M45 45 L55 45 L55 55 Z"), ColorRgba::BLACK)
            },
            VectorShape::filled(Vec::new(), ColorRgba::BLACK),
        ],
    )
}

#[test]
fn native_paint_fixture_matches_runtime_encoding() {
    let mut words = Vec::new();
    assert!(native_paint().write_words(&mut words));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    if std::env::var_os("NVE_UPDATE_GOLDENS").is_some() {
        assert!(std::env::var_os("CI").is_none(), "fixtures are only blessed locally");
        std::fs::write(FIXTURE, &bytes).expect("write fixture");
    }
    let on_disk = std::fs::read(FIXTURE).expect("fixture (bless with NVE_UPDATE_GOLDENS=1)");
    assert_eq!(on_disk, bytes, "{FIXTURE} drifted from the SvgPicture wire layout");

    // The fixture exercises every op and paint flavour hosts must handle.
    let vw = nve_store::ValidatedWords::<SvgPicture>::try_new(&words).expect("valid");
    let view: SvgPictureView<'_> = SvgPicture::view(vw);
    let shapes: Vec<_> = view.shapes().collect();
    assert_eq!(shapes.len(), 7);
    assert_eq!(shapes[0].fill_rule(), FillRule::EvenOdd);
    assert_eq!(shapes[2].stroke_width(), 4.0);
    assert_eq!((shapes[5].fill(), shapes[5].stroke()), (None, None));
    assert_eq!(shapes[6].cmd_count(), 0);
    assert_eq!(view.view_box_transform(0.0, 0.0, 200.0, 100.0), Some((1.0, 50.0, 0.0)));
}
