//! Unit tests for [`super::CellReplaySink`], clip-scoped borders, wide-glyph clipping, stack
//! overflow unwinding, caret snapping, and compact border suppression.

use nativeview_abi::ColorRgba;
use nativeview_compositor::{CompositorScene, LocalPaintOp, ReplaySink};
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::TextAlign;

use crate::cell::{CellAttrs, CellBuffer, CellGrid};
use crate::color::TermColor;
use crate::units::{CellMetrics, CellRect};

use super::border::{stroke_box_border_compact, BorderGlyphs};
use super::text::paint_plain_text;
use super::CellReplaySink;

#[test]
fn set_default_bg_updates_both_front_and_back_grids() {
    let mut buf = CellBuffer::new(4, 2);
    let bg = ColorRgba::rgb(15, 23, 42);
    buf.set_default_bg(bg);
    assert_eq!(buf.curr().default_bg(), bg);
    assert_eq!(buf.prev().default_bg(), bg);
    buf.finish_frame();
    assert_eq!(buf.curr().default_bg(), bg);
    assert_eq!(buf.prev().default_bg(), bg);
}

#[test]
fn wide_cjk_at_clip_right_minus_one_never_overwrites_outside_clip() {
    let mut grid = CellGrid::new(6, 1);
    grid.set_char(
        4,
        0,
        'X',
        TermColor::Rgb(255, 255, 255),
        TermColor::Reset,
        CellAttrs::NONE,
    );
    let clip = CellRect::new(0, 0, 4, 1);
    paint_plain_text(
        &mut grid,
        CellMetrics::default(),
        true,
        1.0,
        clip,
        None,
        "abc界",
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 48.0,
            height: 16.0,
        },
        400,
        TextAlign::Start,
        ColorRgba::WHITE,
    );
    assert_eq!(grid.glyph_str(2, 0), "c");
    assert_eq!(grid.glyph_str(3, 0), " ");
    assert_eq!(
        grid.glyph_str(4, 0),
        "X",
        "wide char must never spill past clip.right()"
    );
}

#[test]
fn stack_overflow_past_64_unwinds_cleanly_without_corrupting_state() {
    let mut grid = CellGrid::new(10, 4);
    let scene = CompositorScene::new();
    let mut sink = CellReplaySink::new(&mut grid, CellMetrics::default(), true);
    for _ in 0..70 {
        sink.push_opacity(0.99);
        sink.push_transform([1.0, 0.0, 0.0, 1.0, 1.0, 0.0]);
        sink.push_clip(
            LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 80.0,
                height: 64.0,
            },
            0.0,
        );
    }
    for _ in 0..70 {
        sink.pop_clip();
        sink.pop_transform();
        sink.pop_opacity();
    }
    // After unwinding all 70 pushes, painting at (9, 3) with full opacity succeeds unclipped.
    sink.paint_local_op(
        &scene,
        LocalPaintOp::FillRoundedRect {
            local_rect: LayoutRect {
                x: 72.0,
                y: 48.0,
                width: 8.0,
                height: 16.0,
            },
            radius: 0.0,
            color: ColorRgba::rgb(10, 20, 30),
            corner_curve: nativeview_tables::tables::CornerCurve::Circular,
        },
        0.0,
        0.0,
        8.0,
        16.0,
    );
    assert_eq!(grid.get(9, 3).unwrap().bg, TermColor::Rgb(10, 20, 30));
}

