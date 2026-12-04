//! `svg_picture!` expands to the same picture `SvgPicture::from_markup` parses at run time.

use nativeview_svg::{Paint, SvgPicture};
use nativeview_svg_macros::svg_picture;

#[test]
fn baked_picture_equals_the_runtime_parse() {
    let baked: SvgPicture = svg_picture!("tests/mixed.svg");
    let parsed = SvgPicture::from_markup(include_str!("mixed.svg")).expect("valid markup");
    assert_eq!(baked, parsed);
    assert_eq!(baked.content_hash, parsed.content_hash);
    let paints: Vec<_> = baked.shapes.iter().map(|s| (s.fill, s.stroke)).collect();
    assert!(paints.iter().any(|(f, _)| *f == Some(Paint::CurrentColor { alpha: 64 })), "{paints:?}");
    assert!(paints.iter().any(|(f, _)| matches!(f, Some(Paint::Color(_)))), "{paints:?}");
}
