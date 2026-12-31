//! Crate-internal guards of the one style cascade: `stacking_style` agrees with `effective_box`,
//! hit-test plans key on the responsive epoch, and scroll anchoring reads cascaded position.

use nativeview_abi::InteractionEvent;
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Direction, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    Position, Responsive, Scroll, Visual, core_realization_order,
};

use super::super::LaidOutScene;
use crate::TaffyStoreLayout;

fn vp(width: f32) -> Viewport {
    Viewport {
        width,
        height: 600.0,
        scale_factor: 1.0,
    }
}

fn set<T: nativeview_store::NvTable, V: nativeview_store::ScalarField>(
    prop: nativeview_store::Prop<T, V>,
    value: V,
) -> RowPatch {
    let mut p = RowPatch::new();
    p.set(prop, value);
    p
}

fn media(tx: &mut Transaction<'_>, id: NodeId, query: MediaQuery, patch: RowPatch) {
    tx.edit::<Responsive>(id)
        .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(query),
            patch,
        )])));
}

/// A `w x h` box that never shrinks (scroll content keeps its size).
fn sized(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .width(Length::points(w))
        .height(Length::points(h))
        .flex_shrink(0.0);
    id
}

fn scene_with<R>(
    width: f32,
    build: impl FnOnce(&mut Transaction<'_>) -> R,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, R) {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let r = {
        let mut tx = store.tx();
        let r = build(&mut tx);
        tx.commit_into(&mut changes);
        r
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp(width));
    scene.commit_frame(&store, &changes);
    (store, scene, r)
}

fn relayout(store: &NodeStore, scene: &mut LaidOutScene<TaffyStoreLayout>, width: f32) {
    scene.set_viewport(vp(width));
    scene.commit_frame(store, &ChangeSet::default());
}

#[test]
fn stacking_style_box_equals_effective_box_for_every_cascade_input() {
    let (store, mut scene, ids) = scene_with(800.0, |tx| {
        let show_on = sized(tx, 10.0, 10.0);
        let (w, e) = Responsive::pack_media_query(MediaQuery::min_width(2000));
        tx.edit::<Responsive>(show_on).show_on_widths(w).show_on_env(e);
        let closed = sized(tx, 10.0, 10.0);
        tx.edit::<Overlay>(closed)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::empty());
        let contents = sized(tx, 10.0, 10.0);
        tx.edit::<Layout>(contents).display(Display::Contents);
        let media_abs = sized(tx, 10.0, 10.0);
        media(tx, media_abs, MediaQuery::min_width(500), set(Layout::POSITION, Position::Absolute));
        let hover = sized(tx, 10.0, 10.0);
        tx.edit::<Interaction>(hover).listen(InteractionEvent::Press);
        tx.set_resource(
            hover,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                set(Layout::DISPLAY, Display::None),
            )])),
        );
        let c = sized(tx, 300.0, 100.0);
        tx.edit::<Layout>(c).container_type(ContainerType::InlineSize);
        let queried = sized(tx, 10.0, 10.0);
        tx.edit::<Responsive>(queried).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(479)),
                set(Layout::POSITION, Position::Relative),
            ),
            StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(479)),
                set(Layout::DISPLAY, Display::Grid),
            ),
        ])));
        tx.set_children(c, &[queried]);
        tx.set_children(NodeId::ROOT, &[show_on, closed, contents, media_abs, hover, c]);
        vec![show_on, closed, contents, media_abs, hover, c, queried]
    });
    let check = |scene: &LaidOutScene<TaffyStoreLayout>| {
        let cascade = scene.style_cascade();
        for &id in &ids {
            let eb = cascade.effective_box(&store, id);
            let st = cascade.stacking_style(&store, id);
            assert_eq!((st.display, st.position), (eb.display, eb.position), "{id:?}");
        }
    };
    check(&scene);
    scene.hover_for_test(&store, Some(ids[4]), false);
    check(&scene);
    let cascade = scene.style_cascade();
    assert_eq!(cascade.stacking_style(&store, ids[0]).display, Display::None, "show_on");
    assert_eq!(cascade.stacking_style(&store, ids[1]).display, Display::None, "closed");
    assert_eq!(cascade.stacking_style(&store, ids[2]).display, Display::Contents);
    assert_eq!(cascade.stacking_style(&store, ids[3]).position, Position::Absolute);
    assert_eq!(cascade.stacking_style(&store, ids[4]).display, Display::None, ":hover");
    let q = cascade.stacking_style(&store, ids[6]);
    assert_eq!((q.display, q.position), (Display::Grid, Position::Relative), "@container");
}

