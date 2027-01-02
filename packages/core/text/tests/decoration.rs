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
        let (a_bars, a_n) = a[0].resolved_rects(1.0);
        let (b_bars, b_n) = b[0].resolved_rects(1.0);
        assert_eq!(a_n, b_n);
        for i in 0..a_n {
            close(b_bars[i].y - a_bars[i].y, 10.0);
        }
        assert_eq!(auto_lines[1..], moved[1..], "{style:?}: auto -> 3");
        assert_eq!(a[1..], b[1..], "{style:?}: 2 -> 12");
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
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|l| l.rect.height == 2.0 && l.style == TextDecorationStyle::Double));
    let (ul, ul_n) = lines[0].resolved_rects(1.0);
    let (ol, ol_n) = lines[1].resolved_rects(1.0);
    assert_eq!((ul_n, ol_n), (2, 2));
    close(ul[0].y, baseline + 4.0);
    close(ul[1].y, baseline + 7.0);
    close(ol[1].y, ol[0].y - 3.0);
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

#[test]
fn double_zero_thickness_leaves_a_visible_gap_at_1x_and_2x() {
    for line in [TextDecoration::UNDERLINE, TextDecoration::OVERLINE, TextDecoration::LINE_THROUGH] {
        let Some((strokes, _)) = shape("nnnn", 300.0, false, |tx, id| {
            tx.edit::<Typography>(id)
                .text_decoration(line)
                .text_decoration_style(TextDecorationStyle::Double)
                .text_decoration_color(Some(RED))
                .text_decoration_thickness(Length::points(0.0))
                .text_underline_offset(Length::points(4.0));
        }) else {
            return;
        };
        for scale in [1.0f32, 2.0f32] {
            let mut bars: Vec<nativeview_engine::LayoutRect> = strokes
                .iter()
                .flat_map(|s| {
                    let (rects, n) = s.resolved_rects(scale);
                    rects.into_iter().take(n)
                })
                .collect();
            assert_eq!(bars.len(), 2, "{line:?} at {scale}x: {bars:?}");
            bars.sort_by(|a, b| a.y.total_cmp(&b.y));
            let gap = bars[1].y - (bars[0].y + bars[0].height);
            assert!(
                gap >= 0.99,
                "{line:?} at {scale}x: double hairline bars touch/overlap (gap={gap}, bars={bars:?})"
            );
        }
    }
}

