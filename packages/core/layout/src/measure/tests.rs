use nativeview_tables::tables::Typography;

use crate::text::inherit::resolve_inherited_text;
use super::*;

fn sized(fs: f32) -> TextStyle<&'static str> {
    TextStyle::sized(fs)
}

#[test]
fn heuristic_text_measurer_matches_single_line_and_wraps() {
    let m = HeuristicTextMeasurer;

    // Empty text produces zero size.
    assert_eq!(m.measure("", &sized(16.0), None), (0.0, 0.0));

    // Single-line unconstrained matches font_size * 0.58 and font_size * 1.35.
    let (w, h) = m.measure("Hello World", &sized(20.0), None);
    assert!((w - 11.0 * 20.0 * 0.58).abs() < 1e-4);
    assert!((h - 20.0 * 1.35).abs() < 1e-4);

    // Wrapping under max_width increases line count proportionally.
    let (ww, wh) = m.measure("01234567890123456789", &sized(20.0), Some(100.0));
    assert!((ww - 100.0).abs() < 1e-4);
    // 20 * 11.6 = 232px -> ceil(232 / 100) = 3 lines
    assert!((wh - 3.0 * 20.0 * 1.35).abs() < 1e-4);

    // Explicit newline increases line count.
    let (nw, nh) = m.measure("Line 1\nLine 2", &sized(16.0), None);
    assert!((nw - 6.0 * 16.0 * 0.58).abs() < 1e-4);
    assert!((nh - 2.0 * 16.0 * 1.35).abs() < 1e-4);

    // Float32 padding+border round-trip (`(w + 18.0) - 18.0` losing 1 ULP) must not
    // spuriously wrap a single-line string onto two lines.
    let (single_w, single_h) = m.measure("8", &sized(11.0), None);
    let round_trip_mw = (single_w + 18.0_f32) - 18.0_f32;
    assert_eq!(m.measure("8", &sized(11.0), Some(round_trip_mw)).1, single_h);

    // Closure blanket impl & Arc<dyn TextMeasurer> work identically.
    let custom: Arc<dyn TextMeasurer> =
        Arc::new(|text: &str, s: &TextStyle<&str>, _mw: Option<f32>| {
            (text.len() as f32 * s.font_size, s.font_size * 2.0)
        });
    assert_eq!(custom.measure("abc", &sized(10.0), None), (30.0, 20.0));
}

#[test]
fn heuristic_text_measurer_honours_the_resolved_typography() {
    let m = HeuristicTextMeasurer;
    let text = "0123456789";
    let base = m.measure(text, &sized(20.0), None);

    // Letter spacing widens every character.
    let spaced = TextStyle { letter_spacing: 2.0, ..sized(20.0) };
    assert!((m.measure(text, &spaced, None).0 - (base.0 + 10.0 * 2.0)).abs() < 1e-3);

    // `nowrap` / `pre` ignore the width constraint (also the min-content probe).
    for ws in [WhiteSpace::NoWrap, WhiteSpace::Pre] {
        let s = TextStyle { white_space: ws, ..sized(20.0) };
        assert_eq!(m.measure(text, &s, Some(50.0)), base, "{ws:?}");
        assert_eq!(m.measure(text, &s, Some(0.0)), base, "{ws:?}");
    }
    let pre_wrap = TextStyle { white_space: WhiteSpace::PreWrap, ..sized(20.0) };
    assert!(m.measure(text, &pre_wrap, Some(50.0)).1 > base.1);

    // Line heights: points are absolute, percent is a multiplier of the font size.
    let points = TextStyle { line_height: Length::points(30.0), ..sized(20.0) };
    assert_eq!(m.measure("a\nb", &points, None).1, 60.0);
    let percent = TextStyle { line_height: Length::percent(150.0), ..sized(20.0) };
    assert_eq!(m.measure("a\nb", &percent, None).1, 60.0);
    assert_eq!(percent.line_height_points(), Some(30.0));
    assert_eq!(sized(20.0).line_height_points(), None);

    // `max_lines` caps wrapped and explicit lines.
    let two = TextStyle { max_lines: 2, ..points };
    assert_eq!(m.measure(text, &two, Some(20.0)).1, 60.0);
    assert_eq!(m.measure("a\nb\nc\nd", &two, None).1, 60.0);
}

#[test]
fn resolution_sanitizes_line_height_and_hashes_the_family() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let [parent, nan, negative, family] = [(); 4].map(|_| tx.create());
    tx.edit::<Typography>(parent)
        .line_height(Length::points(18.0))
        .font_family(Some(&nativeview_store::TextRes::from("Inter")));
    // Raw `NaN` points bits (tag `00`): no constructor produces them, a wire frame can.
    tx.edit::<Typography>(nan)
        .line_height(Length(f32::NAN.to_bits() & !0b11));
    tx.edit::<Typography>(negative).line_height(Length::points(-4.0));
    tx.edit::<Typography>(family)
        .font_family(Some(&nativeview_store::TextRes::from("Arial")));
    tx.commit_into(&mut nativeview_store::ChangeSet::default());
    let p = resolve_inherited_text(&store, parent, ResolvedTextStyle::default());
    for child in [nan, negative] {
        let r = resolve_inherited_text(&store, child, p);
        assert_eq!(r.line_height, Length::points(18.0), "invalid heights inherit");
        assert!(r.measure_eq(&r), "bitwise float equality is reflexive");
    }
    let inter = p.font_family;
    assert_eq!(store.text_res(inter), "Inter");
    let arial = resolve_inherited_text(&store, family, p);
    assert!(!arial.measure_eq(&p), "same-length families differ by content");
    assert!(arial.measure_eq(&TextStyle { color: Rgba::WHITE, ..arial }), "color is paint-only");
    assert_eq!(ResolvedTextStyle::default().font_family, nativeview_store::ResourceId::NONE);
}