#[test]
fn hit_test_plan_key_changes_only_with_responsive_resolution() {
    let (store, mut scene, _) = scene_with(800.0, |tx| {
        let a = sized(tx, 50.0, 50.0);
        media(tx, a, MediaQuery::min_width(500), set(Layout::POSITION, Position::Relative));
        tx.set_children(NodeId::ROOT, &[a]);
    });
    let key = scene.stacking_cache_key(&store);
    relayout(&store, &mut scene, 700.0);
    assert_eq!(scene.stacking_cache_key(&store), key, "no breakpoint crossed: plan kept");
    relayout(&store, &mut scene, 400.0);
    assert_ne!(scene.stacking_cache_key(&store), key, "breakpoint crossed: plan rebuilt");

    // Only a committed container env changes (no `@media` rules at all).
    let (store, mut scene, _) = scene_with(1000.0, |tx| {
        let c = tx.create();
        tx.edit::<Layout>(c)
            .width(Length::percent(50.0))
            .container_type(ContainerType::InlineSize);
        let queried = sized(tx, 10.0, 10.0);
        tx.edit::<Responsive>(queried).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(400)),
                set(Layout::POSITION, Position::Relative),
            ),
        ])));
        tx.set_children(c, &[queried]);
        tx.set_children(NodeId::ROOT, &[c]);
    });
    let key = scene.stacking_cache_key(&store);
    relayout(&store, &mut scene, 600.0);
    assert_ne!(scene.stacking_cache_key(&store), key, "container env changed: plan rebuilt");
}

