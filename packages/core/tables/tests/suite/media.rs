//! Deep unit, repr(C) layout, and breakpoint partition tests for
//! `nativeview_tables::media` (zero serialization; CSS `@media` emission tests live in `nativeview-backend-web`).

use std::mem::{align_of, offset_of, size_of};

use nativeview_abi::ColorRgba;
use nativeview_tables::media::{
    ColorScheme, MediaEnv, MediaPointer, MediaQuery, RowPatch, MEDIA_FLAG_HAS_MAX_WIDTH,
    MEDIA_FLAG_HAS_MIN_WIDTH, MEDIA_FLAG_HAS_REDUCED_MOTION, MEDIA_FLAG_REDUCED_MOTION_VAL,
};
use nativeview_tables::tables::{Layout, Typography, Visual};
use nativeview_tables::StylePatchExt;

#[test]
fn media_query_repr_c_8_byte_abi_layout_and_raw_validation() {
    assert_eq!(size_of::<MediaQuery>(), 8);
    assert_eq!(align_of::<MediaQuery>(), 2);
    assert_eq!(offset_of!(MediaQuery, min_width_px), 0);
    assert_eq!(offset_of!(MediaQuery, max_width_px), 2);
    assert_eq!(offset_of!(MediaQuery, flags), 4);
    assert_eq!(offset_of!(MediaQuery, color_scheme), 5);
    assert_eq!(offset_of!(MediaQuery, pointer), 6);
    assert_eq!(offset_of!(MediaQuery, extra_flags), 7);

    let q = MediaQuery::width_range(600, 1023)
        .and_color_scheme(ColorScheme::Dark)
        .and_reduced_motion(true)
        .and_pointer(MediaPointer::Coarse);
    assert_eq!(q.min_width_opt(), Some(600));
    assert_eq!(q.max_width_opt(), Some(1023));
    assert_eq!(q.color_scheme_opt(), Some(ColorScheme::Dark));
    assert_eq!(q.reduced_motion_opt(), Some(true));
    assert_eq!(q.pointer_opt(), Some(MediaPointer::Coarse));
    assert_eq!(
        q.flags,
        MEDIA_FLAG_HAS_MIN_WIDTH
            | MEDIA_FLAG_HAS_MAX_WIDTH
            | MEDIA_FLAG_HAS_REDUCED_MOTION
            | MEDIA_FLAG_REDUCED_MOTION_VAL
    );

    // Invalid raw FFI discriminants are rejected cleanly without panicking.
    let bad_scheme = MediaQuery { color_scheme: 9, ..MediaQuery::EMPTY };
    assert!(!bad_scheme.is_valid());
    assert!(!bad_scheme.matches(&MediaEnv::default()));

    let bad_ptr = MediaQuery { pointer: 3, ..MediaQuery::EMPTY };
    assert!(!bad_ptr.is_valid());
    assert!(!bad_ptr.matches(&MediaEnv::default()));

    let impossible = MediaQuery::width_range(1000, 500);
    assert!(!impossible.is_valid());
    assert!(!impossible.matches(&MediaEnv::default()));
}

#[test]
fn size_class_and_custom_breakpoints_partition_widths_with_zero_gap_or_overlap() {
    for quarter in 0..=6400 {
        let w = quarter as f32 * 0.25;
        let env = MediaEnv { width_pt: w, ..Default::default() };
        let hits = [
            MediaQuery::compact().matches(&env),
            MediaQuery::medium().matches(&env),
            MediaQuery::expanded().matches(&env),
        ]
        .into_iter()
        .filter(|&b| b)
        .count();
        assert_eq!(hits, 1, "expected exact partition at width={w}");

        for bp in [480u16, 768, 960, 1200] {
            let below = MediaQuery::max_width(bp - 1).matches(&env);
            let at_or_above = MediaQuery::min_width(bp).matches(&env);
            assert_ne!(below, at_or_above, "gap or overlap at bp={bp}, w={w}");
        }
    }

    let env_959_98 = MediaEnv { width_pt: 959.98, ..Default::default() };
    let env_960_0 = MediaEnv { width_pt: 960.0, ..Default::default() };
    assert!(MediaQuery::max_width(959).matches(&env_959_98));
    assert!(!MediaQuery::min_width(960).matches(&env_959_98));
    assert!(!MediaQuery::max_width(959).matches(&env_960_0));
    assert!(MediaQuery::min_width(960).matches(&env_960_0));

    for bad_w in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let env = MediaEnv { width_pt: bad_w, ..Default::default() };
        assert!(!MediaQuery::min_width(0).matches(&env));
        assert!(!MediaQuery::max_width(1000).matches(&env));
        assert!(MediaQuery::light().matches(&env));
    }
}

