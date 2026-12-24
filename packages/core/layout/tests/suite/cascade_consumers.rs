//! Every scene consumer reads the one style cascade ([INV:single-style-cascade]): nodes that only
//! an `@media` / `@container` / state rule hides, shows or takes out of flow are treated the
//! same by layout scopes, focus traversal, cursor and interaction targeting, scroll extents,
//! hit-testing, and dry-run measurement.

use std::cell::Cell;

use nativeview_abi::InteractionEvent;
use nativeview_engine::{FocusAnchor, FocusRecoveryResult, Viewport, first_focusable_in_subtree};
use nativeview_layout::{
    LaidOutScene, ResponsivePatches, SceneStackingStyleSource, ScrollAxis, SizeConstraints,
    StackingPlan, StyleCascade, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, RowPatchView, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState};
use nativeview_tables::media::{ConditionalTier, MediaEnv, MediaQuery};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Display, FlexDirection, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Position,
    Responsive, Scroll, ScrollAxes, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStrictness, Visual,
    core_realization_order,
};

fn vp(width: f32) -> Viewport {
    Viewport {
        width,
        height: 600.0,
        scale_factor: 1.0,
    }
}

fn with<T: nativeview_store::NvTable, V: nativeview_store::ScalarField>(
    prop: nativeview_store::Prop<T, V>,
    value: V,
) -> RowPatch {
    let mut p = RowPatch::new();
    p.set(prop, value);
    p
}

fn hide() -> RowPatch {
    with(Layout::DISPLAY, Display::None)
}

fn media(tx: &mut Transaction<'_>, id: NodeId, query: MediaQuery, p: RowPatch) {
    tx.edit::<Responsive>(id)
        .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(query),
            p,
        )])));
}

fn container_rule(tx: &mut Transaction<'_>, id: NodeId, query: ContainerQuery, p: RowPatch) {
    tx.edit::<Responsive>(id)
        .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::container(query),
            p,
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

fn button(tx: &mut Transaction<'_>) -> NodeId {
    let id = sized(tx, 40.0, 20.0);
    tx.edit::<Interaction>(id)
        .focusable(true)
        .cursor(CursorKind::Pointer)
        .listen(InteractionEvent::Press);
    id
}

/// A store + laid-out scene at `width`.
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

/// `root > [media_hidden, container(300, inline-size) > [container_hidden, visible]]`, the
/// hidden buttons hidden only by their rules (base rows are displayed).
fn hidden_by_rules(tx: &mut Transaction<'_>) -> (NodeId, NodeId, NodeId) {
    let media_hidden = button(tx);
    media(tx, media_hidden, MediaQuery::min_width(500), hide());
    let c = sized(tx, 300.0, 200.0);
    tx.edit::<Layout>(c).container_type(ContainerType::InlineSize);
    let container_hidden = button(tx);
    container_rule(tx, container_hidden, ContainerQuery::max_width(479), hide());
    let visible = button(tx);
    tx.set_children(c, &[container_hidden, visible]);
    tx.set_children(NodeId::ROOT, &[media_hidden, c]);
    (media_hidden, container_hidden, visible)
}

#[test]
fn hovered_state_rule_out_of_flow_box_queries_its_flat_tree_container() {
    // container(300) > wrapper(280) > leaf; `:hover { position: absolute }` puts the leaf under
    // the root's containing block, yet its `@container` rule still reads the 300px container.
    let (store, mut scene, leaf) = scene_with(800.0, |tx| {
        let c = sized(tx, 300.0, 100.0);
        tx.edit::<Layout>(c).container_type(ContainerType::InlineSize);
        let wrapper = sized(tx, 280.0, 50.0);
        let leaf = sized(tx, 10.0, 10.0);
        tx.edit::<Interaction>(leaf).listen(InteractionEvent::Press);
        tx.edit::<Responsive>(leaf).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(479)),
                RowPatch::new().width_px(77.0),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                with(Layout::POSITION, Position::Absolute),
            ),
        ])));
        tx.set_children(wrapper, &[leaf]);
        tx.set_children(c, &[wrapper]);
        tx.set_children(NodeId::ROOT, &[c]);
        leaf
    });
    assert_eq!(scene.layout_of(leaf).expect("leaf").width, 77.0, "in flow");
    let r = scene.visual_rect_of(&store, leaf).expect("leaf box");
    let (x, y) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let change = scene.resolve_mouse(&store, InteractionEvent::PointerMove, x, y, &mut nativeview_abi::EventBatchBuf::new());
    assert!(change.relayout, "a `position` state patch reflows");
    assert_eq!(
        scene.layout_of(leaf).expect("leaf").width,
        77.0,
        "hovered (absolute) the leaf keeps its container's scope"
    );
}

