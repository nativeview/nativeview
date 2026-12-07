//! Shared cross-host `nv.svg` fixture: `tests/fixtures/native_paint.svgpic` holds the canonical
//! flat words of [`native_paint`] (little-endian `u32`s), and `native_paint.expect` lists the
//! pixels every native host renderer must produce for it at 100x100, untinted and under the
//! fixture tint. Host suites
//! (C++/Apple/GTK/Qt/D2D, SwiftUI, Android/Compose, Flutter) load both files; this test keeps the
//! bytes identical to what the runtime publishes. Re-bless with `NV_UPDATE_GOLDENS=1` (refused
//! under `CI`).

use nativeview_store::FlatResource;
use nativeview_svg::{
    parse_svg_path_data, ColorRgba, FillRule, Paint, SvgPicture, SvgPictureView, VectorShape,
};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/native_paint.svgpic");
const EXPECT: &str = include_str!("fixtures/native_paint.expect");

/// Even-odd ring, non-zero ring, open stroke, quadratic and cubic caps whose control polygons
/// cover pixels the true curves leave empty, an unpainted shape, an empty path, and a square
/// with a fixed fill and a `currentColor` stroke. Paints mix fixed colors (one at 60 % opacity)
/// with `currentColor` (one at 60 % opacity): a tint reaches only the latter.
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
            VectorShape::filled(p(&ring(60, 70)), Paint::CURRENT_COLOR),
            VectorShape::stroked(p("M10 60 L40 60"), Paint::CurrentColor { alpha: 153 }, 4.0),
            VectorShape::filled(p("M60 95 Q75 45 90 95 Z"), ColorRgba::rgba(255, 128, 0, 153)),
            VectorShape::filled(p("M10 95 C10 65 40 65 40 95 Z"), ColorRgba::rgb(255, 0, 255)),
            VectorShape {
                fill: None,
                ..VectorShape::filled(p("M45 45 L55 45 L55 55 Z"), ColorRgba::BLACK)
            },
            VectorShape::filled(Vec::new(), ColorRgba::BLACK),
            VectorShape::filled(p("M86 48 L96 48 L96 58 L86 58 Z"), ColorRgba::rgb(0, 160, 160))
                .with_stroke(Paint::CURRENT_COLOR, 2.0),
        ],
    )
}

/// `RRGGBBAA` as a straight color.
fn hex(s: &str) -> ColorRgba {
    let v = u32::from_str_radix(s, 16).expect("RRGGBBAA");
    let [r, g, b, a] = v.to_be_bytes();
    ColorRgba::rgba(r, g, b, a)
}

/// `top` composited source-over an opaque `bottom` (rounded like the expectations).
fn over(top: ColorRgba, bottom: ColorRgba) -> ColorRgba {
    let mix = |t: u8, b: u8| ((u32::from(t) * u32::from(top.a) + u32::from(b) * u32::from(255 - top.a) + 127) / 255) as u8;
    ColorRgba::rgb(mix(top.r, bottom.r), mix(top.g, bottom.g), mix(top.b, bottom.b))
}

/// What one fully covered pixel shows: a fill, a stroke, or a stroke over its opaque fill.
#[derive(Clone, Copy)]
enum Cover {
    One(Paint),
    StrokeOverFill(Paint, Paint),
}

impl Cover {
    fn resolve(self, tint: Option<ColorRgba>) -> ColorRgba {
        match self {
            Self::One(p) => p.resolve(tint),
            Self::StrokeOverFill(stroke, fill) => over(stroke.resolve(tint), fill.resolve(tint)),
        }
    }
}