#[test]
fn scroll_anchor_skips_a_box_a_media_rule_takes_out_of_flow() {
    let (store, mut scene, (scroller, positioned, in_flow)) = scene_with(800.0, |tx| {
        let scroller = sized(tx, 100.0, 100.0);
        tx.edit::<Layout>(scroller).flex_direction(nativeview_tables::tables::FlexDirection::Column);
        tx.edit::<Scroll>(scroller);
        let spacer = sized(tx, 100.0, 60.0);
        let positioned = sized(tx, 100.0, 40.0);
        // Out of flow it sits at `top: 80` (inside the scrolled viewport); in flow `top` is inert.
        tx.edit::<Layout>(positioned).inset_top(Length::points(80.0));
        media(tx, positioned, MediaQuery::min_width(500), set(Layout::POSITION, Position::Absolute));
        let in_flow = sized(tx, 100.0, 40.0);
        let tail = sized(tx, 100.0, 400.0);
        tx.set_children(scroller, &[spacer, positioned, in_flow, tail]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        (scroller, positioned, in_flow)
    });
    // Viewport 70..170: the spacer (0..60) is above it; `positioned` sits at its static
    // position over `in_flow` (60..100) but is out of flow, so `in_flow` anchors.
    scene.set_scroll_offset_raw(scroller, 0.0, 70.0);
    scene.capture_scroll_anchors(&store);
    let anchors: Vec<NodeId> = scene.scroll.captured_anchors.iter().map(|c| c.anchor).collect();
    assert!(!anchors.contains(&positioned), "out-of-flow box anchored: {anchors:?}");
    assert_eq!(anchors, vec![in_flow]);
}

#[test]
fn paragraph_content_insets_honors_rtl_logical_and_physical_extra_padding() {
    let (store, mut scene, (direct_rtl, inherited_rtl, with_phys, ltr_ctrl, hover_logical)) =
        scene_with(400.0, |tx| {
            // 1. Direct RTL node with logical inline-start=20, inline-end=4, border=2.
            let direct_rtl = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(direct_rtl)
                .direction(Direction::Rtl)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0))
                .padding_top(Length::points(6.0))
                .padding_bottom(Length::points(8.0));
            tx.edit::<Visual>(direct_rtl).border_width(2.0);

            // 2. Inherited RTL from ancestor + logical inline padding.
            let rtl_ancestor = sized(tx, 200.0, 120.0);
            tx.edit::<Layout>(rtl_ancestor).direction(Direction::Rtl);
            let inherited_rtl = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(inherited_rtl)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0));
            tx.edit::<Visual>(inherited_rtl).border_width(2.0);

            // 3. Inherited RTL + asymmetric logical padding + asymmetric physical extra insets.
            let with_phys = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(with_phys)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0))
                .padding_phys_left(11.0)
                .padding_phys_right(7.0);
            tx.edit::<Visual>(with_phys).border_width(2.0);

            // 4. LTR control: logical inline-start stays on physical left.
            let ltr_ctrl = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(ltr_ctrl)
                .direction(Direction::Ltr)
                .padding_inline_logical(true)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0));
            tx.edit::<Visual>(ltr_ctrl).border_width(2.0);

            // 5. State rule toggling `PADDING_INLINE_LOGICAL` + `PADDING_PHYS_LEFT` on hover in RTL.
            let hover_logical = sized(tx, 160.0, 40.0);
            tx.edit::<Layout>(hover_logical)
                .direction(Direction::Rtl)
                .padding_left(Length::points(20.0))
                .padding_right(Length::points(4.0));
            tx.edit::<Visual>(hover_logical).border_width(1.0);
            tx.edit::<Interaction>(hover_logical).listen(InteractionEvent::Press);
            let mut patch = RowPatch::new();
            patch
                .set(Layout::PADDING_INLINE_LOGICAL, true)
                .set(Layout::PADDING_PHYS_LEFT, 5.0);
            tx.set_resource(
                hover_logical,
                Responsive::STYLE_RULES,
                Some(&StyleRules::new(vec![StyleRule::new(
                    RulePredicate::state(InteractionState::HOVER),
                    patch,
                )])),
            );

            tx.set_children(rtl_ancestor, &[inherited_rtl, with_phys]);
            tx.set_children(
                NodeId::ROOT,
                &[direct_rtl, rtl_ancestor, ltr_ctrl, hover_logical],
            );
            (direct_rtl, inherited_rtl, with_phys, ltr_ctrl, hover_logical)
        });

    // Enable Taffy box_edges capture and re-layout so we verify exact Taffy parity.
    scene.layout_engine_mut().set_capture_box_edges(true);
    relayout(&store, &mut scene, 400.0);

    let assert_matches_taffy = |scene: &LaidOutScene<TaffyStoreLayout>, id: NodeId, expected: (f32, f32, f32, f32)| {
        let insets = scene.paragraph_content_insets(&store, id, 160.0);
        assert_eq!(insets, expected, "paragraph_content_insets mismatch for {id:?}");
        let edges = scene.layout_engine().box_edges_of(id).expect("taffy box_edges");
        assert_eq!(
            (
                edges.padding[3] + edges.border[3],
                edges.padding[0] + edges.border[0],
                edges.padding[1] + edges.border[1],
                edges.padding[2] + edges.border[2],
            ),
            expected,
            "Taffy box_edges mismatch for {id:?}",
        );
    };

    assert_matches_taffy(&scene, direct_rtl, (6.0, 8.0, 22.0, 10.0));
    assert_matches_taffy(&scene, inherited_rtl, (6.0, 2.0, 22.0, 2.0));
    assert_matches_taffy(&scene, with_phys, (17.0, 2.0, 29.0, 2.0));
    assert_matches_taffy(&scene, ltr_ctrl, (22.0, 2.0, 6.0, 2.0));

    // Before hover: physical padding (not logical) -> left=20+1, right=4+1.
    assert_eq!(
        scene.paragraph_content_insets(&store, hover_logical, 160.0),
        (21.0, 1.0, 5.0, 1.0)
    );
    // On hover: logical swapped in RTL -> left=4+5(phys)+1=10, right=20+1=21.
    scene.hover_for_test(&store, Some(hover_logical), false);
    assert_eq!(
        scene.paragraph_content_insets(&store, hover_logical, 160.0),
        (10.0, 1.0, 21.0, 1.0)
    );
}