#[test]
fn focus_traversal_skips_controls_hidden_only_by_media_or_container_rules() {
    let (store, scene, (media_hidden, container_hidden, visible)) =
        scene_with(800.0, hidden_by_rules);
    let cascade = scene.style_cascade();
    let mut scratch = Vec::new();
    assert_eq!(
        first_focusable_in_subtree(&store, &cascade, NodeId::ROOT, &mut scratch),
        Some(visible)
    );
    for hidden in [media_hidden, container_hidden] {
        assert!(!nativeview_engine::is_focusable_node(&store, &cascade, hidden));
    }
}

#[test]
fn modal_initial_focus_skips_a_control_hidden_only_by_a_media_rule() {
    let (store, scene, (hidden, visible)) = scene_with(800.0, |tx| {
        let modal = sized(tx, 300.0, 200.0);
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let hidden = button(tx);
        media(tx, hidden, MediaQuery::min_width(500), hide());
        let visible = button(tx);
        tx.set_children(modal, &[hidden, visible]);
        tx.set_children(NodeId::ROOT, &[modal]);
        (hidden, visible)
    });
    let mut anchor = FocusAnchor::default();
    let outcome = nativeview_engine::resolve_focus_recovery(
        &store,
        &scene.style_cascade(),
        &mut anchor,
        FocusModality::Keyboard,
        None,
        None,
        &mut Vec::new(),
    );
    let FocusRecoveryResult::Moved { next, .. } = outcome else {
        panic!("opening the modal moves focus: {outcome:?}");
    };
    assert_ne!(next, hidden);
    assert_eq!(next, visible);
}

#[test]
fn cursor_and_interaction_targets_skip_nodes_hidden_only_by_rules() {
    let (store, scene, (media_hidden, container_hidden, visible)) =
        scene_with(800.0, hidden_by_rules);
    for hidden in [media_hidden, container_hidden] {
        assert!(!scene.is_interaction_target(&store, hidden));
        assert_eq!(scene.effective_cursor(&store, hidden), CursorKind::Auto);
    }
    assert!(scene.is_interaction_target(&store, visible));
    assert_eq!(scene.effective_cursor(&store, visible), CursorKind::Pointer);
}

#[test]
fn scroll_extents_follow_rule_driven_display() {
    // A child only an `@media` rule displays extends the scroll range; one only a rule hides
    // (base row displayed) does not.
    let (store, mut scene, scroller) = scene_with(800.0, |tx| {
        let scroller = sized(tx, 100.0, 100.0);
        tx.edit::<Layout>(scroller).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroller);
        let small = sized(tx, 50.0, 50.0);
        let shown_by_rule = sized(tx, 100.0, 400.0);
        tx.edit::<Layout>(shown_by_rule).display(Display::None);
        media(
            tx,
            shown_by_rule,
            MediaQuery::min_width(500),
            with(Layout::DISPLAY, Display::Flex),
        );
        let hidden_by_rule = sized(tx, 100.0, 900.0);
        media(tx, hidden_by_rule, MediaQuery::max_width(499), hide());
        tx.set_children(scroller, &[small, hidden_by_rule, shown_by_rule]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        scroller
    });
    // 800px: `hidden_by_rule` displayed (50..950), `shown_by_rule` shown last (950..1350).
    assert_eq!(scene.scroll_content_size(&store, scroller), Some((100.0, 1350.0)));
    relayout(&store, &mut scene, 400.0);
    // 400px: `shown_by_rule` back to its base `none`, `hidden_by_rule` hidden.
    assert_eq!(scene.scroll_content_size(&store, scroller), Some((100.0, 100.0)));
}

/// `root > [a, b]`, both 200x100 at (0,0) (absolute), `b` painted above `a` unless `a`'s rule
/// raises it.
fn overlapping_pair(
    tx: &mut Transaction<'_>,
    rule: impl FnOnce(&mut Transaction<'_>, NodeId),
) -> (NodeId, NodeId) {
    let mk = |tx: &mut Transaction<'_>| {
        let id = sized(tx, 200.0, 100.0);
        tx.edit::<Layout>(id).position(Position::Absolute);
        tx.edit::<Interaction>(id).listen(InteractionEvent::Press);
        id
    };
    let (a, b) = (mk(tx), mk(tx));
    rule(tx, a);
    (a, b)
}

