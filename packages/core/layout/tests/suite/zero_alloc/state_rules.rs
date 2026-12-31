//! Positive-controlled `CountingAlloc` zero-allocation guards for steady-state `:focus-within`,
//! `group-hover:` dirty expansion, and `Accessibility` `group-open:` layout invalidation on
//! [`LaidOutScene`].

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, RawPointerInput, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaTriState, Display, Interaction, Layout, Responsive,
    Visual,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

fn set<T: nativeview_store::NvTable, V: nativeview_store::ScalarField>(
    prop: nativeview_store::Prop<T, V>,
    value: V,
) -> RowPatch {
    let mut p = RowPatch::new();
    p.set(prop, value);
    p
}

fn mouse_move(
    scene: &mut LaidOutScene<TaffyStoreLayout>,
    store: &NodeStore,
    raw: &mut EventBatchBuf,
    out: &mut EventBatchBuf,
    x: f32,
    y: f32,
) {
    raw.clear();
    out.clear();
    raw.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::new(1, 0),
        timestamp: TimestampUs(7),
        event: InteractionEvent::PointerMove,
        x,
        y,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    let ev = raw.as_validated().get(0).expect("one raw sample");
    let _ = scene.resolve_pointer(store, &ev, out);
}

#[test]
fn laid_out_scene_focus_within_group_hover_and_a11y_group_open_are_zero_alloc() {
    assert_counts_only_this_thread();
    register_core_tables();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (group, child_a, child_b, disclosure) = {
        let mut tx = store.tx();
        let group = tx.create();
        tx.edit::<Layout>(group)
            .width(Length::points(300.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(group).background(Rgba::rgb(20, 20, 20));
        tx.edit::<Interaction>(group).is_group(true);
        tx.edit::<Responsive>(group)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS_WITHIN),
                set(Visual::BACKGROUND, Rgba::rgb(40, 60, 120)),
            )])));

        let child_a = tx.create();
        tx.edit::<Layout>(child_a)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(child_a).background(Rgba::rgb(10, 10, 10));
        tx.edit::<Interaction>(child_a)
            .focusable(true)
            .tab_index(Some(0));
        tx.edit::<Responsive>(child_a)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_HOVER),
                set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38)),
            )])));

        let child_b = tx.create();
        tx.edit::<Layout>(child_b)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(child_b)
            .focusable(true)
            .tab_index(Some(0));

        let disclosure = tx.create();
        tx.edit::<Layout>(disclosure)
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        tx.edit::<Responsive>(disclosure)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::GROUP_OPEN),
                set(Layout::DISPLAY, Display::None),
            )])));

        tx.set_children(group, &[child_a, child_b, disclosure]);
        tx.set_children(NodeId::ROOT, &[group]);
        tx.commit_into(&mut changes);
        (group, child_a, child_b, disclosure)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    let _ = scene.commit_frame(&store, &changes);

    let mut raw = EventBatchBuf::with_capacity(1, 0);
    let mut out = EventBatchBuf::with_capacity(16, 64);

    // Warm all scratch buffers across two full cycles of focus-within, group-hover, and group-open.
    for _ in 0..2 {
        let _ = scene.set_focus_in_store(&store, Some(child_a), FocusModality::Keyboard);
        let _ = scene.set_focus_in_store(&store, Some(child_b), FocusModality::Pointer);
        let _ = scene.set_focus_in_store(&store, None, FocusModality::Pointer);
        mouse_move(&mut scene, &store, &mut raw, &mut out, 250.0, 20.0);
        mouse_move(&mut scene, &store, &mut raw, &mut out, 380.0, 280.0);
        for open in [Some(AriaTriState::True), Some(AriaTriState::False)] {
            {
                let mut tx = store.tx();
                tx.edit::<Accessibility>(group).expanded(open);
                tx.commit_into(&mut changes);
            }
            let _ = scene.commit_frame(&store, &changes);
        }
    }

    // Positive control: prove CountingAlloc intercepts allocations.
    let (probe, probe_allocs) = count_allocs(|| std::hint::black_box(Box::new(0xCAFE_BABEu64)));
    drop(probe);
    assert!(probe_allocs >= 1, "CountingAlloc positive probe must fire");

    // 1. Steady-state `:focus-within` transitions on `LaidOutScene`: 0 heap allocations.
    let (_, focus_allocs) = count_allocs(|| {
        for _ in 0..64 {
            let c1 = scene.set_focus_in_store(&store, Some(child_a), FocusModality::Keyboard);
            assert!(c1.dirty.contains(&group));
            let vis = scene.effective_visual(&store, group);
            assert_eq!(vis.background.r, 40);
            let c2 = scene.set_focus_in_store(&store, None, FocusModality::Pointer);
            assert!(c2.dirty.contains(&group));
        }
    });
    assert_eq!(
        focus_allocs, 0,
        "steady-state :focus-within transitions on LaidOutScene must allocate 0 times, got {focus_allocs}"
    );

    // 2. Steady-state `group-hover:` transitions + dirty expansion on `LaidOutScene`: 0 heap allocations.
    let (_, hover_allocs) = count_allocs(|| {
        for _ in 0..64 {
            // (250, 20) hits `group` (300x120) outside `child_a` (100x40), activating GROUP_HOVER on `child_a`.
            mouse_move(&mut scene, &store, &mut raw, &mut out, 250.0, 20.0);
            assert!(scene.interaction_tracker().last_dirty().contains(&child_a));
            let vis = scene.effective_visual(&store, child_a);
            assert_eq!(vis.background.r, 220);
            mouse_move(&mut scene, &store, &mut raw, &mut out, 380.0, 280.0);
            assert!(scene.interaction_tracker().last_dirty().contains(&child_a));
        }
    });
    assert_eq!(
        hover_allocs, 0,
        "steady-state group-hover transitions on LaidOutScene must allocate 0 times, got {hover_allocs}"
    );

    // 3. Steady-state `Accessibility::expanded` toggling on a `.group` node with `group-open:`
    //    box-patching descendants (`sync_accessibility_state_rules`): 0 heap allocations.
    let (_, a11y_allocs) = count_allocs(|| {
        for _ in 0..32 {
            for open in [Some(AriaTriState::True), Some(AriaTriState::False)] {
                {
                    let mut tx = store.tx();
                    tx.edit::<Accessibility>(group).expanded(open);
                    tx.commit_into(&mut changes);
                }
                let out = scene.commit_frame(&store, &changes);
                assert!(out.layout_ran);
                assert_eq!(
                    scene.is_displayed(&store, disclosure),
                    open != Some(AriaTriState::True)
                );
            }
        }
    });
    assert_eq!(
        a11y_allocs, 0,
        "steady-state group-open Accessibility sync must allocate 0 times, got {a11y_allocs}"
    );
}


