//! Headless Skia typography tests covering CSS `font-family` fallback-list resolution,
//! `font-weight` (`300`/`400`/`500`/`600`/`700`), `FontStyle::Italic`, and `letter-spacing`.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CosmicTextEngine, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{TextMeasurer, TextStyle};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FontStyle, Layout, TextContent, Typography, Visual};

fn render_text_sample(
    text: &str,
    font_family: &str,
    font_weight: u16,
    font_style: FontStyle,
    letter_spacing: f32,
) -> PixelBuffer {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(360.0))
            .height(Length::points(64.0));
        tx.edit::<Visual>(n).background(Rgba::WHITE);
        let mut typo = tx
            .edit::<Typography>(n)
            .color(Rgba::BLACK)
            .font_size(24.0)
            .font_weight(font_weight)
            .font_style(font_style)
            .letter_spacing(letter_spacing);
        if !font_family.is_empty() {
            typo = typo.font_family_with(|out| nativeview_store::TextRes::write_str(out, font_family));
        }
        let _ = typo;
        tx.edit::<TextContent>(n).text(text);
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 360.0,
            height: 64.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit text sample");
    let mut buf = PixelBuffer::new(360, 64);
    backend.rasterize(&mut buf, ColorRgba::WHITE);
    buf
}

fn count_ink_pixels(buf: &PixelBuffer) -> usize {
    buf.pixels()
        .iter()
        .filter(|&&px| {
            let r = (px >> 16) & 0xFF;
            let g = (px >> 8) & 0xFF;
            let b = px & 0xFF;
            r < 245 || g < 245 || b < 245
        })
        .count()
}

fn count_diff_pixels(a: &PixelBuffer, b: &PixelBuffer) -> usize {
    a.pixels()
        .iter()
        .zip(b.pixels().iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

#[test]
fn css_font_family_fallback_list_renders_distinct_serif_mono_and_sans_pixels() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    let sample = "Editorial Typography 12345";
    let serif_stack = "\"NonExistentFakeFont999\", \"Iowan Old Style\", \"Georgia\", serif";
    let mono_stack = "\"NonExistentFakeFont999\", \"SF Mono\", \"Menlo\", monospace";
    let sans_stack = "\"NonExistentFakeFont999\", \"Helvetica Neue\", sans-serif";

    let serif_buf = render_text_sample(sample, serif_stack, 400, FontStyle::Normal, 0.0);
    let mono_buf = render_text_sample(sample, mono_stack, 400, FontStyle::Normal, 0.0);
    let sans_buf = render_text_sample(sample, sans_stack, 400, FontStyle::Normal, 0.0);

    assert!(count_ink_pixels(&serif_buf) > 100, "serif text must paint ink pixels");
    assert!(count_ink_pixels(&mono_buf) > 100, "mono text must paint ink pixels");
    assert!(count_ink_pixels(&sans_buf) > 100, "sans text must paint ink pixels");

    let serif_vs_mono = count_diff_pixels(&serif_buf, &mono_buf);
    let serif_vs_sans = count_diff_pixels(&serif_buf, &sans_buf);
    let mono_vs_sans = count_diff_pixels(&mono_buf, &sans_buf);
    assert!(
        serif_vs_mono > 80,
        "CSS fallback serif stack must render measurably different pixels from mono stack (diff={serif_vs_mono})"
    );
    assert!(
        serif_vs_sans > 80,
        "CSS fallback serif stack must render measurably different pixels from sans stack (diff={serif_vs_sans})"
    );
    assert!(
        mono_vs_sans > 80,
        "CSS fallback mono stack must render measurably different pixels from sans stack (diff={mono_vs_sans})"
    );
}

#[test]
fn letter_spacing_font_weights_and_italic_affect_measurement_and_pixels() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }

    let sample = "TRACKING & WEIGHT";
    let base_style = TextStyle {
        font_family: "\"NonExistentFakeFont999\", \"Georgia\", serif",
        font_size: 20.0,
        font_weight: 400,
        ..TextStyle::default()
    };
    let tight = TextStyle {
        letter_spacing: -0.5,
        ..base_style
    };
    let wide = TextStyle {
        letter_spacing: 2.0,
        ..base_style
    };
    let w_tight = engine.measure(sample, &tight, None).0;
    let w_base = engine.measure(sample, &base_style, None).0;
    let w_wide = engine.measure(sample, &wide, None).0;
    assert!(
        w_tight < w_base && w_base < w_wide,
        "letter_spacing must monotonically shift measured width: tight={w_tight} base={w_base} wide={w_wide}"
    );

    // Measure cache must not collide between distinct fallback stacks sharing an unknown first token.
    let serif_w = engine.measure(sample, &base_style, None).0;
    let mono_w = engine
        .measure(
            sample,
            &TextStyle {
                font_family: "\"NonExistentFakeFont999\", \"SF Mono\", \"Menlo\", monospace",
                ..base_style
            },
            None,
        )
        .0;
    assert_ne!(
        serif_w.to_bits(),
        mono_w.to_bits(),
        "fallback lists with identical missing first token must not collide in measure_cache"
    );

    // Light / regular / medium / semibold / bold weights and italic style render cleanly.
    let regular = render_text_sample("Typography", "\"Georgia\", serif", 400, FontStyle::Normal, 0.0);
    let italic = render_text_sample("Typography", "\"Georgia\", serif", 400, FontStyle::Italic, 0.0);
    let bold = render_text_sample("Typography", "\"Georgia\", serif", 700, FontStyle::Normal, 0.0);
    for weight in [300u16, 400, 500, 600, 700] {
        let b = render_text_sample("Typography", "\"Helvetica Neue\", sans-serif", weight, FontStyle::Normal, 0.0);
        assert!(count_ink_pixels(&b) > 50, "weight {weight} must paint visible ink");
    }
    assert!(
        count_diff_pixels(&regular, &italic) > 40,
        "FontStyle::Italic must render visibly distinct pixels from Normal"
    );
    assert!(
        count_diff_pixels(&regular, &bold) > 40,
        "font_weight 700 must render visibly distinct pixels from 400"
    );
}
