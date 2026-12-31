//! Deep unit & zero-alloc tests for `nativeview_engine::snapshots`: `LayoutSnapshot`,
//! `VisualSnapshot`, `apply_patch_to_*`, `apply_patch_view_to_*`, `transform_from_patch*`,
//! and `VisualSnapshot::without_box_paint`.

use std::hint::black_box;

use nativeview_abi::{ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify};
use nativeview_engine::snapshots::{
    apply_patch_to_layout, apply_patch_to_layout_ext, apply_patch_to_visual,
    apply_patch_view_to_layout, apply_patch_view_to_layout_ext, apply_patch_view_to_visual,
    transform_from_patch, transform_from_patch_view, LayoutSnapshot, VisualSnapshot,
};
use nativeview_store::{ChangeSet, FlatResource, NodeStore, RowPatch, RowPatchView, ValidatedWords};
use nativeview_tables::interaction::{visit_state_style_rules_in_cascade, InteractionState};
use nativeview_tables::layout_ext::{GridTrack, LayoutDirection, LayoutExt, PositionMode};
use nativeview_tables::media::{FlexWrap, MediaQuery, Overflow, TextAlign};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, AlignSelf, BorderCornerJoin, CornerRadiusMode, Display, GridLayout,
    GridTracks, Layout, Typography, Visual,
};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::count_allocs;

fn assert_close(actual: f32, expected: f32, eps: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= eps,
        "{label}: expected {expected}, got {actual}"
    );
}

#[test]
fn responsive_row_patch_applies_all_26_fields_to_snapshots() {
    assert!(RowPatch::new().is_empty());

    let full_patch = RowPatch::new()
        .flex_direction(FlexDirection::RowReverse)
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::Baseline)
        .flex_grow(2.5)
        .flex_shrink(0.5)
        .gap(14.0)
        .width_pct(75.0)
        .height_px(420.0)
        .min_width_px(320.0)
        .max_width_px(1200.0)
        .min_height(Dimension::Auto)
        .max_height(Dimension::Percent(90.0))
        .padding_insets(EdgeInsets { top: 4.0, right: 8.0, bottom: 12.0, left: 16.0 })
        .margin_xy(20.0, 10.0)
        .bg(ColorRgba::rgba(15, 23, 42, 240))
        .color(ColorRgba::rgb(248, 250, 252))
        .border(2.0, ColorRgba::rgb(59, 130, 246))
        .radius(12.0)
        .opacity(0.92)
        .font_size(18.5)
        .z_index(42)
        .flex_wrap(FlexWrap::Wrap)
        .overflow(Overflow::Auto)
        .text_align(TextAlign::Center)
        .font_weight(700);
    assert!(!full_patch.is_empty());

    let rule = StyleRule::media(MediaQuery::expanded(), full_patch);
    assert_eq!(rule.predicate.media, Some(MediaQuery::expanded()));

    let mut layout = LayoutSnapshot::default();
    let mut style = VisualSnapshot::default();
    apply_patch_to_layout(&rule.patch, &mut layout);
    apply_patch_to_visual(&rule.patch, &mut style);

    assert_eq!(layout.flex_direction, FlexDirection::RowReverse);
    assert_eq!(layout.justify_content, FlexJustify::SpaceBetween);
    assert_eq!(layout.align_items, FlexAlign::Baseline);
    assert_eq!(layout.flex_grow, 2.5);
    assert_eq!(layout.flex_shrink, 0.5);
    assert_eq!(layout.gap, 14.0);
    assert_eq!(layout.width, Dimension::Percent(75.0));
    assert_eq!(layout.height, Dimension::Points(420.0));
    assert_eq!(layout.min_width, Dimension::Points(320.0));
    assert_eq!(layout.max_width, Dimension::Points(1200.0));
    assert_eq!(layout.min_height, Dimension::Auto);
    assert_eq!(layout.max_height, Dimension::Percent(90.0));
    assert_eq!(layout.padding, EdgeInsets { top: 4.0, right: 8.0, bottom: 12.0, left: 16.0 });
    assert_eq!(layout.margin, EdgeInsets::symmetric(10.0, 20.0));
    assert_eq!(style.background, ColorRgba::rgba(15, 23, 42, 240));
    assert_eq!(style.text_color, ColorRgba::rgb(248, 250, 252));
    assert_eq!(style.border_width, 2.0);
    assert_eq!(style.border_color, ColorRgba::rgb(59, 130, 246));
    assert_eq!(style.border_radius, 12.0);
    assert_eq!(style.opacity, 0.92);
    assert_eq!(style.font_size, 18.5);
    assert_eq!(style.z_index, Some(nativeview_abi::ZIndex(42)));
    assert_eq!(rule.patch.get_prop(Layout::FLEX_WRAP), Some(FlexWrap::Wrap));
    assert_eq!(rule.patch.get_prop(Visual::OVERFLOW_X), Some(Overflow::Auto));
    assert_eq!(rule.patch.get_prop(Typography::TEXT_ALIGN), Some(TextAlign::Center));
    assert_eq!(rule.patch.get_prop(Typography::FONT_WEIGHT), Some(700));
}