#[test]
fn hit_testing_follows_a_media_z_index_across_a_breakpoint() {
    let (store, mut scene, (a, b)) = scene_with(800.0, |tx| {
        let pair = overlapping_pair(tx, |tx, a| {
            media(tx, a, MediaQuery::min_width(500), with(Visual::Z_INDEX, Some(5)));
        });
        tx.set_children(NodeId::ROOT, &[pair.0, pair.1]);
        pair
    });
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(a), "z-index 5 above b");
    relayout(&store, &mut scene, 790.0);
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(a), "same interval");
    relayout(&store, &mut scene, 400.0);
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(b), "crossed: plan rebuilt");
    relayout(&store, &mut scene, 900.0);
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(a));
}

#[test]
fn hit_testing_follows_a_container_rule_when_only_the_container_resizes() {
    // No `@media` rules: the media signature never changes, only the committed container env.
    let (store, mut scene, (a, b)) = scene_with(1000.0, |tx| {
        let c = tx.create();
        tx.edit::<Layout>(c)
            .width(Length::percent(50.0))
            .height(Length::points(100.0))
            .container_type(ContainerType::InlineSize);
        let pair = overlapping_pair(tx, |tx, a| {
            container_rule(
                tx,
                a,
                ContainerQuery::min_width(400),
                with(Visual::Z_INDEX, Some(5)),
            );
        });
        tx.set_children(c, &[pair.0, pair.1]);
        tx.set_children(NodeId::ROOT, &[c]);
        pair
    });
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(a), "500px container");
    relayout(&store, &mut scene, 600.0);
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(b), "300px container");
    relayout(&store, &mut scene, 1000.0);
    assert_eq!(scene.hit_test(&store, 10.0, 10.0), Some(a));
}

/// A [`ResponsivePatches`] source counting cascade visits.
struct Counting<'a> {
    inner: &'a TaffyStoreLayout,
    visits: Cell<usize>,
}

impl ResponsivePatches for Counting<'_> {
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&nativeview_engine::InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        self.visits.set(self.visits.get() + 1);
        ResponsivePatches::visit_style_rules(self.inner, store, id, interaction, f);
    }

    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        ResponsivePatches::is_show_on_hidden(self.inner, store, id)
    }
}

#[test]
fn stacking_plan_build_visits_the_cascade_once_per_node() {
    let (store, scene, ids) = scene_with(800.0, |tx| {
        let ids: Vec<NodeId> = (0..8)
            .map(|i| {
                let id = sized(tx, 20.0, 20.0);
                media(
                    tx,
                    id,
                    MediaQuery::min_width(500),
                    with(Visual::Z_INDEX, Some(i)),
                );
                id
            })
            .collect();
        tx.set_children(NodeId::ROOT, &ids);
        ids
    });
    let counting = Counting {
        inner: scene.layout_engine(),
        visits: Cell::new(0),
    };
    let style = SceneStackingStyleSource::new(
        StyleCascade {
            responsive: &counting,
            interaction: None,
            inert: None,
        },
        |_, base| base,
    );
    let mut plan = StackingPlan::default();
    plan.build(&store, &[], &[], &style);
    // Root + 8 children: one visit each (each node's ~10 style reads share it).
    assert_eq!(counting.visits.get(), ids.len() + 1);
}

#[test]
fn dry_run_measure_never_serves_a_key_from_stale_breakpoints() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let leaf = {
        let mut tx = store.tx();
        let leaf = sized(&mut tx, 100.0, 10.0);
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.commit_into(&mut changes);
        leaf
    };
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp(800.0)));
    let env = |width_pt| MediaEnv {
        width_pt,
        ..MediaEnv::default()
    };
    let unbounded = SizeConstraints {
        min_w: 0.0,
        min_h: 0.0,
        max_w: f32::INFINITY,
        max_h: f32::INFINITY,
    };
    layout.set_media_env(env(800.0));
    assert_eq!(layout.measure_root(&store, NodeId::ROOT, unbounded, false).width, 100.0);

    // A new revision adds the first breakpoint (500px); the engine has not synced it yet.
    {
        let mut tx = store.tx();
        media(
            &mut tx,
            leaf,
            MediaQuery::min_width(500),
            RowPatch::new().width_px(300.0),
        );
        tx.commit_into(&mut ChangeSet::default());
    }
    assert_eq!(layout.measure_root(&store, NodeId::ROOT, unbounded, false).width, 300.0);
    layout.set_media_env(env(400.0));
    assert_eq!(
        layout.measure_root(&store, NodeId::ROOT, unbounded, false).width,
        100.0,
        "below the new breakpoint: a different media interval than the 800px measurement"
    );
}

