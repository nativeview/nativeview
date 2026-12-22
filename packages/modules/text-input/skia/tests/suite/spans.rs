//! CPU-Skia pixel tests for `nv.text_input` rich spans (`TextInputSpans`):
//! - Colored foreground + background highlight + underline/strikethrough + bold/italic/monospace
//!   produce distinct pixels vs unstyled text across single-line and multiline inputs.
//! - Multibyte UTF-8 / emoji text clamps malformed mid-codepoint span offsets safely without panic.
//! - Password inputs (`secure = true` and `InputKind::Password`) completely suppress spans.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Typography};
use nativeview_text_input::{InputKind, TextInput, TextInputSpan, TextInputSpans};
use nativeview_text_input_skia::TextInputSkiaSystem;

fn render_input_pixels(
    value: &str,
    multiline: bool,
    secure: bool,
    input_kind: InputKind,
    spans: Option<&TextInputSpans>,
) -> PixelBuffer {
    render_family_pixels(value, multiline, secure, input_kind, spans, None)
}

fn render_family_pixels(
    value: &str,
    multiline: bool,
    secure: bool,
    input_kind: InputKind,
    spans: Option<&TextInputSpans>,
    family: Option<&str>,
) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 260.0,
            height: 90.0,
            scale_factor: 1.0,
        },
    );

    {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(240.0))
            .height(Length::points(72.0))
            .padding_left(Length::points(8.0))
            .padding_top(Length::points(8.0));
        let typo = tx.edit::<Typography>(n).font_size(16.0).color(Rgba::WHITE);
        if let Some(family) = family {
            typo.font_family_with(|out| nativeview_store::TextRes::write_str(out, family));
        }
        let edit = tx
            .edit::<TextInput>(n)
            .value(value)
            .multiline(multiline)
            .secure(secure)
            .input_kind(input_kind);
        if let Some(sp) = spans {
            edit.spans(Some(sp));
        }
        tx.commit_into(&mut changes);
    }

    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(260, 90);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);
    buf
}