#[test]
fn single_side_padding_and_margin_helpers_preserve_unrelated_edges_and_logical_state() {
    use nativeview_store::Length;

    // Single-side vertical padding leaves other edges and PADDING_INLINE_LOGICAL untouched.
    let pb = RowPatch::new().padding_bottom(24.0);
    assert_eq!(pb.get_prop(Layout::PADDING_BOTTOM), Some(Length::points(24.0)));
    assert_eq!(pb.get_prop(Layout::PADDING_TOP), None);
    assert_eq!(pb.get_prop(Layout::PADDING_LEFT), None);
    assert_eq!(pb.get_prop(Layout::PADDING_RIGHT), None);
    assert_eq!(pb.get_prop(Layout::PADDING_INLINE_LOGICAL), None);

    let py = RowPatch::new().padding_y(12.0);
    assert_eq!(py.get_prop(Layout::PADDING_TOP), Some(Length::points(12.0)));
    assert_eq!(py.get_prop(Layout::PADDING_BOTTOM), Some(Length::points(12.0)));
    assert_eq!(py.get_prop(Layout::PADDING_LEFT), None);
    assert_eq!(py.get_prop(Layout::PADDING_RIGHT), None);
    assert_eq!(py.get_prop(Layout::PADDING_INLINE_LOGICAL), None);

    // Horizontal padding helpers clear PADDING_INLINE_LOGICAL to false without touching top/bottom.
    let px = RowPatch::new().padding_x(16.0);
    assert_eq!(px.get_prop(Layout::PADDING_LEFT), Some(Length::points(16.0)));
    assert_eq!(px.get_prop(Layout::PADDING_RIGHT), Some(Length::points(16.0)));
    assert_eq!(px.get_prop(Layout::PADDING_TOP), None);
    assert_eq!(px.get_prop(Layout::PADDING_BOTTOM), None);
    assert_eq!(px.get_prop(Layout::PADDING_INLINE_LOGICAL), Some(false));

    let pl = RowPatch::new().padding_left(6.0);
    assert_eq!(pl.get_prop(Layout::PADDING_LEFT), Some(Length::points(6.0)));
    assert_eq!(pl.get_prop(Layout::PADDING_RIGHT), None);
    assert_eq!(pl.get_prop(Layout::PADDING_INLINE_LOGICAL), Some(false));

    let pr = RowPatch::new().padding_right(9.0);
    assert_eq!(pr.get_prop(Layout::PADDING_RIGHT), Some(Length::points(9.0)));
    assert_eq!(pr.get_prop(Layout::PADDING_LEFT), None);
    assert_eq!(pr.get_prop(Layout::PADDING_INLINE_LOGICAL), Some(false));

    let neg_mar = RowPatch::new()
        .margin_top(-6.0)
        .margin_bottom(14.0)
        .margin_x(-8.0);
    assert_eq!(neg_mar.get_prop(Layout::MARGIN_TOP), Some(Length::points(-6.0)));
    assert_eq!(neg_mar.get_prop(Layout::MARGIN_BOTTOM), Some(Length::points(14.0)));
    assert_eq!(neg_mar.get_prop(Layout::MARGIN_LEFT), Some(Length::points(-8.0)));
    assert_eq!(neg_mar.get_prop(Layout::MARGIN_RIGHT), Some(Length::points(-8.0)));
    assert_eq!(neg_mar.get_prop(Layout::MARGIN_INLINE_LOGICAL), Some(false));
    assert_eq!(RowPatch::new().margin_y(10.0).get_prop(Layout::MARGIN_INLINE_LOGICAL), None);
    assert_eq!(RowPatch::new().margin_left(f32::NAN).get_prop(Layout::MARGIN_LEFT), Some(Length::points(0.0)));

    let mut merged = RowPatch::new().padding_inline_start(20.0).margin_inline_end(12.0);
    merged.merge(&RowPatch::new().padding_bottom(10.0).margin_top(4.0));
    assert_eq!(merged.get_prop(Layout::PADDING_INLINE_LOGICAL), Some(true));
    assert_eq!(merged.get_prop(Layout::MARGIN_INLINE_LOGICAL), Some(true));
}