#[test]
fn font_variations_inherit_reset_and_propagate_through_media_and_container_queries() {
    use nativeview_layout::{ResolvedTextStyle, resolve_inherited_text};
    use nativeview_store::ResourceId;
    use nativeview_tables::font_settings::{FontTag, FontVariationAxis, FontVariations};
    use nativeview_tables::tables::{TextContent, Typography};

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let fv_bold = FontVariations::new([
        FontVariationAxis::new(FontTag::WGHT, 650.0).unwrap(),
    ]);
    let fv_wide = FontVariations::new([
        FontVariationAxis::new(FontTag::WDTH, 125.0).unwrap(),
        FontVariationAxis::new(FontTag::WGHT, 700.0).unwrap(),
    ]);
    let (vars_bold, vars_wide, parent, child_inherit, child_reset, media_text, cq_box, cq_text) = {
        let mut tx = store.tx();
        let parent = tx.create();
        let child_inherit = tx.create();
        tx.edit::<TextContent>(child_inherit).text("inherit");
        let child_reset = tx.create();
        tx.edit::<Typography>(child_reset).font_variations_id(ResourceId::NONE);
        tx.edit::<TextContent>(child_reset).text("reset");
        tx.set_children(parent, &[child_inherit, child_reset]);

        let media_text = tx.create();
        tx.edit::<TextContent>(media_text).text("responsive-media");

        let cq_box = tx.create();
        tx.edit::<Layout>(cq_box)
            .width(Length::percent(100.0))
            .container_type(ContainerType::InlineSize);
        let cq_text = tx.create();
        tx.edit::<TextContent>(cq_text).text("responsive-container");
        tx.set_children(cq_box, &[cq_text]);
        tx.set_children(NodeId::ROOT, &[parent, media_text, cq_box]);

        let (vars_bold, vars_wide) = tx.with_temp_resources(|r| {
            let bold_id = r.intern(&fv_bold);
            let wide_id = r.intern(&fv_wide);
            r.tx().edit::<Typography>(parent).font_variations_id(bold_id);
            r.tx().edit::<Responsive>(media_text).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::media(MediaQuery::min_width(600)),
                    RowPatch::new().font_variations_id(wide_id),
                ),
            ])));
            r.tx().edit::<Responsive>(cq_text).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(
                    RulePredicate::container(ContainerQuery::min_width(500)),
                    RowPatch::new().font_variations_id(wide_id),
                ),
            ])));
            (bold_id, wide_id)
        });
        tx.commit_into(&mut changes);
        (vars_bold, vars_wide, parent, child_inherit, child_reset, media_text, cq_box, cq_text)
    };

    // 1. Direct `resolve_inherited_text` inheritance, explicit-NONE reset, and `measure_eq`.
    let p_style = resolve_inherited_text(&store, parent, ResolvedTextStyle::default());
    assert_eq!(p_style.font_variations, vars_bold);
    let inh_style = resolve_inherited_text(&store, child_inherit, p_style);
    assert_eq!(inh_style.font_variations, vars_bold);
    let rst_style = resolve_inherited_text(&store, child_reset, p_style);
    assert_eq!(rst_style.font_variations, ResourceId::NONE);
    assert!(!inh_style.measure_eq(&rst_style), "font_variations affects measure_eq");
    assert!(!inh_style.style_eq(&rst_style), "font_variations affects style_eq");

    // 2. Layout inheritance + `@media` / `@container` recompilation when breakpoints cross.
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(&store, &changes);
    layout.set_media_env(MediaEnv { width_pt: 400.0, ..MediaEnv::default() });
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp(400.0)));
    assert_eq!(layout.resolved_text(parent).font_variations, vars_bold);
    assert_eq!(layout.resolved_text(child_inherit).font_variations, vars_bold);
    assert_eq!(layout.resolved_text(child_reset).font_variations, ResourceId::NONE);
    assert!(layout.paragraphs().paragraph_view(&store, media_text).is_some());
    assert!(layout.paragraphs().paragraph_view(&store, cq_text).is_some());

    // Crossing both `@media (min-width: 600px)` and `@container (min-width: 500px)` triggers
    // paragraph recompilation and updates layout cleanly without panicking.
    let mut wide_env = MediaEnv { width_pt: 700.0, ..MediaEnv::default() };
    layout.set_media_env(wide_env);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp(700.0)));
    assert!(layout.layout_of(cq_box).map_or(0.0, |r| r.width) >= 500.0);
    assert!(layout.paragraphs().paragraph_view(&store, media_text).is_some());
    assert!(layout.paragraphs().paragraph_view(&store, cq_text).is_some());

    // Base `Typography::font_variations` mutation on `parent` propagates to `child_inherit` but
    // NOT across `child_reset`'s explicit NONE.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(parent).font_variations_id(vars_wide);
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    wide_env.width_pt = 700.0;
    layout.set_media_env(wide_env);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp(700.0)));
    assert_eq!(layout.resolved_text(child_inherit).font_variations, vars_wide);
    assert_eq!(layout.resolved_text(child_reset).font_variations, ResourceId::NONE);
}