fn count_channel_dominant(buf: &PixelBuffer, pred: impl Fn(u8, u8, u8) -> bool) -> usize {
    let mut count = 0usize;
    for y in 0..buf.height() {
        for x in 0..buf.width() {
            if let Some((r, g, b)) = buf.get_rgb(x, y)
                && pred(r, g, b)
            {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn styled_spans_render_colored_text_background_and_decorations_distinct_from_plain() {
    let text = "Hello world\nCode & Strike";
    let plain = render_input_pixels(text, true, false, InputKind::Text, None);

    let mut spans = TextInputSpans::new();
    // "Hello" -> bright red foreground + underline + bold
    spans.push(
        TextInputSpan::new(0, 5)
            .with_color(ColorRgba::rgba(255, 40, 40, 255))
            .with_font_weight(700)
            .underline(),
    );
    // "world" -> green background highlight + italic
    spans.push(
        TextInputSpan::new(6, 11)
            .with_background(ColorRgba::rgba(20, 180, 70, 255))
            .italic(),
    );
    // "Code" -> cyan foreground + monospace + strikethrough
    spans.push(
        TextInputSpan::new(12, 16)
            .with_color(ColorRgba::rgba(40, 190, 255, 255))
            .monospace()
            .strikethrough(),
    );

    let styled = render_input_pixels(text, true, false, InputKind::Text, Some(&spans));
    assert_ne!(
        plain.pixels(), styled.pixels(),
        "styled spans must produce distinct pixels vs unstyled text"
    );

    let red_pixels = count_channel_dominant(&styled, |r, g, b| r > 180 && g < 90 && b < 90);
    let green_bg_pixels = count_channel_dominant(&styled, |r, g, b| g > 140 && r < 80 && b < 110);
    let cyan_pixels = count_channel_dominant(&styled, |r, g, b| b > 180 && g > 120 && r < 90);

    assert!(red_pixels > 15, "red foreground + underline span must paint red pixels (got {red_pixels})");
    assert!(
        green_bg_pixels > 80,
        "green background highlight span must paint a filled highlight rect (got {green_bg_pixels})"
    );
    assert!(cyan_pixels > 15, "cyan monospace + strikethrough span must paint cyan pixels (got {cyan_pixels})");

    // Plain unstyled white-on-black render has zero strongly chromatic red/green/cyan pixels.
    let plain_red = count_channel_dominant(&plain, |r, g, b| r > 180 && g < 90 && b < 90);
    let plain_green = count_channel_dominant(&plain, |r, g, b| g > 140 && r < 80 && b < 110);
    assert_eq!(plain_red, 0);
    assert_eq!(plain_green, 0);
}

/// Bold-only spans (no decoration or background to fall back on) must paint their glyphs, in the
/// default family and in a monospace stack like `MarkdownInput`'s, whose bold face may be a
/// separate font file or a variable-font instance.
#[test]
fn bold_only_span_glyphs_paint_in_default_and_monospace_families() {
    let text = "### Heading\nplain **bold** tail";
    let mut spans = TextInputSpans::new();
    spans.push(TextInputSpan::new(0, 11).with_color(ColorRgba::rgba(255, 40, 40, 255)).with_font_weight(700));
    spans.push(TextInputSpan::new(18, 26).with_color(ColorRgba::rgba(255, 40, 40, 255)).with_font_weight(600));
    let red = |b: &PixelBuffer| count_channel_dominant(b, |r, g, b| r > 160 && g < 110 && b < 110);
    for family in [None, Some("\"JetBrains Mono\", \"Geist Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace")] {
        let buf = render_family_pixels(text, true, false, InputKind::Text, Some(&spans), family);
        assert!(red(&buf) > 40, "bold span glyphs must paint ({family:?}): {} red pixels", red(&buf));
    }
}

#[test]
fn multibyte_utf8_and_malformed_span_offsets_clamp_without_panic() {
    let text = "🚀你好 world 🎉";
    let mut spans = TextInputSpans::new();
    // Mid-codepoint inside 4-byte 🚀 (1..3) -> clamped empty safely.
    spans.push(
        TextInputSpan::new(1, 3)
            .with_color(ColorRgba::rgba(255, 0, 0, 255))
            .with_background(ColorRgba::rgba(255, 255, 0, 255)),
    );
    // Straddles mid-codepoint of 你 into ASCII + past end of string.
    spans.push(
        TextInputSpan::new(5, 999)
            .with_color(ColorRgba::rgba(60, 220, 120, 255))
            .underline(),
    );

    let buf = render_input_pixels(text, false, false, InputKind::Text, Some(&spans));
    let green_pixels = count_channel_dominant(&buf, |r, g, _b| g > 140 && r < 100);
    assert!(
        green_pixels > 10,
        "valid tail of clamped UTF-8 span must still paint safely (got {green_pixels})"
    );
}

#[test]
fn password_inputs_completely_suppress_spans() {
    let mut spans = TextInputSpans::new();
    spans.push(
        TextInputSpan::new(0, 12)
            .with_color(ColorRgba::rgba(255, 0, 0, 255))
            .with_background(ColorRgba::rgba(0, 255, 0, 255))
            .underline()
            .strikethrough(),
    );

    // 1) `secure = true`
    let sec_plain = render_input_pixels("supersecret!", false, true, InputKind::Text, None);
    let sec_spanned =
        render_input_pixels("supersecret!", false, true, InputKind::Text, Some(&spans));
    assert_eq!(
        sec_plain.pixels(), sec_spanned.pixels(),
        "secure=true password inputs must ignore spans byte-for-byte"
    );

    // 2) `InputKind::Password` (even with `secure = false`)
    let kind_plain = render_input_pixels("supersecret!", false, false, InputKind::Password, None);
    let kind_spanned =
        render_input_pixels("supersecret!", false, false, InputKind::Password, Some(&spans));
    assert_eq!(
        kind_plain.pixels(), kind_spanned.pixels(),
        "InputKind::Password inputs must ignore spans byte-for-byte"
    );
}

#[test]
fn alpha_zero_span_color_inherits_base_text_color_and_multibucket_colors_paint_cleanly() {
    let text = "AlphaBetaGammaDelta";
    let mut spans = TextInputSpans::new();
    // Non-zero RGB with alpha == 0 + underline must inherit white base color, not become invisible.
    spans.push(TextInputSpan {
        start_byte: 0,
        end_byte: 5,
        color_rgba: 0x00_FF_00_00,
        background_rgba: 0x00_00_FF_00,
        font_weight: 0,
        flags: nativeview_text_input::TextInputSpanFlags::UNDERLINE,
    });
    spans.push(
        TextInputSpan::new(5, 9)
            .with_color(ColorRgba::rgba(255, 60, 60, 255))
            .with_font_weight(700),
    );
    spans.push(
        TextInputSpan::new(9, 14)
            .with_color(ColorRgba::rgba(60, 180, 255, 255))
            .italic(),
    );
    spans.push(
        TextInputSpan::new(14, 19)
            .with_color(ColorRgba::rgba(255, 60, 60, 255))
            .monospace(),
    );

    let buf = render_input_pixels(text, false, false, InputKind::Text, Some(&spans));
    let white_pixels = count_channel_dominant(&buf, |r, g, b| r > 180 && g > 180 && b > 180);
    let red_pixels = count_channel_dominant(&buf, |r, g, b| r > 180 && g < 100 && b < 100);
    let blue_pixels = count_channel_dominant(&buf, |r, g, b| b > 180 && g > 120 && r < 100);
    assert!(white_pixels > 10, "alpha==0 color must inherit white base ink (got {white_pixels})");
    assert!(red_pixels > 15, "batched red spans must paint red pixels (got {red_pixels})");
    assert!(blue_pixels > 10, "batched blue span must paint blue pixels (got {blue_pixels})");
}