#[test]
fn fill_snapped_rect_clips_negative_coords_and_backs_off_continuation_cell() {
    let mut grid = CellGrid::new(6, 2);
    grid.set_grapheme(
        1,
        0,
        "界",
        2,
        TermColor::Rgb(255, 255, 255),
        TermColor::Reset,
        CellAttrs::NONE,
        0,
    );
    let scene = CompositorScene::new();
    let mut sink = CellReplaySink::new(&mut grid, CellMetrics::default(), true);
    // Off-screen negative caret must be ignored (never clamped to (0, 0)).
    sink.paint_local_op(
        &scene,
        LocalPaintOp::FillSnappedRect {
            local_rect: LayoutRect {
                x: -16.0,
                y: -16.0,
                width: 2.0,
                height: 16.0,
            },
            min_local_x: 0.0,
            max_local_x: f32::INFINITY,
            color: ColorRgba::WHITE,
        },
        0.0,
        0.0,
        16.0,
        16.0,
    );
    assert_eq!(sink.last_caret(), None);
    // Caret landing on trailing continuation col 2 of "界" must snap back to leading col 1.
    sink.paint_local_op(
        &scene,
        LocalPaintOp::FillSnappedRect {
            local_rect: LayoutRect {
                x: 16.0,
                y: 0.0,
                width: 2.0,
                height: 16.0,
            },
            min_local_x: 0.0,
            max_local_x: f32::INFINITY,
            color: ColorRgba::WHITE,
        },
        0.0,
        0.0,
        16.0,
        16.0,
    );
    assert_eq!(sink.last_caret(), Some((1, 0)));
}

#[test]
fn compact_same_color_border_suppresses_invisible_pipes() {
    let mut grid = CellGrid::new(8, 2);
    let accent = ColorRgba::rgb(17, 191, 240);
    for x in 0..6 {
        grid.fill_cell_bg(x, 0, TermColor::from_rgba(accent));
    }
    stroke_box_border_compact(
        &mut grid,
        0,
        0,
        6,
        1,
        CellRect::new(0, 0, 8, 2),
        BorderGlyphs::SHARP,
        accent,
        CellAttrs::NONE,
        Some(0),
        false,
    );
    assert_eq!(grid.glyph_str(0, 0), " ");
    assert_eq!(grid.glyph_str(5, 0), " ");
}

#[test]
fn set_color_scheme_updates_media_query_and_repaints_live() {
    use nativeview_abi::ColorScheme;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{Layout, Responsive, Visual};

    let light_bg = Rgba::rgb(240, 240, 240);
    let dark_bg = Rgba::rgb(20, 30, 40);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let mut dark_patch = RowPatch::new();
        dark_patch.set(Visual::BACKGROUND, dark_bg);
        let rules = StyleRules::new(vec![StyleRule::media(MediaQuery::dark(), dark_patch)]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT).background(light_bg);
        tx.edit::<Responsive>(NodeId::ROOT).style_rules(Some(&rules));
        tx.commit_into(&mut changes);
    }

    let mut backend = crate::TuiBackend::new(10, 2);
    backend.set_color_scheme(ColorScheme::Light);
    backend.commit(&store, &changes).expect("light commit");
    assert_eq!(
        backend.grid().cell_bg_rgba(0, 0),
        ColorRgba::rgb(240, 240, 240)
    );

    // Live switch to Dark -> `@media (prefers-color-scheme: dark)` flips cell bg on re-commit.
    assert!(backend.set_color_scheme(ColorScheme::Dark));
    assert!(!backend.set_color_scheme(ColorScheme::Dark));
    backend
        .commit(&store, &ChangeSet::default())
        .expect("dark re-commit");
    assert_eq!(
        backend.grid().cell_bg_rgba(0, 0),
        ColorRgba::rgb(20, 30, 40)
    );
}