#[test]
fn responsive_single_side_padding_overrides_taffy_layout_and_rtl_logical_padding() {
    use nativeview_tables::tables::Direction;

    let (store, mut scene, (phys_box, phys_child, rtl_box, rtl_child)) = scene_with(800.0, |tx| {
        // 1. Physical box with base top=10, right=40, bottom=0, left=40; compact overrides bottom=24, x=16.
        let phys_box = tx.create();
        tx.edit::<Layout>(phys_box)
            .width(Length::points(200.0))
            .padding_top(Length::points(10.0))
            .padding_right(Length::points(40.0))
            .padding_left(Length::points(40.0));
        media(
            tx,
            phys_box,
            MediaQuery::max_width(599),
            RowPatch::new().padding_bottom(24.0).padding_x(16.0),
        );
        let phys_child = sized(tx, 50.0, 20.0);
        tx.set_children(phys_box, &[phys_child]);

        // 2. RTL box with base logical inline-start=30 (physical right in RTL); compact switches to
        //    physical padding_left(12.0), which must clear PADDING_INLINE_LOGICAL.
        let rtl_box = tx.create();
        tx.edit::<Layout>(rtl_box)
            .width(Length::points(200.0))
            .direction(Direction::Rtl)
            .padding_inline_logical(true)
            .padding_left(Length::points(30.0));
        media(tx, rtl_box, MediaQuery::max_width(599), RowPatch::new().padding_left(12.0));
        let rtl_child = tx.create();
        tx.edit::<Layout>(rtl_child).height(Length::points(20.0));
        tx.set_children(rtl_box, &[rtl_child]);

        tx.set_children(NodeId::ROOT, &[phys_box, rtl_box]);
        (phys_box, phys_child, rtl_box, rtl_child)
    });

    // Desktop (800px): base padding applies.
    let pb = scene.layout_of(phys_box).unwrap();
    let pc = scene.layout_of(phys_child).unwrap();
    assert_eq!(pc.x - pb.x, 40.0);
    assert_eq!(pc.y - pb.y, 10.0);
    assert_eq!(pb.height, 30.0, "10 top + 20 child + 0 bottom");

    let rb = scene.layout_of(rtl_box).unwrap();
    let rc = scene.layout_of(rtl_child).unwrap();
    assert_eq!(rc.x - rb.x, 0.0, "RTL inline-start=30 sits on physical right");
    assert_eq!(rc.width, 170.0, "200 - 30 physical right");

    // Compact (400px): responsive single-side overrides apply cleanly.
    relayout(&store, &mut scene, 400.0);
    let pb = scene.layout_of(phys_box).unwrap();
    let pc = scene.layout_of(phys_child).unwrap();
    assert_eq!(pc.x - pb.x, 16.0, "padding_x overrides left to 16");
    assert_eq!(pc.y - pb.y, 10.0, "padding_top preserved at 10");
    assert_eq!(pb.height, 54.0, "10 top + 20 child + 24 bottom");

    let rb = scene.layout_of(rtl_box).unwrap();
    let rc = scene.layout_of(rtl_child).unwrap();
    assert_eq!(rc.x - rb.x, 12.0, "physical padding_left(12) clears logical RTL flip");
    assert_eq!(rc.width, 188.0, "200 - 12 physical left");
}

