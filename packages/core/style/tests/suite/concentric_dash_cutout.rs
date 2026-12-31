//! Unit tests for Wave 1D `nativeview-style` additions: concentric corner radius builders,
//! `border_dash` pattern merging, cutout mask builders, `ConstStyleBuilder` round-trip,
//! `PendingStylePatch` staging, and `clear_diff_from`.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_style::{
    BorderCornerJoin, BoxShape, ConstPackedStyle, ConstStyleBuilder, Corner, CornerRadiusMode,
    DashAlign, DashPattern, EdgeStripeSide, MaskImageKind, PendingStylePatch, SemanticColor,
    StrokeCap, TypedStyle, S_BORDER_CORNER_JOIN, S_BORDER_RADIUS, S_CORNER_RADIUS_MODE,
};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{
    register_core_tables, BoxBorders, MaskImageRes, Responsive, Visual,
};

#[test]
fn concentric_radius_builders_and_last_writer_wins_semantics() {
    let c = TypedStyle::new().rounded_concentric();
    assert_eq!(c.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(c.style().border_radius, 0.0);
    assert!(c.style_mask().contains(S_CORNER_RADIUS_MODE | S_BORDER_RADIUS));

    let c_min = TypedStyle::new().rounded_concentric_min(6.0);
    assert_eq!(c_min.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(c_min.style().border_radius, 6.0);

    // Non-finite / negative floors sanitize to 0.0.
    assert_eq!(TypedStyle::new().rounded_concentric_min(-4.0).style().border_radius, 0.0);
    assert_eq!(TypedStyle::new().rounded_concentric_min(f32::NAN).style().border_radius, 0.0);

    // Explicit radius resets concentric mode to Explicit (last-writer-wins).
    let overridden = c_min.clone().radius(12.0);
    assert_eq!(overridden.style().corner_radius_mode, CornerRadiusMode::Explicit);
    assert_eq!(overridden.style().border_radius, 12.0);

    // Per-side / per-corner radius also resets concentric mode to Explicit.
    assert_eq!(
        c_min.clone().rounded_top(8.0).style().corner_radius_mode,
        CornerRadiusMode::Explicit
    );
    assert_eq!(
        c_min.clone().corner_radius(Corner::TopLeft, 4.0).style().corner_radius_mode,
        CornerRadiusMode::Explicit
    );

    // Merging concentric over explicit and explicit over concentric obeys last-writer-wins.
    let explicit_to_concentric = TypedStyle::new().radius(16.0).merged(&TypedStyle::new().rounded_concentric_min(4.0));
    assert_eq!(explicit_to_concentric.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(explicit_to_concentric.style().border_radius, 4.0);

    let concentric_to_explicit = explicit_to_concentric.merged(&TypedStyle::new().radius(10.0));
    assert_eq!(concentric_to_explicit.style().corner_radius_mode, CornerRadiusMode::Explicit);
    assert_eq!(concentric_to_explicit.style().border_radius, 10.0);
}

#[test]
fn concentric_apply_clear_and_const_packed_round_trip() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let s = TypedStyle::new().rounded_concentric_min(5.0);
        s.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    let v = store.row::<Visual>(node);
    assert_eq!(v.corner_radius_mode(), CornerRadiusMode::Concentric);
    assert_eq!(v.border_radius(), 5.0);

    // Clearing concentric style resets Visual::corner_radius_mode back to Explicit.
    {
        let mut tx = store.tx();
        let prev = TypedStyle::new().rounded_concentric_min(5.0);
        let next = TypedStyle::new().opacity(0.5);
        prev.clear_diff_from(Some(&next), &mut tx, node, None);
        next.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let v = store.row::<Visual>(node);
    assert_eq!(v.corner_radius_mode(), CornerRadiusMode::Explicit);
    assert_eq!(v.border_radius(), 0.0);

    // ConstStyleBuilder -> ConstPackedStyle -> decode_patch_to_typed_style round-trip.
    const B: ConstStyleBuilder = ConstStyleBuilder::new().rounded_concentric_min(8.0);
    const LEN: usize = B.word_len();
    static WORDS: [u32; LEN] = B.write_into::<LEN>();
    static PACKED: ConstPackedStyle = ConstPackedStyle::from_validated(
        &WORDS,
        B.layout_mask(),
        B.style_mask(),
        B.layout_ext_mask(),
        B.extra_mask(),
    );
    let decoded = PACKED.to_typed_style(None);
    assert_eq!(decoded.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(decoded.style().border_radius, 8.0);

    {
        let mut tx = store.tx();
        PACKED.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let v = store.row::<Visual>(node);
    assert_eq!(v.corner_radius_mode(), CornerRadiusMode::Concentric);
    assert_eq!(v.border_radius(), 8.0);
}

#[test]
fn border_dash_and_cutout_mask_builders_apply_and_merge() {
    register_core_tables();
    let pat_a = DashPattern::new(6.0, 4.0).cap(StrokeCap::Round).even();
    assert_eq!(pat_a.align, DashAlign::Even);
    let pat_b = DashPattern::new(10.0, 2.0).cap(StrokeCap::Square);

    let base = TypedStyle::new().border_width(2.0).border_dash(pat_a);
    let overlay_other = TypedStyle::new().border_top_width(4.0);
    let merged_keep = base.clone().merged(&overlay_other);
    assert_eq!(
        merged_keep.extra().and_then(|e| e.box_borders).and_then(|b| b.dash),
        Some(pat_a),
        "merging side width without dash must preserve base dash pattern"
    );

    let merged_override = base.merged(&TypedStyle::new().border_dash(pat_b));
    assert_eq!(
        merged_override.extra().and_then(|e| e.box_borders).and_then(|b| b.dash),
        Some(pat_b),
        "later border_dash must override earlier dash pattern"
    );

    let hole = BoxShape::circle(0.5, 0.5, 0.25);
    let cutout_style = TypedStyle::new()
        .mask_cutout_clipped([hole.clone()])
        .on_hover_with(|p| {
            p.rounded_concentric_min(3.0)
                .border_dash(pat_a)
                .mask_cutout_one(BoxShape::circle(0.5, 0.5, 0.1))
        });

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        cutout_style.apply_to_tx(&mut tx, n);
        merged_override.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    let v = store.row::<Visual>(node);
    let mask_view = store.resource::<MaskImageRes>(v.mask_image()).expect("mask_image");
    assert_eq!(
        mask_view.to_owned().kind,
        MaskImageKind::Cutout { shapes: std::sync::Arc::from([hole]), clip_to_box: true }
    );
    let bb = store.resource::<BoxBorders>(v.box_borders()).expect("box_borders");
    assert_eq!(bb.to_owned().dash, Some(pat_b));

    let rules = store
        .resource::<StyleRules>(store.row::<Responsive>(node).style_rules())
        .expect("hover rule");
    let patch = rules.iter().next().expect("rule 0").patch;
    assert_eq!(patch.get_prop(Visual::CORNER_RADIUS_MODE), Some(CornerRadiusMode::Concentric));
    assert_eq!(patch.get_prop(Visual::BORDER_RADIUS), Some(3.0));
    assert!(patch.get_res_id(Visual::MASK_IMAGE).is_some_and(|r| !r.is_none()));
    assert!(patch.get_res_id(Visual::BOX_BORDERS).is_some_and(|r| !r.is_none()));

    // PendingStylePatch explicit radius resets concentric mode.
    let reset_patch = PendingStylePatch::new().rounded_concentric().radius(14.0);
    assert_eq!(
        reset_patch.patch.get_prop(Visual::CORNER_RADIUS_MODE),
        Some(CornerRadiusMode::Explicit)
    );
    assert_eq!(reset_patch.patch.get_prop(Visual::BORDER_RADIUS), Some(14.0));
}

#[test]
fn border_shape_and_concentric_override_and_merge_cleanly() {
    // `.rounded_concentric().border_shape(...)` resets mode to Explicit on both TypedStyle and PendingStylePatch.
    let ts_shape = TypedStyle::new().rounded_concentric().border_shape(BoxShape::Capsule);
    assert_eq!(ts_shape.style().corner_radius_mode, CornerRadiusMode::Explicit);
    assert!(ts_shape.style_mask().contains(S_CORNER_RADIUS_MODE));
    assert_eq!(ts_shape.extra().and_then(|e| e.border_shape.as_ref()), Some(&BoxShape::Capsule));

    let pp_shape = PendingStylePatch::new().rounded_concentric().border_shape(BoxShape::Capsule);
    assert_eq!(pp_shape.patch.get_prop(Visual::CORNER_RADIUS_MODE), Some(CornerRadiusMode::Explicit));
    assert_eq!(pp_shape.border_shape, Some(BoxShape::Capsule));

    // Chaining `rounded_concentric_min` over `border_shape` drops the stale shape.
    let chained = TypedStyle::new()
        .border_shape(BoxShape::rect(16.0))
        .rounded_concentric_min(8.0);
    assert_eq!(chained.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(chained.style().border_radius, 8.0);
    assert_eq!(chained.extra().and_then(|e| e.border_shape.as_ref()), None);

    // Merging `rounded_concentric_min(8.0)` (both with and without `extra`) over `border_shape(BoxShape::rect(...))`
    // drops inherited `border_shape` instead of copying `8.0` into its rect corners.
    let merged_plain = TypedStyle::new()
        .border_shape(BoxShape::rect(16.0))
        .merged(&TypedStyle::new().rounded_concentric_min(8.0));
    assert_eq!(merged_plain.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(merged_plain.style().border_radius, 8.0);
    assert_eq!(merged_plain.extra().and_then(|e| e.border_shape.as_ref()), None);

    let merged_with_extra = TypedStyle::new()
        .border_shape(BoxShape::rect(16.0))
        .merged(&TypedStyle::new().rounded_concentric_min(8.0).border_dash(DashPattern::new(6.0, 3.0)));
    assert_eq!(merged_with_extra.style().corner_radius_mode, CornerRadiusMode::Concentric);
    assert_eq!(merged_with_extra.style().border_radius, 8.0);
    assert_eq!(merged_with_extra.extra().and_then(|e| e.border_shape.as_ref()), None);
}

#[test]
fn border_corner_join_const_packed_clear_merge_and_patch() {
    register_core_tables();
    let follow = TypedStyle::new().border_follow_curve();
    assert_eq!(follow.style().border_corner_join, BorderCornerJoin::FollowCurve);
    assert!(follow.style_mask().contains(S_BORDER_CORNER_JOIN));

    let flat = follow.clone().border_flat_clip();
    assert_eq!(flat.style().border_corner_join, BorderCornerJoin::FlatClip);

    let merged = TypedStyle::new()
        .border_follow_curve()
        .merged(&TypedStyle::new().border_flat_clip());
    assert_eq!(merged.style().border_corner_join, BorderCornerJoin::FlatClip);

    const B: ConstStyleBuilder = ConstStyleBuilder::new().border_follow_curve();
    const LEN: usize = B.word_len();
    static WORDS: [u32; LEN] = B.write_into::<LEN>();
    static PACKED: ConstPackedStyle = ConstPackedStyle::from_validated(
        &WORDS,
        B.layout_mask(),
        B.style_mask(),
        B.layout_ext_mask(),
        B.extra_mask(),
    );
    let decoded = PACKED.to_typed_style(None);
    assert_eq!(decoded.style().border_corner_join, BorderCornerJoin::FollowCurve);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        PACKED.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(store.row::<Visual>(node).border_corner_join(), BorderCornerJoin::FollowCurve);

    {
        let mut tx = store.tx();
        let next = TypedStyle::new().opacity(0.5);
        follow.clear_diff_from(Some(&next), &mut tx, node, None);
        next.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Visual>(node).border_corner_join(), BorderCornerJoin::FlatClip);

    let patch = PendingStylePatch::new().border_follow_curve();
    assert_eq!(
        patch.patch.get_prop(Visual::BORDER_CORNER_JOIN),
        Some(BorderCornerJoin::FollowCurve)
    );
}

#[test]
fn edge_stripe_builders_order_independence_merge_and_state_rules() {
    register_core_tables();
    let blue = ColorRgba::rgb(37, 99, 235);
    let red = ColorRgba::rgb(220, 38, 38);

    // Order-independent composition: side-then-color and color-then-side produce identical stripe.
    let a = TypedStyle::new()
        .stripe_side_width(EdgeStripeSide::Start, 4.0)
        .stripe_color(blue);
    let b = TypedStyle::new()
        .stripe_color(blue)
        .stripe_side_width(EdgeStripeSide::Start, 4.0);
    let sa = a.extra().and_then(|e| e.box_borders).and_then(|bb| bb.stripe).expect("stripe a");
    let sb = b.extra().and_then(|e| e.box_borders).and_then(|bb| bb.stripe).expect("stripe b");
    assert_eq!(sa, sb);
    assert_eq!(sa.side, EdgeStripeSide::Start);
    assert_eq!(sa.width, 4.0);
    assert_eq!(sa.color, Rgba::from(blue));
    assert_eq!(sa.semantic_role, None);

    // Side without color defaults to SemanticColor::Primary.
    let default_sem = TypedStyle::new()
        .stripe_side_width(EdgeStripeSide::Left, 3.0)
        .extra()
        .and_then(|e| e.box_borders)
        .and_then(|bb| bb.stripe)
        .expect("default stripe");
    assert_eq!(default_sem.semantic_role, Some(SemanticColor::Primary.index() as u8));

    // Merging color-only overlay onto base stripe keeps side/width and replaces color.
    let recolored = a.clone().merged(&TypedStyle::new().stripe_color(red));
    let sr = recolored.extra().and_then(|e| e.box_borders).and_then(|bb| bb.stripe).expect("recolored");
    assert_eq!(sr.side, EdgeStripeSide::Start);
    assert_eq!(sr.width, 4.0);
    assert_eq!(sr.color, Rgba::from(red));

    // Merging stripe_none clears stripe while preserving sibling border sides.
    let with_border = TypedStyle::new()
        .border_top_width(2.0)
        .stripe_start_semantic(4.0, SemanticColor::Primary)
        .merged(&TypedStyle::new().stripe_none());
    let wb = with_border.extra().and_then(|e| e.box_borders).expect("border stays");
    assert!(wb.stripe.is_none());
    assert!(wb.side_width_mask.has_side(0));
    assert_eq!(wb.widths[0], 2.0);

    // State rules: hover color-only inherits base side/width; active stripe-none emits clear sentinel.
    let stateful = TypedStyle::new()
        .border_top_width(2.0)
        .stripe_start_semantic(4.0, SemanticColor::Primary)
        .on_hover_with(|p| p.stripe_color_semantic(SemanticColor::Destructive))
        .on_active_with(|p| p.stripe_none());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        stateful.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    let rules = store
        .resource::<StyleRules>(store.row::<Responsive>(node).style_rules())
        .expect("rules");
    let mut it = rules.iter();
    let hover_rid = it.next().expect("hover").patch.get_res_id(Visual::BOX_BORDERS).expect("hover bb");
    let hover_bb = store.resource::<BoxBorders>(hover_rid).expect("hover bb res").to_owned();
    let hs = hover_bb.stripe.expect("hover stripe");
    assert_eq!(hs.side, EdgeStripeSide::Start);
    assert_eq!(hs.width, 4.0);
    assert_eq!(hs.semantic_role, Some(SemanticColor::Destructive.index() as u8));

    let active_rid = it.next().expect("active").patch.get_res_id(Visual::BOX_BORDERS).expect("active bb");
    let active_bb = store.resource::<BoxBorders>(active_rid).expect("active bb res").to_owned();
    let active_s = active_bb.stripe.expect("clear sentinel");
    assert_eq!(active_s.color.a(), 0);
    assert!(active_s.resolve(false, None).is_none());
}