#[test]
fn focus_within_semantic_states_and_nested_group_cascade() {
    use nativeview_store::Rgba;
    use nativeview_tables::interaction::FocusModality;
    use nativeview_tables::tables::{Accessibility, AriaTriState};

    let base_bg = Rgba::rgb(10, 10, 10);
    let grp_hover_bg = Rgba::rgb(20, 40, 80);
    let grp_open_bg = Rgba::rgb(30, 80, 40);
    let focus_within_bg = Rgba::rgb(80, 60, 20);
    let open_bg = Rgba::rgb(120, 40, 160);
    let checked_bg = Rgba::rgb(16, 185, 129);
    let self_hover_bg = Rgba::rgb(240, 50, 50);

    let (mut store, mut scene, (outer_grp, inner_grp, child_a, child_b, toggle_btn)) =
        scene_with(400.0, |tx| {
            let outer_grp = sized(tx, 300.0, 200.0);
            tx.edit::<Interaction>(outer_grp).is_group(true);
            tx.edit::<Responsive>(outer_grp)
                .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                    RulePredicate::state(InteractionState::FOCUS_WITHIN),
                    set(Visual::BACKGROUND, focus_within_bg),
                )])));
            tx.edit::<Visual>(outer_grp).background(base_bg);

            // Direct descendant of outer_grp with `group-hover:` and `group-open:` and self `:hover`.
            let child_a = sized(tx, 100.0, 40.0);
            tx.edit::<Visual>(child_a).background(base_bg);
            tx.edit::<Interaction>(child_a).focusable(true);
            tx.edit::<Responsive>(child_a)
                .style_rules(Some(&StyleRules::new(vec![
                    StyleRule::new(
                        RulePredicate::state(InteractionState::GROUP_OPEN),
                        set(Visual::BACKGROUND, grp_open_bg),
                    ),
                    StyleRule::new(
                        RulePredicate::state(InteractionState::GROUP_HOVER),
                        set(Visual::BACKGROUND, grp_hover_bg),
                    ),
                    StyleRule::new(
                        RulePredicate::state(InteractionState::HOVER),
                        set(Visual::BACKGROUND, self_hover_bg),
                    ),
                ])));

            // Nested inner `.group` isolates its own descendant `child_b` from `outer_grp`'s open state.
            let inner_grp = sized(tx, 100.0, 60.0);
            tx.edit::<Interaction>(inner_grp).is_group(true);
            let child_b = sized(tx, 80.0, 30.0);
            tx.edit::<Visual>(child_b).background(base_bg);
            tx.edit::<Responsive>(child_b).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::state(InteractionState::GROUP_OPEN),
                    set(Visual::BACKGROUND, grp_open_bg),
                ),
            ])));

            // Semantic UI states (`OPEN`, `CHECKED`, `SELECTED`, `INVALID`, `READ_ONLY`).
            let toggle_btn = sized(tx, 100.0, 40.0);
            tx.edit::<Visual>(toggle_btn).background(base_bg);
            tx.edit::<Responsive>(toggle_btn).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::state(InteractionState::CHECKED),
                    set(Visual::BACKGROUND, checked_bg),
                ),
                StyleRule::new(
                    RulePredicate::state(InteractionState::OPEN),
                    set(Visual::BACKGROUND, open_bg),
                ),
            ])));

            tx.set_children(inner_grp, &[child_b]);
            tx.set_children(outer_grp, &[child_a, inner_grp]);
            tx.set_children(NodeId::ROOT, &[outer_grp, toggle_btn]);
            (outer_grp, inner_grp, child_a, child_b, toggle_btn)
        });

    let bg_of = |s: &LaidOutScene<TaffyStoreLayout>, st: &NodeStore, id: NodeId| {
        s.style_cascade()
            .patched(st, id, Visual::BACKGROUND)
            .unwrap_or_else(|| st.row::<Visual>(id).background())
    };

    // Baseline: nothing active.
    assert_eq!(bg_of(&scene, &store, outer_grp), base_bg);
    assert_eq!(bg_of(&scene, &store, child_a), base_bg);
    assert_eq!(bg_of(&scene, &store, child_b), base_bg);
    assert_eq!(bg_of(&scene, &store, toggle_btn), base_bg);

    // 1. Focus inside `child_a` activates `:focus-within` on `outer_grp` (and reports it dirty).
    {
        let change = scene.set_focus_in_store(&store, Some(child_a), FocusModality::Keyboard);
        assert!(change.dirty.contains(&outer_grp), "outer_grp must be dirty for :focus-within");
    }
    assert!(scene.interaction_state(outer_grp).contains(InteractionState::FOCUS_WITHIN));
    assert_eq!(bg_of(&scene, &store, outer_grp), focus_within_bg);

    // 2. Blur clears `:focus-within` on `outer_grp`.
    let _ = scene.set_focus_in_store(&store, None, FocusModality::Pointer);
    assert!(!scene.interaction_state(outer_grp).contains(InteractionState::FOCUS_WITHIN));
    assert_eq!(bg_of(&scene, &store, outer_grp), base_bg);

    // 3. Hovering `outer_grp` (not `child_a`) activates `GROUP_HOVER` on `child_a`, and
    //    `expand_dirty_group_descendants` adds `child_a` to dirty.
    scene.hover_for_test(&store, Some(outer_grp), false);
    assert!(
        scene.interaction_tracker().last_dirty().contains(&child_a),
        "group-hover descendant must be marked dirty when group enters hover"
    );
    assert_eq!(bg_of(&scene, &store, child_a), grp_hover_bg);

    // 4. Hovering `child_a` directly: self `:hover` outranks `group-hover:`.
    scene.hover_for_test(&store, Some(child_a), false);
    assert_eq!(bg_of(&scene, &store, child_a), self_hover_bg);
    scene.hover_for_test(&store, None, false);

    // 5. Setting `aria-expanded="true"` on `outer_grp` activates `GROUP_OPEN` on `child_a`,
    //    but NOT on `child_b` (shielded by nested `inner_grp` which is not open).
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(outer_grp)
            .expanded(Some(AriaTriState::True));
        tx.edit::<Accessibility>(toggle_btn)
            .checked(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    let _ = scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, child_a), grp_open_bg);
    assert_eq!(bg_of(&scene, &store, child_b), base_bg, "nested .group must scope group-open");
    assert_eq!(bg_of(&scene, &store, toggle_btn), checked_bg);

    // 6. Opening `toggle_btn` as well: `OPEN` outranks `CHECKED`.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(toggle_btn)
            .expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    let _ = scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, toggle_btn), open_bg);

    // 7. Opening `inner_grp` now activates `GROUP_OPEN` on `child_b`.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(inner_grp)
            .expanded(Some(AriaTriState::True));
        tx.commit_into(&mut changes);
    }
    let _ = scene.commit_frame(&store, &changes);
    assert_eq!(bg_of(&scene, &store, child_b), grp_open_bg);
}