#[test]
fn border_style_toggle_invalidates_layout_and_child_base_beats_parent_divide() {
    use nativeview_tables::rules::{RulePredicate, StructuralFlags, StyleRule, StyleRules};
    use nativeview_tables::tables::{BorderStyle, BoxBorders};

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (host, inner, c1) = {
        let mut tx = store.tx();
        let host = tx.create();
        tx.edit::<Layout>(host).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(host).border_width(8.0).border_style(BorderStyle::Solid);
        let inner = tx.create();
        tx.edit::<Layout>(inner).height(Length::points(20.0));
        tx.set_children(host, &[inner]);

        // Parent `divide-y-4` vs child base `border-t-2`: child base must win (2px, not 4px)!
        let list = tx.create();
        let c0 = sized(&mut tx, 80.0, 20.0);
        let c1 = tx.create();
        tx.edit::<Layout>(c1).width(Length::points(80.0)).height(Length::points(20.0));
        let mut child_bb = BoxBorders::EMPTY;
        child_bb.set_side_width(0, 2.0);
        tx.edit::<Visual>(c1).box_borders(Some(&child_bb));
        let mut div_bb = BoxBorders::EMPTY;
        div_bb.set_side_width(0, 4.0);
        tx.with_temp_resources(|scope| {
            let rid = scope.intern(&div_bb);
            let mut patch = RowPatch::new();
            patch.set_res_id(Visual::BOX_BORDERS, rid);
            let mut pred = RulePredicate::default();
            pred.state.structural = StructuralFlags::CHILDREN_NOT_FIRST;
            let rules = StyleRules::new(vec![StyleRule::new(pred, patch)]);
            scope.tx().edit::<Responsive>(list).style_rules(Some(&rules));
        });
        tx.set_children(list, &[c0, c1]);
        tx.set_children(NodeId::ROOT, &[host, list]);
        tx.commit_into(&mut changes);
        (host, inner, c1)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    let hr = scene.layout_of(host).unwrap();
    let ir = scene.layout_of(inner).unwrap();
    assert_eq!((ir.x - hr.x, ir.width), (8.0, 84.0), "Solid border_width=8 insets inner child by 8px");
    let eff = scene.style_cascade().effective_box_borders(&store, c1).expect("box borders");
    assert_eq!(eff.widths[0], 2.0, "child base border-t-2 must beat parent divide-y-4");
    { let mut tx = store.tx(); tx.edit::<Visual>(host).border_style(BorderStyle::None); tx.commit_into(&mut changes); }
    scene.commit_frame(&store, &changes);
    let ir2 = scene.layout_of(inner).unwrap();
    assert_eq!((ir2.x - hr.x, ir2.width), (0.0, 100.0), "BorderStyle::None collapses inset to 0");
    { let mut tx = store.tx(); tx.edit::<Visual>(host).border_style(BorderStyle::Solid); tx.commit_into(&mut changes); }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.layout_of(inner).unwrap().x - hr.x, 8.0, "BorderStyle::Solid restores 8px inset");
}

#[test]
fn snap_alignment_of_an_active_rule_decides_which_child_snaps() {
    // A carousel only on wide windows: the second child snaps by its rule alone.
    let (store, mut scene, scroller) = scene_with(800.0, |tx| {
        let scroller = sized(tx, 300.0, 100.0);
        tx.edit::<Layout>(scroller).flex_direction(FlexDirection::Row);
        tx.edit::<Scroll>(scroller)
            .axes(ScrollAxes::Horizontal)
            .scroll_snap_axis(ScrollSnapAxis::X)
            .scroll_snap_strictness(ScrollSnapStrictness::Mandatory);
        let first = sized(tx, 200.0, 100.0);
        let second = sized(tx, 200.0, 100.0);
        media(
            tx,
            second,
            MediaQuery::min_width(500),
            with(Layout::SCROLL_SNAP_ALIGN, ScrollSnapAlign::Start),
        );
        let third = sized(tx, 200.0, 100.0);
        tx.set_children(scroller, &[first, second, third]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        scroller
    });
    let target = |scene: &LaidOutScene<TaffyStoreLayout>| {
        scene.resolve_scroll_snap(&store, scroller, ScrollAxis::X, 0.0, 120.0, 0.0)
    };
    assert_eq!(target(&scene).map(|t| (t.offset, t.item_index)), Some((200.0, 0)));

    relayout(&store, &mut scene, 400.0);
    assert_eq!(target(&scene), None);
}
