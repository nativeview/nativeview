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
    use nativeview_tables::media::{MediaQuery, ResponsiveRule};
    use nativeview_tables::tables::{Layout, Responsive, ResponsiveRules, Visual};

    let light_bg = Rgba::rgb(240, 240, 240);
    let dark_bg = Rgba::rgb(20, 30, 40);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let mut dark_patch = RowPatch::new();
        dark_patch.set(Visual::BACKGROUND, dark_bg);
        let rules = ResponsiveRules::new(vec![ResponsiveRule::new(
            MediaQuery::dark(),
            dark_patch,
        )]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT).background(light_bg);
        tx.edit::<Responsive>(NodeId::ROOT).rules(Some(&rules));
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