#[test]
fn single_side_padding_and_logical_overrides_apply_to_snapshots() {
    let mut snap = LayoutSnapshot::default();
    apply_patch_to_layout(
        &RowPatch::new().padding_insets(EdgeInsets { top: 4.0, right: 8.0, bottom: 12.0, left: 16.0 }),
        &mut snap,
    );
    apply_patch_to_layout(&RowPatch::new().padding_bottom(32.0), &mut snap);
    assert_eq!(snap.padding, EdgeInsets { top: 4.0, right: 8.0, bottom: 32.0, left: 16.0 });
    apply_patch_to_layout(&RowPatch::new().padding_x(20.0), &mut snap);
    assert_eq!(snap.padding, EdgeInsets { top: 4.0, right: 20.0, bottom: 32.0, left: 20.0 });
    apply_patch_to_layout(&RowPatch::new().padding_top(10.0), &mut snap);
    assert_eq!(snap.padding, EdgeInsets { top: 10.0, right: 20.0, bottom: 32.0, left: 20.0 });

    let bad_pad = RowPatch::new()
        .padding_top(-5.0)
        .padding_right(f32::NAN)
        .padding_bottom(f32::INFINITY)
        .padding_left(f32::NEG_INFINITY);
    let mut bad_snap = LayoutSnapshot::default();
    apply_patch_to_layout(&bad_pad, &mut bad_snap);
    assert_eq!(bad_snap.padding, EdgeInsets::all(0.0));

    let mut merged = RowPatch::new().padding_inline_start(20.0).margin_inline_end(12.0);
    merged.merge(&RowPatch::new().padding_bottom(10.0).margin_top(4.0));
    let mut ext = LayoutExt::default();
    apply_patch_to_layout_ext(&merged, &mut ext);
    assert_eq!(ext.padding_inline.start, Some(20.0));
    assert_eq!(ext.margin_inline.end, Some(12.0));

    apply_patch_to_layout_ext(&RowPatch::new().padding_left(8.0).margin_right(6.0), &mut ext);
    assert_eq!(ext.padding_inline.start, None);
    assert_eq!(ext.margin_inline.end, None);

    let promoted = RowPatch::new()
        .align_self(AlignSelf::Center)
        .flex(2.0)
        .min_width_pct(25.0)
        .max_height_pct(80.0);
    let mut psnap = LayoutSnapshot::default();
    apply_patch_to_layout(&promoted, &mut psnap);
    assert_eq!(psnap.align_self, AlignSelf::Center);
    assert_eq!(psnap.flex_grow, 2.0);
    assert_eq!(psnap.flex_shrink, 1.0);
    assert_eq!(psnap.min_width, Dimension::Percent(25.0));
    assert_eq!(psnap.max_height, Dimension::Percent(80.0));
}