#[test]
fn shared_fixture_cases_hold_in_core_text() {
    fn parse_rgba(hex: &str) -> Rgba {
        let v = u32::from_str_radix(hex, 16).expect("rgba hex");
        Rgba::new((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    let table = include_str!("../fixtures/text_lines_cases.tsv");
    let mut ran = 0usize;
    for raw in table.lines() {
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = raw.split('\t').collect();
        assert!(cols.len() >= 13, "bad row: {raw}");
        let (id, before, decorated, after) = (cols[0], cols[1], cols[2], cols[3]);
        let expected_intervals: usize = cols[11].parse().expect("intervals");
        let fg = parse_rgba(cols[8]);
        let bg = parse_rgba(cols[9]);
        let deco_color = if cols[10] == "current" { None } else { Some(parse_rgba(cols[10])) };
        let mut lines = TextDecoration::empty();
        if cols[4].contains("underline") { lines |= TextDecoration::UNDERLINE; }
        if cols[4].contains("overline") { lines |= TextDecoration::OVERLINE; }
        if cols[4].contains("line-through") { lines |= TextDecoration::LINE_THROUGH; }
        let style = match cols[5] {
            "double" => TextDecorationStyle::Double,
            "dotted" => TextDecorationStyle::Dotted,
            "dashed" => TextDecorationStyle::Dashed,
            "wavy" => TextDecorationStyle::Wavy,
            _ => TextDecorationStyle::Solid,
        };
        let thickness = if cols[6] == "auto" { Length::AUTO } else { Length::points(cols[6].parse().unwrap()) };
        let offset = if cols[7] == "auto" { Length::AUTO } else { Length::points(cols[7].parse().unwrap()) };
        let shape_case = |override_offset: Option<Length>| -> Option<ShapedParagraph> {
            register_core_tables();
            let engine = CosmicTextEngine::new();
            if !engine.has_system_fonts() { return None; }
            let (mut store, mut paragraphs) = (NodeStore::new(), ParagraphStore::new());
            store.set_realization_order(core_realization_order());
            let mut tx = store.tx();
            let root = tx.create();
            tx.set_children(NodeId::ROOT, &[root]);
            tx.edit::<TextContent>(root).text("");
            tx.edit::<Typography>(root).font_size(20.0).color(fg);
            let mut kids = Vec::new();
            if !before.is_empty() {
                let s = tx.create();
                tx.edit::<TextContent>(s).text(before);
                kids.push(s);
            }
            let mid = tx.create();
            tx.edit::<TextContent>(mid).text(decorated);
            tx.edit::<Typography>(mid)
                .color(fg)
                .text_decoration(lines)
                .text_decoration_style(style)
                .text_decoration_color(deco_color)
                .text_decoration_thickness(thickness)
                .text_underline_offset(override_offset.unwrap_or(offset));
            if bg != Rgba::TRANSPARENT {
                tx.edit::<nativeview_tables::tables::Visual>(mid).background(bg);
            }
            kids.push(mid);
            if !after.is_empty() {
                let s = tx.create();
                tx.edit::<TextContent>(s).text(after);
                kids.push(s);
            }
            tx.set_children(root, &kids);
            tx.commit_into(&mut ChangeSet::default());
            let _ = paragraphs.recompile_paragraph(&store, root, ResolvedTextStyle::default(), false, None, None);
            let view = paragraphs.paragraph_view(&store, root).expect("paragraph");
            let span = NvParagraphSpan {
                owner_node_id: root, base_direction: view.base_direction, flags: view.flags, ..Default::default()
            };
            let mut scene = SceneParagraph::default();
            scene.update_from_view(&store, root, &view, span, None, None, None, false);
            let mut shaped = ShapedParagraph::default();
            assert!(engine.shape_paragraph(&scene, 300.0, &mut shaped));
            Some(shaped)
        };
        let Some(shaped) = shape_case(None) else { return; };
        ran += 1;
        match id {
            "bidi_single_rtl" => {
                assert_eq!(shaped.decor_rects.len(), expected_intervals, "{id}: {:?}", shaped.decor_rects);
                let run1_glyphs: Vec<f32> = shaped.glyphs.iter().filter(|g| g.run_idx == 1).map(|g| g.x).collect();
                let run2_min_x = shaped.glyphs.iter().filter(|g| g.run_idx == 2).map(|g| g.x).reduce(f32::min).unwrap();
                assert!(!run1_glyphs.is_empty());
                assert!(shaped.decor_rects[0].rect.x >= run2_min_x - 1.0, "{id}: line must lie to the right of 'גב'");
            }
            "bidi_split_prefix" => {
                assert_eq!(shaped.decor_rects.len(), expected_intervals, "{id}: {:?}", shaped.decor_rects);
                let mut xs = shaped.decor_rects.clone();
                xs.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
                let gap = xs[1].rect.x - (xs[0].rect.x + xs[0].rect.width);
                assert!(gap > 4.0, "{id}: expected undecorated gap over 'גב', got {gap} ({xs:?})");
            }
            "bg_z_order" => {
                assert!(!shaped.bg_rects.is_empty(), "{id}: must emit bg rect");
                assert!(shaped.decor_rects.iter().any(|s| !s.over_text), "{id}: underline must sit behind glyphs");
                assert!(shaped.decor_rects.iter().any(|s| s.over_text), "{id}: line-through must sit above glyphs");
            }
            "offset_keeps_strike_solid" | "offset_keeps_strike_double" => {
                let auto_shaped = shape_case(Some(Length::AUTO)).unwrap();
                let strikes_a: Vec<_> = auto_shaped.decor_rects.iter().filter(|s| s.over_text).copied().collect();
                let strikes_b: Vec<_> = shaped.decor_rects.iter().filter(|s| s.over_text).copied().collect();
                assert_eq!(strikes_a, strikes_b, "{id}: underline offset altered line-through");
            }
            _ => {}
        }
    }
    assert!(ran >= 9);
}
