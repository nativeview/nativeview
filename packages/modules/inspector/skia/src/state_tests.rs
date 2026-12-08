//! Unit tests for [`super::state`] label pill layout and bitmap metrics coverage.

use super::*;

fn mk_label(x: f32, y: f32, font_size: f32, anchor_right: bool) -> InspectorLabel {
    InspectorLabel {
        x,
        y,
        bg: ColorRgba::BLACK,
        border: ColorRgba::WHITE,
        fg: ColorRgba::WHITE,
        font_size,
        text_start: 0,
        text_len: 0,
        anchor_right,
    }
}

#[test]
fn layout_label_pill_covers_full_bitmap_glyph_advance_without_clipping() {
    let cases: &[(&str, f32, bool)] = &[
        ("SC z=4", 9.0, true),
        ("!CLIP", 9.0, false),
        (
            "node#12 [sample-box-card] 240x120 | m:12/10/8/14 b:2 p:14/18 | SC(z=4) | p:3 | Layout",
            10.0,
            false,
        ),
        (
            "INSPECT | 48 nodes | 0.4ms | Last: Layout (3 chunks) | F12",
            10.5,
            true,
        ),
        ("line 1\nlonger line 2", 10.0, false),
    ];

    for &(text, font_size, anchor_right) in cases {
        let lbl = mk_label(
            if anchor_right { 950.0 } else { 20.0 },
            24.0,
            font_size,
            anchor_right,
        );
        let lay = layout_label_pill(&lbl, text, 1200.0, 800.0)
            .unwrap_or_else(|| panic!("expected pill layout for `{text}`"));
        let m = bitmap_font_metrics(font_size);
        let max_chars = text
            .split('\n')
            .map(|l| l.chars().count())
            .max()
            .unwrap_or(0);
        let lines = text.split('\n').count().max(1);
        let rendered_advance_w = max_chars as f32 * m.advance_x;
        let rendered_ink_w = (max_chars - 1) as f32 * m.advance_x + m.glyph_w;
        let rendered_h = (lines - 1) as f32 * m.line_height + m.glyph_h;

        assert!(
            lay.pill_rect.width >= rendered_advance_w + 2.0 * LABEL_PILL_PAD_X,
            "`{text}` @ {font_size}pt: pill width {} < advance {} + 2*pad {}",
            lay.pill_rect.width,
            rendered_advance_w,
            2.0 * LABEL_PILL_PAD_X,
        );
        assert!(
            lay.text_rect.width >= rendered_ink_w,
            "`{text}` @ {font_size}pt: text_rect width {} < rendered ink width {}",
            lay.text_rect.width,
            rendered_ink_w,
        );
        assert!(
            lay.text_rect.height >= rendered_h,
            "`{text}` @ {font_size}pt: text_rect height {} < rendered height {}",
            lay.text_rect.height,
            rendered_h,
        );
    }
}

#[test]
fn layout_label_pill_rejects_empty_and_non_finite_and_clamps_to_viewport() {
    let valid = mk_label(10.0, 10.0, 9.0, false);
    assert!(layout_label_pill(&valid, "", 800.0, 600.0).is_none());
    assert!(
        layout_label_pill(&mk_label(f32::NAN, 10.0, 9.0, false), "SC", 800.0, 600.0).is_none()
    );
    assert!(layout_label_pill(&mk_label(10.0, 10.0, 0.0, false), "SC", 800.0, 600.0).is_none());

    let clamped =
        layout_label_pill(&valid, "very long tooltip string exceeding viewport", 80.0, 40.0)
            .expect("clamped pill");
    assert!(clamped.pill_rect.x >= 4.0);
    assert!(clamped.pill_rect.x + clamped.pill_rect.width <= 76.0 + 1e-3);
}