#[test]
fn compact_two_row_controls_collapse_spare_row_across_default_and_retina_metrics() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{AlignItems, FlexDirection, Layout, TextContent, Typography, Visual};

    let bg = Rgba::rgb(12, 12, 16);
    let accent = Rgba::rgb(47, 90, 232);
    let tray = Rgba::rgb(24, 24, 27);

    // Test both default 8x16 and macOS Retina CSI 16t cell aspect ratios (18x40, 16x38, 16x40).
    for (px_w, px_h) in [(8u16, 16u16), (18, 40), (16, 38), (16, 40)] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(30.0 * 8.0))
                .height(Length::points(8.0 * 16.0));
            tx.edit::<Visual>(NodeId::ROOT).background(bg);

            // Offset by 24pt so a 32pt tray + 28pt button straddle a row boundary into 2 rows.
            let spacer = tx.create();
            tx.edit::<Layout>(spacer).height(Length::points(24.0));

            let tray_n = tx.create();
            tx.edit::<Layout>(tray_n)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::Center)
                .padding_top(Length::points(2.0))
                .padding_bottom(Length::points(2.0))
                .padding_left(Length::points(4.0))
                .padding_right(Length::points(4.0))
                .height(Length::points(32.0));
            tx.edit::<Visual>(tray_n).background(tray).border_radius(8.0);

            let btn = tx.create();
            tx.edit::<Layout>(btn)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::Center)
                .padding_left(Length::points(8.0))
                .padding_right(Length::points(8.0))
                .height(Length::points(28.0));
            tx.edit::<Visual>(btn).background(accent).border_radius(6.0);

            let lbl = tx.create();
            tx.edit::<TextContent>(lbl).text("Explore");
            tx.edit::<Typography>(lbl).color(Rgba::WHITE);

            tx.set_children(btn, &[lbl]);
            tx.set_children(tray_n, &[btn]);
            tx.set_children(NodeId::ROOT, &[spacer, tray_n]);
            tx.commit_into(&mut changes);
        }
        let mut backend = crate::TuiBackend::new(30, 8);
        backend.apply_cell_pixels(px_w, px_h);
        backend.commit(&store, &changes).expect("commit");

        let accent_c = ColorRgba::rgb(47, 90, 232);
        let tray_c = ColorRgba::rgb(24, 24, 27);
        let accent_rows: Vec<u16> = (0..8)
            .filter(|&y| (0..30).any(|x| backend.grid().cell_bg_rgba(x, y) == accent_c))
            .collect();
        assert_eq!(accent_rows.len(), 1, "cell_px={px_w}x{px_h}: button should occupy 1 row, got {accent_rows:?}");
        let tray_rows: Vec<u16> = (0..8)
            .filter(|&y| (0..30).any(|x| backend.grid().cell_bg_rgba(x, y) == tray_c))
            .collect();
        assert!(
            tray_rows.is_empty() || tray_rows == accent_rows,
            "cell_px={px_w}x{px_h}: tray spare row must collapse with button: tray={tray_rows:?}, btn={accent_rows:?}"
        );
    }
}

