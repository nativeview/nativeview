//! Where decoration lines lie and how thick they are, for the backends that draw them themselves.

use nativeview_abi::{ColorRgba, NvParagraphSpan};
use nativeview_compositor::SceneParagraph;
use nativeview_layout::{ParagraphStore, ResolvedTextStyle};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, Direction, Display, Layout, TextContent,
    TextDecoration, TextDecorationStyle, Typography, VerticalAlign,
};
use nativeview_text::{CosmicTextEngine, ShapedParagraph, TextDecorStroke};

const RED: Rgba = Rgba::rgb(255, 0, 0);

/// The lines of a 20pt paragraph `text`, and the baseline of its first glyph.
fn shape(
    text: &str,
    width: f32,
    rtl: bool,
    build: impl FnOnce(&mut Transaction<'_>, NodeId),
) -> Option<(Vec<TextDecorStroke>, f32)> {
    register_core_tables();
    let engine = CosmicTextEngine::new();
    if !engine.has_system_fonts() {
        return None;
    }
    let (mut store, mut paragraphs) = (NodeStore::new(), ParagraphStore::new());
    store.set_realization_order(core_realization_order());
    let mut tx = store.tx();
    let id = tx.create();
    tx.set_children(NodeId::ROOT, &[id]);
    tx.edit::<Typography>(id).font_size(20.0);
    tx.edit::<TextContent>(id).text(text);
    build(&mut tx, id);
    tx.commit_into(&mut ChangeSet::default());
    let _ = paragraphs.recompile_paragraph(&store, id, ResolvedTextStyle::default(), rtl, None, None);
    let view = paragraphs.paragraph_view(&store, id).expect("paragraph");
    let span = NvParagraphSpan {
        owner_node_id: id,
        base_direction: view.base_direction,
        flags: view.flags,
        ..Default::default()
    };
    let mut scene = SceneParagraph::default();
    scene.update_from_view(&store, id, &view, span, None, None, None, false);
    let mut shaped = ShapedParagraph::default();
    assert!(engine.shape_paragraph(&scene, width, &mut shaped));
    Some((shaped.decor_rects, shaped.glyphs[0].y))
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} is not {b}");
}

/// Makes the text go through the layout of paragraphs with boxes in the line.
fn with_box(tx: &mut Transaction<'_>, id: NodeId) {
    let b = tx.create();
    tx.edit::<Layout>(b)
        .display(Display::InlineBlock)
        .width(Length::points(10.0))
        .height(Length::points(10.0));
    tx.set_children(id, &[b]);
}

#[test]
fn an_underline_has_its_color_thickness_and_offset() {
    for boxed in [false, true] {
        let Some((lines, baseline)) = shape("word", 300.0, false, |tx, id| {
            tx.edit::<Typography>(id)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_color(Some(RED))
                .text_decoration_thickness(Length::points(3.0))
                .text_underline_offset(Length::points(5.0));
            if boxed {
                with_box(tx, id);
            }
        }) else {
            return;
        };
        let line = lines[0];
        assert_eq!(line.color, ColorRgba::rgb(255, 0, 0));
        close(line.rect.height, 3.0);
        close(line.rect.y, baseline + 5.0);
        close(line.baseline, baseline);
        assert!(line.rect.width > 20.0);
    }
}

#[test]
fn zero_offset_lies_on_the_baseline_and_a_negative_one_above() {
    for offset in [0.0, -4.0] {
        let Some((lines, baseline)) = shape("word", 300.0, false, |tx, id| {
            tx.edit::<Typography>(id)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_underline_offset(Length::points(offset));
        }) else {
            return;
        };
        close(lines[0].rect.y, baseline + offset);
    }
}

#[test]
fn a_thick_line_grows_away_from_the_text() {
    let all = TextDecoration::UNDERLINE | TextDecoration::OVERLINE | TextDecoration::LINE_THROUGH;
    let Some((auto, _)) = shape("word", 300.0, false, |tx, id| {
        tx.edit::<Typography>(id).text_decoration(all);
    }) else {
        return;
    };
    let (thick, _) = shape("word", 300.0, false, |tx, id| {
        tx.edit::<Typography>(id)
            .text_decoration(all)
            .text_decoration_thickness(Length::points(6.0))
            .text_underline_offset(Length::AUTO);
    })
    .expect("fonts");
    let [(under, under6), (over, over6), (strike, strike6)] = [0, 1, 2].map(|i| (auto[i].rect, thick[i].rect));
    close(under6.y, under.y);
    close(over6.y + over6.height, over.y + over.height);
    close(strike6.y + 3.0, strike.y + strike.height * 0.5);
    assert!([under6, over6, strike6].iter().all(|r| r.height == 6.0));
}

#[test]
fn an_offset_moves_only_the_underline() {
    let all = TextDecoration::UNDERLINE | TextDecoration::OVERLINE | TextDecoration::LINE_THROUGH;
    for style in [TextDecorationStyle::Solid, TextDecorationStyle::Double] {
        let lines = |offset| {
            shape("word", 300.0, false, move |tx, id| {
                tx.edit::<Typography>(id)
                    .text_decoration(all)
                    .text_decoration_style(style)
                    .text_underline_offset(offset);
            })
        };
        let (Some((auto_lines, _)), Some((moved, _))) = (lines(Length::AUTO), lines(Length::points(3.0))) else {
            return;
        };
        let (Some((a, _)), Some((b, _))) = (lines(Length::points(2.0)), lines(Length::points(12.0))) else {
            return;
        };
        let per_line = if style == TextDecorationStyle::Double { 2 } else { 1 };
        for i in 0..per_line {
            close(b[i].rect.y - a[i].rect.y, 10.0);
        }
        assert_eq!(auto_lines[per_line..], moved[per_line..], "{style:?}: auto -> 3");
        assert_eq!(a[per_line..], b[per_line..], "{style:?}: 2 -> 12");
    }
}