#[test]
fn row_patch_merges_and_applies_extended_layout_and_transform() {
    register_core_tables();
    let mut store = NodeStore::new();
    let (cols1, cols3) = {
        let mut tx = store.tx();
        let n1 = tx.create();
        let n3 = tx.create();
        tx.edit::<GridLayout>(n1)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_minmax_zero_fr(1)])));
        tx.edit::<GridLayout>(n3)
            .template_columns(Some(&GridTracks::new(vec![GridTrack::repeat_minmax_zero_fr(3)])));
        let mut ch = ChangeSet::default();
        tx.commit_into(&mut ch);
        (
            store.row::<GridLayout>(n1).template_columns(),
            store.row::<GridLayout>(n3).template_columns(),
        )
    };

    let p1 = RowPatch::new()
        .display_grid()
        .grid_cols_id(cols1)
        .flex_basis_px(120.0)
        .aspect_ratio(16.0 / 9.0)
        .position(PositionMode::Sticky)
        .inset_top(Dimension::Points(12.0))
        .direction(LayoutDirection::Rtl)
        .padding_inline_start(16.0)
        .translate(4.0, 8.0);
    let p2 = RowPatch::new().grid_cols_id(cols3).scale(1.1);
    let mut merged = p1;
    merged.merge(&p2);

    let mut ext = LayoutExt::default();
    apply_patch_to_layout_ext(&merged, &mut ext);
    assert_eq!(ext.display, Display::Grid);
    assert_eq!(merged.get_res_id(GridLayout::TEMPLATE_COLUMNS), Some(cols3));
    let view = store.resource::<GridTracks>(cols3).unwrap();
    assert_eq!(view.len(), 1);
    match view.iter().next().expect("track") {
        nativeview_tables::tables::GridTrackView::Repeat(r) => {
            assert_eq!(r.count(), nativeview_tables::layout_ext::RepeatCount::Fixed(3));
            assert_eq!(r.iter().count(), 1);
        }
        other => panic!("expected Repeat(3, minmax(0, 1fr)), got {other:?}"),
    }
    assert_eq!(ext.flex_basis, Dimension::Points(120.0));
    assert_close(ext.aspect_ratio.unwrap(), 16.0 / 9.0, 1e-5, "aspect");
    assert_eq!(ext.position, PositionMode::Sticky);
    assert_eq!(ext.insets.top, Dimension::Points(12.0));
    assert_eq!(ext.direction, Some(LayoutDirection::Rtl));
    assert_eq!(ext.padding_inline.start, Some(16.0));
    let tf = transform_from_patch(&merged).unwrap();
    assert_eq!(tf.translate_x, 4.0);
    assert_eq!(tf.translate_y, 8.0);
    assert_eq!(tf.scale_x, 1.1);
    assert_eq!(tf.scale_y, 1.1);
}

#[test]
fn snapshots_apply_patch_propagates_padding_phys_x_for_owned_and_view() {
    let mut patch = RowPatch::new();
    patch
        .set(Layout::PADDING_INLINE_LOGICAL, true)
        .set(Layout::PADDING_LEFT, nativeview_store::Length::points(16.0))
        .set(Layout::PADDING_PHYS_LEFT, 59.0)
        .set(Layout::PADDING_PHYS_RIGHT, 12.0);

    let mut ext_owned = LayoutExt::default();
    apply_patch_to_layout_ext(&patch, &mut ext_owned);
    assert_eq!(ext_owned.padding_inline.start, Some(16.0));
    assert_eq!(ext_owned.padding_phys_x, (59.0, 12.0));
    assert!(!ext_owned.is_default());

    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch view");
    let mut ext_view = LayoutExt::default();
    apply_patch_view_to_layout_ext(view, &mut ext_view);
    assert_eq!(ext_view.padding_inline.start, Some(16.0));
    assert_eq!(ext_view.padding_phys_x, (59.0, 12.0));

    let mut clear = RowPatch::new();
    clear
        .set(Layout::PADDING_PHYS_LEFT, f32::NAN)
        .set(Layout::PADDING_PHYS_RIGHT, -8.0);
    apply_patch_to_layout_ext(&clear, &mut ext_owned);
    assert_eq!(ext_owned.padding_phys_x, (0.0, 0.0));
}

#[test]
fn outline_state_rules_cascade_with_positive_and_negative_offsets() {
    let rules = [
        StyleRule::state(
            InteractionState::FOCUS,
            RowPatch::new()
                .outline(2.0, ColorRgba::rgb(59, 130, 246))
                .outline_offset(-2.0),
        ),
        StyleRule::state(
            InteractionState::FOCUS_VISIBLE,
            RowPatch::new()
                .outline_width(3.0)
                .outline_color(ColorRgba::rgb(37, 99, 235))
                .outline_offset(2.0),
        ),
    ];
    let mut words = Vec::new();
    assert!(StyleRules::new(rules.to_vec()).write_words(&mut words));
    let rv = StyleRules::view(ValidatedWords::try_new(&words).expect("valid style rules"));

    let cascaded = |state: InteractionState| {
        let mut out = RowPatch::new();
        visit_state_style_rules_in_cascade(rv, state, |pv| {
            out.merge_view(pv);
        });
        out
    };

    let mut snap = VisualSnapshot::default();
    let f = cascaded(InteractionState::FOCUS);
    apply_patch_to_visual(&f, &mut snap);
    assert_eq!(snap.outline_width, 2.0);
    assert_eq!(snap.outline_color, ColorRgba::rgb(59, 130, 246));
    assert_eq!(snap.outline_offset, -2.0);

    let mut fv_snap = VisualSnapshot::default();
    let fv = cascaded(InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE);
    apply_patch_to_visual(&fv, &mut fv_snap);
    assert_eq!(fv_snap.outline_width, 3.0);
    assert_eq!(fv_snap.outline_color, ColorRgba::rgb(37, 99, 235));
    assert_eq!(fv_snap.outline_offset, 2.0);
}