/// The `.expect` file states, per pixel, which paint covers it; its tinted column must be what
/// [`Paint::resolve`] gives that paint under the fixture tint, so hosts never encode a rule the
/// runtime does not have.
#[test]
fn native_paint_expectations_follow_the_tint_rule() {
    let mut lines = EXPECT.lines().filter(|l| !l.is_empty() && !l.starts_with('#'));
    let tint = hex(lines.next().and_then(|l| l.strip_prefix("tint ")).expect("first line: `tint RRGGBBAA`"));
    assert!(tint.a < 255, "a translucent tint exercises the opacity product");
    let pic = native_paint();
    let shapes = pic.shapes();
    let covers: Vec<(Cover, bool)> = shapes
        .iter()
        .flat_map(|s| {
            let both = s.fill.zip(s.stroke).map(|(f, st)| (Cover::StrokeOverFill(st, f), st.is_current_color()));
            s.fill.into_iter().chain(s.stroke).map(|p| (Cover::One(p), p.is_current_color())).chain(both)
        })
        .collect();
    let mut current = 0;
    let mut round_vectors = 0;
    for line in lines {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.first() == Some(&"round") {
            assert_eq!(f.len(), 4, "`round TINT_A PAINT_A WANT_A`: {line}");
            let (tint_a, alpha, want): (u8, u8, u8) = (
                f[1].parse().expect("tint_a"),
                f[2].parse().expect("alpha"),
                f[3].parse().expect("want"),
            );
            let got = Paint::CurrentColor { alpha }.resolve(Some(ColorRgba { a: tint_a, ..tint }));
            assert_eq!(got.a, want, "fixture rounding vector: {line}");
            round_vectors += 1;
            continue;
        }
        assert_eq!(f.len(), 4, "`x y UNTINTED TINTED`: {line}");
        let (untinted, tinted) = (hex(f[2]), hex(f[3]));
        if untinted.a == 0 {
            assert_eq!(tinted.a, 0, "a tint never paints an untouched pixel: {line}");
            continue;
        }
        let (cover, is_current) = covers
            .iter()
            .copied()
            .find(|(c, _)| c.resolve(None) == untinted && c.resolve(Some(tint)) == tinted)
            .unwrap_or_else(|| panic!("no fixture paint draws {} / {}: {line}", f[2], f[3]));
        assert_eq!(cover.resolve(Some(tint)), tinted, "{line}");
        current += usize::from(is_current);
    }
    assert!(current >= 4, "currentColor pixels are covered");
    assert!(round_vectors >= 9, "shared rounding vectors are covered");
}

#[test]
fn native_paint_fixture_matches_runtime_encoding() {
    let mut words = Vec::new();
    assert!(native_paint().write_words(&mut words));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    if std::env::var_os("NV_UPDATE_GOLDENS").is_some() {
        assert!(std::env::var_os("CI").is_none(), "fixtures are only blessed locally");
        std::fs::write(FIXTURE, &bytes).expect("write fixture");
    }
    let on_disk = std::fs::read(FIXTURE).expect("fixture (bless with NV_UPDATE_GOLDENS=1)");
    assert_eq!(on_disk, bytes, "{FIXTURE} drifted from the SvgPicture wire layout");

    // The fixture exercises every op and paint flavour hosts must handle.
    let vw = nativeview_store::ValidatedWords::<SvgPicture>::try_new(&words).expect("valid");
    let view: SvgPictureView<'_> = SvgPicture::view(vw);
    let shapes: Vec<_> = view.shapes().collect();
    assert_eq!(shapes.len(), 8);
    assert_eq!(shapes[0].fill_rule(), FillRule::EvenOdd);
    assert_eq!(shapes[2].stroke(), Some(Paint::CurrentColor { alpha: 153 }));
    assert_eq!((shapes[7].fill(), shapes[7].stroke()), (Some(Paint::Color(ColorRgba::rgb(0, 160, 160))), Some(Paint::CURRENT_COLOR)));
    assert_eq!(shapes[2].stroke_width(), 4.0);
    assert_eq!((shapes[5].fill(), shapes[5].stroke()), (None, None));
    assert_eq!(shapes[6].cmd_count(), 0);
    assert_eq!(view.view_box_transform(0.0, 0.0, 200.0, 100.0), Some((1.0, 50.0, 0.0)));
}