/// Warmed `apply_text_overflow` across >= 17 clamped paragraphs with repeated width changes must
/// allocate 0 heap bytes (reusing retained `text_overflow_roots` and `text_overflow_insets`).
#[test]
fn warmed_seventeen_clamped_paragraphs_apply_text_overflow_allocates_zero_bytes() {
    use nativeview_tables::tables::{
        core_realization_order, TextContent, TextOverflow, Typography,
    };

    assert_counts_only_this_thread();
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let mut paras = Vec::with_capacity(20);
    {
        let mut tx = store.tx();
        for _ in 0..20 {
            let p = tx.create();
            tx.edit::<Layout>(p).width(Length::points(120.0));
            tx.edit::<Typography>(p)
                .font_size(16.0)
                .max_lines(core::num::NonZeroU16::new(1))
                .text_overflow(TextOverflow::Ellipsis);
            tx.edit::<TextContent>(p)
                .text("Long clamped paragraph text that always triggers ellipsis truncation");
            paras.push(p);
        }
        tx.set_children(NodeId::ROOT, &paras);
        tx.commit_into(&mut changes);
    }
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 800.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    for w in [112.0f32, 128.0, 116.0] {
        {
            let mut tx = store.tx();
            for &p in &paras {
                tx.edit::<Layout>(p).width(Length::points(w));
            }
            tx.commit_into(&mut changes);
        }
        scene.commit_frame(&store, &changes);
    }
    for i in 0..4u32 {
        let w = 110.0 + (i as f32) * 4.0;
        {
            let mut tx = store.tx();
            for &p in &paras {
                tx.edit::<Layout>(p).width(Length::points(w));
            }
            tx.commit_into(&mut changes);
        }
        let (_, allocs) = count_allocs(|| {
            scene.commit_frame(&store, &changes);
        });
        assert_eq!(allocs, 0, "warmed 20-paragraph clamped relayout frame {i} allocated {allocs} times");
    }
}