#[test]
fn nested_group_child_targeting_outer_group_and_is_group_toggle_invalidate_cleanly() {
    use nativeview_store::Rgba;
    use nativeview_tables::interaction::FocusModality;
    use nativeview_tables::tables::{Accessibility, AriaTriState};

    let base_bg = Rgba::rgb(10, 10, 10);
    let outer_hover_bg = Rgba::rgb(220, 38, 38);
    let inner_hover_bg = Rgba::rgb(37, 99, 235);

    let (mut store, mut scene, (outer_grp, inner_grp, leaf, toggle_host, toggle_child, focus_box, branch, btn)) =
        scene_with(400.0, |tx| {
            // `<div class="group"><div class="group group-hover:bg-red"><div class="group-hover:bg-blue">`
            let outer_grp = sized(tx, 300.0, 120.0);
            tx.edit::<Interaction>(outer_grp).is_group(true);
            let inner_grp = sized(tx, 160.0, 60.0);
            tx.edit::<Visual>(inner_grp).background(base_bg);
            tx.edit::<Interaction>(inner_grp).is_group(true);
            tx.edit::<Responsive>(inner_grp)
                .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                    RulePredicate::state(InteractionState::GROUP_HOVER),
                    set(Visual::BACKGROUND, outer_hover_bg),
                )])));
            let leaf = sized(tx, 80.0, 30.0);
            tx.edit::<Visual>(leaf).background(base_bg);
            tx.edit::<Responsive>(leaf).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::state(InteractionState::GROUP_HOVER),
                    set(Visual::BACKGROUND, inner_hover_bg),
                ),
            ])));
            tx.set_children(inner_grp, &[leaf]);
            tx.set_children(outer_grp, &[inner_grp]);

            // Toggling `is_group` on an already-expanded host must flip `group-open: display:none` layout.
            let toggle_host = sized(tx, 200.0, 80.0);
            tx.edit::<Accessibility>(toggle_host)
                .expanded(Some(AriaTriState::True));
            let toggle_child = sized(tx, 100.0, 40.0);
            tx.edit::<Responsive>(toggle_child)
                .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                    RulePredicate::state(InteractionState::GROUP_OPEN),
                    set(Layout::DISPLAY, Display::None),
                )])));
            tx.set_children(toggle_host, &[toggle_child]);

            // Detaching a focused subtree must clear `:focus-within` and update ancestor layout.
            let focus_box = sized(tx, 200.0, 80.0);
            tx.edit::<Visual>(focus_box).background(base_bg);
            tx.edit::<Responsive>(focus_box)
                .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                    RulePredicate::state(InteractionState::FOCUS_WITHIN),
                    set(Visual::BACKGROUND, outer_hover_bg),
                )])));
            let branch = sized(tx, 100.0, 40.0);
            let btn = sized(tx, 60.0, 30.0);
            tx.edit::<Interaction>(btn).focusable(true).tab_index(Some(0));
            tx.set_children(branch, &[btn]);
            tx.set_children(focus_box, &[branch]);

            tx.set_children(NodeId::ROOT, &[outer_grp, toggle_host, focus_box]);
            (outer_grp, inner_grp, leaf, toggle_host, toggle_child, focus_box, branch, btn)
        });

    let bg_of = |s: &LaidOutScene<TaffyStoreLayout>, st: &NodeStore, id: NodeId| {
        s.style_cascade()
            .patched(st, id, Visual::BACKGROUND)
            .unwrap_or_else(|| st.row::<Visual>(id).background())
    };

    // 1. Hovering outer_grp marks inner_grp dirty (since inner_grp's group-hover targets outer_grp),
    //    applies outer_hover_bg to inner_grp, and does NOT leak to leaf (shielded by inner_grp).
    scene.hover_for_test(&store, Some(outer_grp), false);
    assert!(
        scene.interaction_tracker().last_dirty().contains(&inner_grp),
        "inner .group with group-hover: must be marked dirty when outer .group hovers"
    );
    assert!(
        !scene.interaction_tracker().last_dirty().contains(&leaf),
        "leaf inside inner .group must not be dirtied by outer .group"
    );
    assert_eq!(bg_of(&scene, &store, inner_grp), outer_hover_bg);
    assert_eq!(bg_of(&scene, &store, leaf), base_bg);
    scene.hover_for_test(&store, None, false);

    // 2. Toggling `is_group` false -> true on toggle_host hides toggle_child and bumps interaction_epoch.
    assert!(scene.is_displayed(&store, toggle_child));
    let epoch_before = scene.interaction_epoch();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(toggle_host).is_group(true);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran, "toggling is_group on open host must re-run layout");
    assert_ne!(scene.interaction_epoch(), epoch_before);
    assert!(!scene.is_displayed(&store, toggle_child));

    // Toggling `is_group` back true -> false restores toggle_child layout.
    {
        let mut tx = store.tx();
        tx.edit::<Interaction>(toggle_host).is_group(false);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(out.layout_ran, "clearing is_group on open host must re-run layout");
    assert!(scene.is_displayed(&store, toggle_child));

    // 3. Focusing btn activates :focus-within on focus_box; detaching branch clears it immediately.
    let _ = scene.set_focus_in_store(&store, Some(btn), FocusModality::Keyboard);
    assert_eq!(bg_of(&scene, &store, focus_box), outer_hover_bg);
    {
        let mut tx = store.tx();
        tx.detach_child(branch);
        tx.commit_into(&mut changes);
    }
    let _ = scene.commit_frame(&store, &changes);
    assert!(!scene.interaction_state(focus_box).contains(InteractionState::FOCUS_WITHIN));
    assert_eq!(bg_of(&scene, &store, focus_box), base_bg);
}