#[test]
fn promoted_style_patch_ext_helpers_round_trip_through_nodestore() {
    use nativeview_store::{ChangeSet, FlatResource, GridLine, Length, NodeStore, RowPatchView};
    use nativeview_tables::tables::{
        register_core_tables, AlignSelf, FontStyle, GridItem, Interaction, OverflowAnchor,
        OverflowWrap, OverscrollBehavior, PointerCaptureMode, PointerEvents, Scroll, TouchAction,
        Transform, Visibility, WhiteSpace,
    };

    register_core_tables();
    let patch = RowPatch::new()
        .align_self(AlignSelf::Center)
        .flex(2.0)
        .min_width_pct(25.0)
        .max_height_pct(80.0)
        .position_sticky()
        .inset_top_px(12.0)
        .rtl()
        .grid_column_start(GridLine::Line(2))
        .grid_column_end(GridLine::Span(3))
        .grid_row_start(GridLine::Line(1))
        .grid_row_end(GridLine::Line(4))
        .visibility(Visibility::Hidden)
        .outline(2.0, ColorRgba::rgb(14, 165, 233))
        .outline_offset(3.0)
        .italic()
        .line_height_px(22.0)
        .white_space(WhiteSpace::NoWrap)
        .overflow_wrap(OverflowWrap::BreakWord)
        .overscroll_behavior(OverscrollBehavior::Contain)
        .overflow_anchor(OverflowAnchor::None)
        .pointer_events_none()
        .touch_action(TouchAction::PAN_Y)
        .capture_on_primary_down()
        .group()
        .translate_x(10.0)
        .translate_y(-4.0)
        .scale_x(1.25)
        .scale_y(0.75)
        .transform_origin(0.25, 0.75);

    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch view");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let id = {
        let mut tx = store.tx();
        let id = tx.create();
        tx.apply_row_patch(id, view);
        tx.commit_into(&mut changes);
        id
    };

    let l = store.row::<Layout>(id);
    assert_eq!(l.align_self(), AlignSelf::Center);
    assert_eq!(l.flex_basis(), Length::percent(0.0));
    assert_eq!(l.inset_top(), Length::points(12.0));
    let gi = store.row::<GridItem>(id);
    assert_eq!((gi.column_start(), gi.column_end()), (GridLine::Line(2), GridLine::Span(3)));
    assert_eq!((gi.row_start(), gi.row_end()), (GridLine::Line(1), GridLine::Line(4)));
    let v = store.row::<Visual>(id);
    assert_eq!(v.visibility(), Visibility::Hidden);
    assert_eq!(v.outline_width(), 2.0);
    assert_eq!(v.outline_offset(), 3.0);
    let t = store.row::<Typography>(id);
    assert_eq!(t.font_style(), FontStyle::Italic);
    assert_eq!(t.line_height(), Length::points(22.0));
    assert_eq!(t.white_space(), WhiteSpace::NoWrap);
    assert_eq!(t.overflow_wrap(), OverflowWrap::BreakWord);
    let sc = store.row::<Scroll>(id);
    assert_eq!(sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(sc.overscroll_behavior_y(), OverscrollBehavior::Contain);
    assert_eq!(sc.overflow_anchor(), OverflowAnchor::None);
    let inter = store.row::<Interaction>(id);
    assert_eq!(inter.pointer_events(), Some(PointerEvents::None));
    assert_eq!(inter.touch_action(), TouchAction::PAN_Y);
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
    assert!(inter.is_group());
    let tf = store.row::<Transform>(id);
    assert_eq!((tf.translate_x(), tf.translate_y()), (10.0, -4.0));
    assert_eq!((tf.scale_x(), tf.scale_y()), (1.25, 0.75));
    assert_eq!((tf.origin_x(), tf.origin_y()), (0.25, 0.75));
}