/// Steady-state `style_cascade` resolution of `BorderCornerJoin`, flat-clip predicates, and
/// semantic `EdgeStripe` on [`LaidOutScene::effective_resolved_box_borders`] allocates 0 bytes.
#[test]
fn style_cascade_box_borders_and_edge_stripe_zero_alloc() {
    use nativeview_abi::{ColorRgba, SemanticColor};
    use nativeview_layout::visual_snapshot_of;
    use nativeview_store::SEMANTIC_COLOR_COUNT;
    use nativeview_tables::tables::{
        core_realization_order, BorderCornerJoin, BorderStyle, BoxBorders, EdgeStripe,
        EdgeStripeSide,
    };
    use std::hint::black_box;

    assert_counts_only_this_thread();
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());

    let mut colors = [ColorRgba::BLACK; SEMANTIC_COLOR_COUNT];
    colors[SemanticColor::Primary.index()] = ColorRgba::rgb(37, 99, 235);
    colors[SemanticColor::Destructive.index()] = ColorRgba::rgb(220, 38, 38);

    let mut base_bb = BoxBorders::EMPTY;
    base_bb.set_side_width(0, 3.0);
    base_bb.set_side_color(0, Rgba::rgb(10, 20, 30));
    base_bb.set_side_style(0, BorderStyle::Solid);
    base_bb.set_stripe(EdgeStripe::semantic(
        EdgeStripeSide::Start,
        4.0,
        BoxBorders::DEFAULT_STRIPE_COLOR,
        SemanticColor::Primary,
    ));

    let mut hover_bb = BoxBorders::EMPTY;
    hover_bb.set_stripe(EdgeStripe::semantic(
        EdgeStripeSide::Start,
        4.0,
        BoxBorders::DEFAULT_STRIPE_COLOR,
        SemanticColor::Destructive,
    ));

    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.set_root_token_palette(colors);
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(160.0)).height(Length::points(60.0));
        tx.edit::<Visual>(n).box_borders(Some(&base_bb));
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::BORDER_CORNER_JOIN, BorderCornerJoin::FollowCurve);
        tx.with_temp_resources(|scope| {
            let rid = scope.intern(&hover_bb);
            hover_patch.set_res_id(Visual::BOX_BORDERS, rid);
            let rules = StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                hover_patch,
            )]);
            scope.tx().edit::<Responsive>(n).style_rules(Some(&rules));
        });
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    let vis = visual_snapshot_of(&store, node);

    let (acc, allocs) = count_allocs(|| {
        let mut sum = 0u64;
        for _ in 0..64 {
            let r = scene.effective_resolved_box_borders(
                black_box(&store),
                black_box(node),
                black_box(&vis),
            );
            sum = sum.wrapping_add(u64::from(r.has_any_flat_clipped_side()));
            sum = sum.wrapping_add(u64::from(r.has_visible_stripe()));
        }
        sum
    });
    black_box(acc);
    assert_eq!(allocs, 0, "effective_resolved_box_borders must allocate 0 bytes, got {allocs}");
}