#[test]
fn effective_resolved_box_borders_cascades_corner_join_edge_stripe_rtl_and_palette() {
    use nativeview_abi::{ColorRgba, SemanticColor};
    use nativeview_store::{Rgba, SEMANTIC_COLOR_COUNT};
    use nativeview_tables::tables::{
        BorderCornerJoin, BorderStyle, BoxBorders, EdgeStripe, EdgeStripeSide,
    };

    let mut light_colors = [ColorRgba::BLACK; SEMANTIC_COLOR_COUNT];
    light_colors[SemanticColor::Primary.index()] = ColorRgba::rgb(37, 99, 235);
    light_colors[SemanticColor::Destructive.index()] = ColorRgba::rgb(220, 38, 38);

    let mut dark_colors = light_colors;
    dark_colors[SemanticColor::Primary.index()] = ColorRgba::rgb(96, 165, 250);

    let (mut store, mut scene, (ltr_node, rtl_node)) = scene_with(400.0, |tx| {
        tx.set_root_token_palette(light_colors);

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

        let mut clear_bb = BoxBorders::EMPTY;
        clear_bb.set_stripe(EdgeStripe::new(
            EdgeStripeSide::Top,
            0.01,
            Rgba::TRANSPARENT,
        ));

        let ltr_node = sized(tx, 160.0, 60.0);
        tx.edit::<Visual>(ltr_node).box_borders(Some(&base_bb));
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::BORDER_CORNER_JOIN, BorderCornerJoin::FollowCurve);
        tx.with_temp_resources(|scope| {
            let hover_rid = scope.intern(&hover_bb);
            hover_patch.set_res_id(Visual::BOX_BORDERS, hover_rid);
            let mut active_patch = RowPatch::new();
            let clear_rid = scope.intern(&clear_bb);
            active_patch.set_res_id(Visual::BOX_BORDERS, clear_rid);
            let rules = StyleRules::new(vec![
                StyleRule::new(RulePredicate::state(InteractionState::HOVER), hover_patch),
                StyleRule::new(RulePredicate::state(InteractionState::ACTIVE), active_patch),
            ]);
            scope.tx().edit::<Responsive>(ltr_node).style_rules(Some(&rules));
        });

        let rtl_node = sized(tx, 160.0, 60.0);
        tx.edit::<Layout>(rtl_node).direction(Direction::Rtl);
        tx.edit::<Visual>(rtl_node).box_borders(Some(&base_bb));

        tx.set_children(NodeId::ROOT, &[ltr_node, rtl_node]);
        (ltr_node, rtl_node)
    });

    // Base LTR: isolated solid top border is flat-clipped; Start stripe resolves to physical Left (3).
    let vis_ltr = super::super::visual_snapshot_of(&store, ltr_node);
    let res_ltr = scene
        .style_cascade()
        .effective_resolved_box_borders(&store, ltr_node, &vis_ltr);
    assert!(!res_ltr.follow_curve);
    assert!(res_ltr.is_flat_clipped_side(0));
    assert!(res_ltr.has_any_flat_clipped_side());
    let s_ltr = res_ltr.stripe.expect("LTR base stripe");
    assert_eq!(s_ltr.side, 3, "Start in LTR must resolve to Left (3)");
    assert_eq!(s_ltr.width, 4.0);
    assert_eq!(s_ltr.color, Rgba::rgb(37, 99, 235));

    // Base RTL: Start stripe resolves to physical Right (1).
    let vis_rtl = super::super::visual_snapshot_of(&store, rtl_node);
    let res_rtl = scene
        .style_cascade()
        .effective_resolved_box_borders(&store, rtl_node, &vis_rtl);
    let s_rtl = res_rtl.stripe.expect("RTL base stripe");
    assert_eq!(s_rtl.side, 1, "Start in RTL must resolve to Right (1)");
    assert_eq!(s_rtl.color, Rgba::rgb(37, 99, 235));

    // Palette flip updates semantic stripe color live.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(dark_colors);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let res_dark = scene
        .style_cascade()
        .effective_resolved_box_borders(&store, ltr_node, &vis_ltr);
    assert_eq!(res_dark.stripe.expect("dark stripe").color, Rgba::rgb(96, 165, 250));

    // Hover activates `border-follow-curve` AND `stripe-destructive` while preserving top border.
    scene.hover_for_test(&store, Some(ltr_node), false);
    let res_hover = scene
        .style_cascade()
        .effective_resolved_box_borders(&store, ltr_node, &vis_ltr);
    assert!(res_hover.follow_curve);
    assert!(!res_hover.is_flat_clipped_side(0));
    assert_eq!(res_hover.sides[0].width, 3.0);
    assert_eq!(res_hover.stripe.expect("hover stripe").color, Rgba::rgb(220, 38, 38));

    // Active applies `stripe-none` sentinel: clears stripe while preserving top border!
    scene.hover_for_test(&store, Some(ltr_node), true);
    let res_active = scene
        .style_cascade()
        .effective_resolved_box_borders(&store, ltr_node, &vis_ltr);
    assert!(res_active.stripe.is_none(), "active stripe-none sentinel must clear stripe");
    assert_eq!(res_active.sides[0].width, 3.0, "active stripe-none must preserve top border");
}