#[test]
fn without_box_paint_strips_box_paint_and_preserves_inherited_text() {
    let vis = VisualSnapshot {
        background: ColorRgba::rgb(255, 0, 0),
        text_color: ColorRgba::rgb(12, 34, 56),
        font_size: 20.0,
        opacity: 0.5,
        ..VisualSnapshot::default()
    };

    let stripped = vis.without_box_paint();
    assert_eq!(stripped.background, ColorRgba::TRANSPARENT);
    assert_eq!(stripped.opacity, 1.0);
    assert_eq!(stripped.text_color, ColorRgba::rgb(12, 34, 56));
    assert_eq!(stripped.font_size, 20.0);
}

#[test]
fn patch_view_snapshot_application_allocates_zero_bytes() {
    register_core_tables();
    let patch = RowPatch::new()
        .bg(ColorRgba::rgb(15, 23, 42))
        .opacity(0.85)
        .flex_row()
        .width_px(240.0)
        .padding(16.0)
        .rotate(12.0);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch view");

    let (acc, allocs) = count_allocs(|| {
        let mut sum = 0u64;
        for _ in 0..32 {
            let mut vis = VisualSnapshot::default();
            let mut lay = LayoutSnapshot::default();
            let mut ext = LayoutExt::default();
            apply_patch_view_to_visual(black_box(view), &mut vis);
            apply_patch_view_to_layout(black_box(view), &mut lay);
            apply_patch_view_to_layout_ext(black_box(view), &mut ext);
            let tf = transform_from_patch_view(black_box(view));
            sum = sum.wrapping_add(
                u64::from(vis.background.to_u32())
                    + u64::from(lay.gap.to_bits())
                    + u64::from(ext.aspect_ratio.is_some())
                    + u64::from(tf.is_some()),
            );
        }
        sum
    });
    black_box(acc);
    assert_eq!(allocs, 0, "RowPatchView snapshot application must allocate 0 bytes");
}

#[test]
fn visual_snapshot_applies_corner_radius_mode_from_patch_and_view() {
    let mut snap = VisualSnapshot::default();
    assert_eq!(snap.corner_radius_mode, CornerRadiusMode::Explicit);

    let patch = RowPatch::new().corner_radius_mode(CornerRadiusMode::Concentric);
    apply_patch_to_visual(&patch, &mut snap);
    assert_eq!(snap.corner_radius_mode, CornerRadiusMode::Concentric);

    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch view");
    let mut snap2 = VisualSnapshot::default();
    apply_patch_view_to_visual(view, &mut snap2);
    assert_eq!(snap2.corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(snap2.without_box_paint().corner_radius_mode, CornerRadiusMode::Explicit);
}

#[test]
fn visual_snapshot_applies_border_corner_join_from_patch_and_view() {
    let mut snap = VisualSnapshot::default();
    assert_eq!(snap.border_corner_join, BorderCornerJoin::FlatClip);

    let patch = RowPatch::new().border_follow_curve();
    apply_patch_to_visual(&patch, &mut snap);
    assert_eq!(snap.border_corner_join, BorderCornerJoin::FollowCurve);

    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_words(&words).expect("valid patch view");
    let mut snap2 = VisualSnapshot::default();
    apply_patch_view_to_visual(view, &mut snap2);
    assert_eq!(snap2.border_corner_join, BorderCornerJoin::FollowCurve);
    assert_eq!(snap2.without_box_paint().border_corner_join, BorderCornerJoin::FlatClip);

    let reset = RowPatch::new().border_flat_clip();
    apply_patch_to_visual(&reset, &mut snap2);
    assert_eq!(snap2.border_corner_join, BorderCornerJoin::FlatClip);
}