#[test]
fn compact_pill_switch_collapses_track_and_keeps_uncollapsed_sibling_fills() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{AlignItems, FlexDirection, Layout, TextContent, Typography, Visual};

    let bg = Rgba::rgb(15, 15, 18);
    let track = Rgba::rgb(47, 90, 232);
    let swatch = Rgba::rgb(200, 50, 50);

    // 44x24pt capsule switch with centered 18x18pt circular thumb -> collapses to 1 row.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(30.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT).background(bg);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer).height(Length::points(18.0));

        let sw_track = tx.create();
        tx.edit::<Layout>(sw_track)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Center)
            .padding_left(Length::points(23.0))
            .width(Length::points(44.0))
            .height(Length::points(24.0));
        tx.edit::<Visual>(sw_track).background(track).border_radius(9999.0);

        let sw_thumb = tx.create();
        tx.edit::<Layout>(sw_thumb)
            .width(Length::points(18.0))
            .height(Length::points(18.0));
        tx.edit::<Visual>(sw_thumb).background(Rgba::WHITE).border_radius(9999.0);

        // Uncollapsed 2-row solid sibling swatch + label inside a 2-row container.
        let box_n = tx.create();
        tx.edit::<Layout>(box_n)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Center)
            .width(Length::points(120.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(box_n).background(track);

        let sw_box = tx.create();
        tx.edit::<Layout>(sw_box)
            .width(Length::points(24.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(sw_box).background(swatch);

        let lbl = tx.create();
        tx.edit::<TextContent>(lbl).text("Label");
        tx.edit::<Typography>(lbl).color(Rgba::WHITE);

        tx.set_children(sw_track, &[sw_thumb]);
        tx.set_children(box_n, &[sw_box, lbl]);
        tx.set_children(NodeId::ROOT, &[spacer, sw_track, box_n]);
        tx.commit_into(&mut changes);
    }
    let mut backend = crate::TuiBackend::new(30, 6);
    backend.commit(&store, &changes).expect("commit");

    let track_c = ColorRgba::rgb(47, 90, 232);
    let swatch_c = ColorRgba::rgb(200, 50, 50);
    // Rows 0..3 hold only spacer + sw_track; switch must occupy exactly 1 row.
    let switch_rows: Vec<u16> = (0..3)
        .filter(|&y| {
            (0..10).any(|x| {
                let c = backend.grid().cell_bg_rgba(x, y);
                c == track_c || c == ColorRgba::WHITE
            })
        })
        .collect();
    assert_eq!(switch_rows.len(), 1, "capsule switch should collapse to 1 row: {switch_rows:?}");

    // Solid 2-row swatch inside `box_n` must preserve both of its rows despite sibling `Label`.
    let swatch_rows: Vec<u16> = (0..6)
        .filter(|&y| (0..10).any(|x| backend.grid().cell_bg_rgba(x, y) == swatch_c))
        .collect();
    assert_eq!(swatch_rows.len(), 2, "uncollapsed 2-row swatch must retain both rows: {swatch_rows:?}");
}

#[test]
fn enclosing_border_protects_perimeter_and_thin_shapes_render_crisp_glyphs() {
    use nativeview_tables::tables::CornerCurve;

    let mut grid = CellGrid::new(24, 6);
    let scene = CompositorScene::new();

    // 3-row rounded bordered box at rows 0..3; inner child ending 1pt above bottom border must not
    // stomp row 2's `╰──╯`.
    {
        let mut sink = CellReplaySink::new(&mut grid, CellMetrics::default(), true);
        let outer = LayoutRect { x: 0.0, y: 0.0, width: 160.0, height: 48.0 };
        sink.paint_local_op(
            &scene,
            LocalPaintOp::StrokeRoundedRect {
                local_rect: outer,
                radius: 8.0,
                width: 1.0,
                color: ColorRgba::rgb(120, 130, 140),
                corner_curve: CornerCurve::Circular,
                border_style: nativeview_tables::tables::BorderStyle::Solid,
            },
            0.0, 0.0, outer.width, outer.height,
        );
        let child = LayoutRect { x: 100.0, y: 12.0, width: 58.0, height: 34.0 };
        sink.paint_local_op(
            &scene,
            LocalPaintOp::FillRoundedRect {
                local_rect: child,
                radius: 4.0,
                color: ColorRgba::rgb(30, 40, 60),
                corner_curve: CornerCurve::Circular,
            },
            0.0, 0.0, child.width, child.height,
        );

        // Thin horizontal bar (4pt tall), vertical divider (1pt wide), circular dot (7x7pt),
        // zero-size rect, NaN-pos dot (must paint nothing), and border-hugging dot (clamped off row 0).
        let bar = LayoutRect { x: 8.0, y: 54.0, width: 80.0, height: 4.0 };
        let vdiv = LayoutRect { x: 100.0, y: 48.0, width: 1.0, height: 16.0 };
        let dot = LayoutRect { x: 120.0, y: 52.0, width: 7.0, height: 7.0 };
        let empty = LayoutRect { x: 140.0, y: 52.0, width: 0.0, height: 0.0 };
        let nan_dot = LayoutRect { x: f32::NAN, y: f32::NAN, width: 7.0, height: 7.0 };
        let edge_dot = LayoutRect { x: 16.0, y: 2.0, width: 7.0, height: 7.0 };
        for (r, rad, col) in [
            (bar, 2.0, ColorRgba::rgb(100, 150, 255)),
            (vdiv, 0.0, ColorRgba::rgb(120, 120, 120)),
            (dot, 3.5, ColorRgba::rgb(74, 222, 128)),
            (empty, 0.0, ColorRgba::WHITE),
            (nan_dot, 3.5, ColorRgba::WHITE),
            (edge_dot, 3.5, ColorRgba::rgb(74, 222, 128)),
        ] {
            sink.paint_local_op(
                &scene,
                LocalPaintOp::FillRoundedRect {
                    local_rect: r,
                    radius: rad,
                    color: col,
                    corner_curve: CornerCurve::Circular,
                },
                0.0, 0.0, r.width, r.height,
            );
        }

        // 3-col full capsule suppresses `│`; 2-col non-capsule suppresses `│`; 3-col non-capsule
        // keycap (`radius = 4`) keeps its `│` edges.
        for (wx, w, rad) in [(16.0, 24.0, 12.0), (56.0, 16.0, 2.0), (88.0, 24.0, 4.0)] {
            sink.paint_local_op(
                &scene,
                LocalPaintOp::StrokeRoundedRect {
                    local_rect: LayoutRect { x: 0.0, y: 0.0, width: w, height: 24.0 },
                    radius: rad,
                    width: 1.0,
                    color: ColorRgba::WHITE,
                    corner_curve: CornerCurve::Circular,
                    border_style: nativeview_tables::tables::BorderStyle::Solid,
                },
                wx, 64.0, w, 24.0,
            );
        }
    }
    assert_eq!(grid.glyph_str(0, 0), "╭", "NaN dot must not paint at (0, 0)");
    assert_eq!(grid.glyph_str(2, 0), "─", "dot strictly inside border must not overwrite row 0");
    assert_eq!(grid.glyph_str(2, 1), "●", "border-hugging dot must clamp into interior row 1");
    assert_eq!(grid.glyph_str(15, 2), "─", "child must not overwrite enclosing bottom border");
    assert_eq!(grid.glyph_str(19, 2), "╯", "enclosing bottom-right corner must stay intact");
    assert_eq!(grid.glyph_str(2, 3), "━", "4pt horizontal bar should render as heavy rule");
    assert_eq!(grid.glyph_str(12, 3), "│", "1pt vertical divider should render as rule");
    assert_eq!(grid.glyph_str(15, 3), "●", "7x7pt circle should render as dot");
    assert_eq!(grid.glyph_str(17, 3), " ", "0x0 rect must not render a dot");
    assert_eq!(grid.glyph_str(2, 4), " ", "3-col capsule must suppress compact pipes");
    assert_eq!(grid.glyph_str(7, 4), " ", "2-col non-capsule must suppress compact pipes");
    assert_eq!(grid.glyph_str(11, 4), "│", "3-col non-capsule keycap must keep left border");
    assert_eq!(grid.glyph_str(13, 4), "│", "3-col non-capsule keycap must keep right border");

    // Outset focus outline (`local_rect` inset by -2pt around the 3-col puck) must render heavy corners.
    {
        let mut sink = CellReplaySink::new(&mut grid, CellMetrics::default(), true);
        sink.paint_local_op(
            &scene,
            LocalPaintOp::StrokeRoundedRect {
                local_rect: LayoutRect { x: -2.0, y: -2.0, width: 28.0, height: 28.0 },
                radius: 12.0,
                width: 2.0,
                color: ColorRgba::WHITE,
                corner_curve: CornerCurve::Circular,
                border_style: nativeview_tables::tables::BorderStyle::Solid,
            },
            16.0, 64.0, 24.0, 24.0,
        );
    }
    assert_eq!(grid.glyph_str(1, 3), "┏", "outset focus outline must render heavy top-left corner");
    assert_eq!(grid.glyph_str(1, 4), "┃", "outset focus outline must render heavy left edge");
}

#[test]
fn text_right_border_clamping_retina_divider_and_compact_fill_safety_guards() {
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{
        AlignItems, FlexDirection, Layout, Overflow, TextContent, Typography, Visual, WhiteSpace,
    };

    // 1a. Text inside a 10-col bordered card must never overwrite col 9's `│` even with NoWrap.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(3.0 * 16.0))
            .padding_left(Length::points(12.0))
            .padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .border_width(1.0)
            .border_color(Rgba::rgb(120, 130, 140));
        let lbl = tx.create();
        tx.edit::<Layout>(lbl).width(Length::points(64.0)).height(Length::points(16.0));
        tx.edit::<TextContent>(lbl).text("123456789012");
        tx.edit::<Typography>(lbl).color(Rgba::WHITE).white_space(WhiteSpace::NoWrap);
        tx.set_children(NodeId::ROOT, &[lbl]);
        tx.commit_into(&mut changes);
    }
    let mut backend = crate::TuiBackend::new(10, 3);
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.grid().glyph_str(9, 1), "│", "text must not overwrite enclosing right border");

    // 1b. Left-clamped interior text (`border_width=1, padding_left=0`) in a 20-col bordered card
    //     must preserve both multi-col ("Play") and 1-col ("+") text while protecting col 0.
    let mut ls = NodeStore::new();
    let mut lc = ChangeSet::default();
    {
        let mut tx = ls.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(4.0 * 16.0))
            .padding_top(Length::points(16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .border_width(1.0)
            .border_color(Rgba::rgb(120, 130, 140));
        let play = tx.create();
        tx.edit::<Layout>(play).width(Length::points(32.0)).height(Length::points(16.0));
        tx.edit::<TextContent>(play).text("Play");
        tx.edit::<Typography>(play).color(Rgba::WHITE);
        let plus = tx.create();
        tx.edit::<Layout>(plus).width(Length::points(8.0)).height(Length::points(16.0));
        tx.edit::<TextContent>(plus).text("+");
        tx.edit::<Typography>(plus).color(Rgba::WHITE);
        tx.set_children(NodeId::ROOT, &[play, plus]);
        tx.commit_into(&mut lc);
    }
    let mut lb = crate::TuiBackend::new(20, 4);
    lb.commit(&ls, &lc).expect("left-clamped commit");
    assert_eq!(lb.grid().glyph_str(0, 1), "│", "left border stays intact");
    assert_eq!(lb.grid().glyph_str(0, 2), "│", "left border stays intact on 1-col row");
    assert!(
        lb.snapshot_text().contains("│Play ") && lb.snapshot_text().contains("│+ "),
        "left-clamped multi-col and 1-col text must stay visible:\n{}",
        lb.snapshot_text()
    );

    // 2. Vertical 1x16pt divider at Retina ch=20pt (`y=11..27`) must not vanish, AND a dot-sized
    //    7x7pt switch thumb at x=12.0 (`snap x0==x1==2`) must still collapse its 2-row pill track.
    let mut grid = CellGrid::new(12, 4);
    let scene = CompositorScene::new();
    let pill_bg = ColorRgba::rgb(47, 90, 232);
    {
        let metrics = CellMetrics { cell_width: 8.0, cell_height: 20.0 };
        let mut sink = CellReplaySink::new(&mut grid, metrics, true);
        sink.paint_local_op(
            &scene,
            LocalPaintOp::FillRoundedRect {
                local_rect: LayoutRect { x: 24.0, y: 11.0, width: 1.0, height: 16.0 },
                radius: 0.0,
                color: ColorRgba::WHITE,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            0.0, 0.0, 1.0, 16.0,
        );
    }
    assert_eq!(grid.glyph_str(3, 0), "│", "< ch vertical divider must not vanish on Retina rounding");

    let mut dgrid = CellGrid::new(10, 4);
    {
        let mut sink = CellReplaySink::new(&mut dgrid, CellMetrics::default(), true);
        sink.paint_backdrop(LayoutRect { x: 0.0, y: 0.0, width: 80.0, height: 64.0 }, ColorRgba::BLACK);
        // 32x24pt pill track (rows 1..3) + 7x7pt circular thumb at x=12 (`round(12/8)==round(19/8)==2`).
        sink.paint_local_op(
            &scene,
            LocalPaintOp::FillRoundedRect {
                local_rect: LayoutRect { x: 8.0, y: 18.0, width: 32.0, height: 24.0 },
                radius: 12.0,
                color: pill_bg,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            0.0, 0.0, 32.0, 24.0,
        );
        sink.paint_local_op(
            &scene,
            LocalPaintOp::FillRoundedRect {
                local_rect: LayoutRect { x: 12.0, y: 26.5, width: 7.0, height: 7.0 },
                radius: 3.5,
                color: ColorRgba::WHITE,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            0.0, 0.0, 7.0, 7.0,
        );
    }
    let pill_rows: Vec<u16> = (0..4)
        .filter(|&y| (0..10).any(|x| dgrid.cell_bg_rgba(x, y) == pill_bg))
        .collect();
    assert_eq!(pill_rows.len(), 1, "dot-sized thumb with x0==x1 must still collapse 2-row pill: {pill_rows:?}");
    assert_eq!(dgrid.glyph_str(1, pill_rows[0]), "●", "dot thumb should paint on collapsed pill row");

    // 3. Vertically clipped 3-row box (39pt < 2.5*16, y=23..62 -> unclipped rows 1..4 clipped to
    //    rows 2..4) and 2-row stacked text must NOT collapse.
    let mut s2 = NodeStore::new();
    let mut c2 = ChangeSet::default();
    let card_bg = Rgba::rgb(40, 60, 120);
    {
        let mut tx = s2.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(160.0))
            .height(Length::points(64.0));
        let stack = tx.create();
        tx.edit::<Layout>(stack)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(80.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(stack).background(card_bg);
        let l1 = tx.create();
        tx.edit::<TextContent>(l1).text("Row A");
        let l2 = tx.create();
        tx.edit::<TextContent>(l2).text("Row B");
        tx.set_children(stack, &[l1, l2]);

        // 2-row clip viewport (y=32..64, rows 2..4) clipping a 39pt (< 40pt) 3-row box at y=23..62.
        let vp = tx.create();
        tx.edit::<Layout>(vp)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::Center)
            .width(Length::points(80.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(vp)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        let tall = tx.create();
        tx.edit::<Layout>(tall)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Center)
            .flex_shrink(0.0)
            .margin_top(Length::points(-9.0))
            .width(Length::points(80.0))
            .height(Length::points(39.0));
        tx.edit::<Visual>(tall).background(card_bg);
        let tl = tx.create();
        tx.edit::<TextContent>(tl).text("Clipped");
        tx.set_children(tall, &[tl]);
        tx.set_children(vp, &[tall]);

        tx.set_children(NodeId::ROOT, &[stack, vp]);
        tx.commit_into(&mut c2);
    }
    let mut b2 = crate::TuiBackend::new(20, 4);
    b2.commit(&s2, &c2).expect("commit 2");
    let card_c = ColorRgba::rgb(40, 60, 120);
    assert_eq!(b2.grid().cell_bg_rgba(0, 0), card_c, "stacked 2-row card top row stays filled");
    assert_eq!(b2.grid().cell_bg_rgba(0, 1), card_c, "stacked 2-row card bottom row stays filled");
    assert_eq!(b2.grid().cell_bg_rgba(0, 2), card_c, "clipped 3-row 39pt box row 2 stays filled");
    assert_eq!(b2.grid().cell_bg_rgba(0, 3), card_c, "clipped 3-row 39pt box row 3 stays filled");
}