#[test]
fn a_double_line_is_two_with_a_gap() {
    let Some((lines, baseline)) = shape("word", 300.0, false, |tx, id| {
        tx.edit::<Typography>(id)
            .text_decoration(TextDecoration::UNDERLINE | TextDecoration::OVERLINE)
            .text_decoration_style(TextDecorationStyle::Double)
            .text_decoration_thickness(Length::points(2.0))
            .text_underline_offset(Length::points(4.0));
    }) else {
        return;
    };
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|l| l.rect.height == 2.0 && l.style == TextDecorationStyle::Solid));
    close(lines[0].rect.y, baseline + 4.0);
    close(lines[1].rect.y, baseline + 7.0);
    close(lines[3].rect.y, lines[2].rect.y - 3.0);
}

#[test]
fn every_line_of_a_wrapped_text_has_one_in_both_directions() {
    for (text, rtl) in [("one two three four five six", false), ("واحد اثنان ثلاثة أربعة خمسة ستة", true)] {
        let Some((lines, _)) = shape(text, 80.0, rtl, |tx, id| {
            tx.edit::<Layout>(id).direction(if rtl { Direction::Rtl } else { Direction::Ltr });
            tx.edit::<Typography>(id)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_thickness(Length::points(2.0))
                .text_underline_offset(Length::points(3.0));
        }) else {
            return;
        };
        assert!(lines.len() >= 2, "{text}: {lines:?}");
        for line in &lines {
            close(line.rect.height, 2.0);
            close(line.rect.y - line.baseline, 3.0);
            assert!(line.rect.x >= -0.5 && line.rect.x + line.rect.width <= 81.0, "{line:?}");
        }
        assert!(lines.windows(2).all(|w| w[1].baseline > w[0].baseline));
    }
}

#[test]
fn only_a_strike_through_lies_over_the_glyphs() {
    for style in [TextDecorationStyle::Solid, TextDecorationStyle::Double] {
        for (line, over) in [
            (TextDecoration::UNDERLINE, false),
            (TextDecoration::OVERLINE, false),
            (TextDecoration::LINE_THROUGH, true),
        ] {
            let Some((lines, _)) = shape("word", 300.0, false, |tx, id| {
                tx.edit::<Typography>(id).text_decoration(line).text_decoration_style(style);
            }) else {
                return;
            };
            assert!(!lines.is_empty() && lines.iter().all(|l| l.over_text == over), "{line:?} {style:?}");
        }
    }
}

#[test]
fn a_raised_text_takes_its_line_along() {
    let Some((lines, baseline)) = shape("word", 300.0, false, |tx, id| {
        tx.edit::<Typography>(id)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_underline_offset(Length::points(2.0))
            .vertical_align(VerticalAlign::Super);
    }) else {
        return;
    };
    close(lines[0].rect.y, baseline + 2.0);
}

#[test]
fn a_line_with_a_color_shows_under_transparent_text_and_a_transparent_one_does_not() {
    let clear = Rgba::from(ColorRgba::TRANSPARENT);
    for (text, line, shown) in [(clear, Some(RED), true), (clear, None, false), (RED, Some(clear), false)] {
        let Some((lines, _)) = shape("a b", 300.0, false, |tx, id| {
            tx.edit::<Typography>(id)
                .color(Rgba::BLACK)
                .text_decoration(TextDecoration::UNDERLINE);
            let span = tx.create();
            tx.edit::<TextContent>(span).text("word");
            tx.edit::<Typography>(span).color(text).text_decoration_color(line);
            tx.set_children(id, &[span]);
        }) else {
            return;
        };
        assert_eq!(lines.len(), if shown { 2 } else { 1 });
    }
}

#[test]
fn zero_thickness_resolves_to_one_device_pixel_hairline() {
    close(TextDecorStroke::hairline(1.0), 1.0);
    close(TextDecorStroke::hairline(2.0), 0.5);
    close(TextDecorStroke::hairline(0.0), 1.0);
    close(TextDecorStroke::hairline(f32::NAN), 1.0);

    let Some((lines, _)) = shape("word", 300.0, false, |tx, id| {
        tx.edit::<Typography>(id)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_thickness(Length::points(0.0));
    }) else {
        return;
    };
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].rect.height, 0.0);
    close(lines[0].stroke_thickness(1.0).expect("1x hairline"), 1.0);
    close(lines[0].stroke_thickness(2.0).expect("2x hairline"), 0.5);

    let mut invalid = lines[0];
    invalid.rect.width = 0.0;
    assert_eq!(invalid.stroke_thickness(1.0), None);
    invalid.rect.width = 20.0;
    invalid.rect.height = -1.0;
    assert_eq!(invalid.stroke_thickness(1.0), None);
}
