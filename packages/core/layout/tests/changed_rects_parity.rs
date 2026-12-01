//! Exactness tests for `StoreLayoutEngine::changed_rects` / `all_rects_changed` (including
//! `DynLayoutEngine` forwarding) and `NodeStyleFlags::HAS_STATE_BOX_PATCH` across
//! `:hover`/`:active`/`:focus` box vs paint-only state rules.

use std::collections::HashMap;
use std::sync::Arc;

use nve_abi::InteractionEvent;
use nve_engine::{InteractionTracker, LayoutRect, Viewport};
use nve_layout::{DynLayoutEngine, StoreLayoutEngine, TaffyStoreLayout};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nve_tables::StylePatchExt;
use nve_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nve_tables::interaction::{InteractionState, StateStyleRule};
use nve_tables::tables::{
    ContainerType, Display, FlexDirection, Interaction, Layout, Overlay, OverlayFlags,
    OverlayLayer, Position, Responsive, StateRules, Visual, core_realization_order,
};

const VP: Viewport = Viewport {
    width: 1000.0,
    height: 800.0,
    scale_factor: 1.0,
};

fn new_store() -> NodeStore {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    store
}

fn same_rect_bits(a: Option<LayoutRect>, b: Option<LayoutRect>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.x.to_bits() == y.x.to_bits()
                && x.y.to_bits() == y.y.to_bits()
                && x.width.to_bits() == y.width.to_bits()
                && x.height.to_bits() == y.height.to_bits()
        }
        _ => false,
    }
}

fn snapshot_rects(store: &NodeStore, layout: &TaffyStoreLayout) -> HashMap<NodeId, Option<LayoutRect>> {
    let mut out = HashMap::new();
    for idx in 0..store.capacity() {
        if let Some(id) = store.id_at(idx)
            && !store.is_inline(id)
        {
            out.insert(id, layout.layout_of(id));
        }
    }
    out
}

fn assert_parity(
    store: &NodeStore,
    layout: &TaffyStoreLayout,
    prev: &HashMap<NodeId, Option<LayoutRect>>,
    interaction: Option<&InteractionTracker>,
    label: &str,
) {
    assert!(!layout.all_rects_changed(), "{label}: expected all_rects_changed == false");
    let mut fresh = TaffyStoreLayout::new();
    fresh.set_media_env(layout.media_env());
    fresh.set_text_measurer(Arc::clone(layout.text_measurer()));
    fresh.invalidate_all(store);
    assert!(fresh.compute_layout_with_interaction(store, NodeId::ROOT, VP, interaction));

    let mut expected_changed = Vec::new();
    for idx in 0..store.capacity() {
        let Some(id) = store.id_at(idx) else {
            continue;
        };
        if store.is_inline(id) {
            continue;
        }
        let got = layout.layout_of(id);
        let want = fresh.layout_of(id);
        assert!(same_rect_bits(got, want), "{label}: rect mismatch for {id:?}");
        if want.is_some() && !same_rect_bits(prev.get(&id).copied().flatten(), want) {
            expected_changed.push(id);
        }
    }
    expected_changed.sort_unstable();
    let mut got_changed = layout.changed_rects().to_vec();
    got_changed.sort_unstable();
    assert_eq!(got_changed, expected_changed, "{label}: changed_rects mismatch");
}

fn make_box(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .width(Length::points(w))
        .height(Length::points(h))
        .flex_shrink(0.0);
    id
}

fn commit_and_layout(
    store: &mut NodeStore,
    changes: &mut ChangeSet,
    layout: &mut TaffyStoreLayout,
    interaction: Option<&InteractionTracker>,
    f: impl FnOnce(&mut Transaction<'_>),
) -> bool {
    let mut tx = store.tx();
    f(&mut tx);
    tx.commit_into(changes);
    layout.sync_changes_with_interaction(store, changes, interaction);
    layout.compute_layout_with_interaction(store, NodeId::ROOT, VP, interaction)
}

#[test]
fn changed_rects_exactness_across_all_transitions_and_dyn_engine() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    let (_branch_a, a0, a1, branch_b, b_leaf, abs_badge, overlay, cq_box, cq_leaf) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);
        let branch_a = make_box(&mut tx, 400.0, 200.0);
        tx.edit::<Layout>(branch_a)
            .flex_direction(FlexDirection::Column)
            .position(Position::Relative);
        let a0 = make_box(&mut tx, 100.0, 30.0);
        let a1 = make_box(&mut tx, 100.0, 30.0);
        let abs_badge = make_box(&mut tx, 20.0, 20.0);
        tx.edit::<Layout>(abs_badge)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0));
        tx.set_children(branch_a, &[a0, a1, abs_badge]);

        let branch_b = make_box(&mut tx, 400.0, 100.0);
        let b_leaf = make_box(&mut tx, 80.0, 40.0);
        tx.set_children(branch_b, &[b_leaf]);

        let overlay = make_box(&mut tx, 120.0, 60.0);
        tx.edit::<Layout>(overlay)
            .inset_left(Length::points(50.0))
            .inset_top(Length::points(50.0));
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);

        let cq_box = make_box(&mut tx, 300.0, 100.0);
        tx.edit::<Layout>(cq_box).container_type(ContainerType::InlineSize);
        let cq_leaf = make_box(&mut tx, 40.0, 20.0);
        tx.edit::<Responsive>(cq_leaf)
            .container_rules(Some(ContainerRules::new(vec![ContainerRule::new(
                ContainerQuery::min_width(400),
                RowPatch::new().width_px(200.0),
            )])));
        tx.set_children(cq_box, &[cq_leaf]);

        tx.set_children(NodeId::ROOT, &[branch_a, branch_b, overlay, cq_box]);
        tx.commit_into(&mut changes);
        (branch_a, a0, a1, branch_b, b_leaf, abs_badge, overlay, cq_box, cq_leaf)
    };

    let empty_prev = HashMap::new();
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_parity(&store, &layout, &empty_prev, None, "initial");

    // Clean frame: empty changed_rects.
    assert!(!layout.compute_layout(&store, NodeId::ROOT, VP));
    assert!(layout.changed_rects().is_empty());
    assert!(!layout.all_rects_changed());

    // Single leaf move: ONLY abs_badge changes.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(abs_badge).inset_top(Length::points(25.0));
    }));
    assert_eq!(layout.changed_rects(), &[abs_badge]);
    assert_parity(&store, &layout, &prev, None, "single leaf move");

    // Sibling reflow: growing a0 shifts a1, leaves branch_b untouched.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(a0).height(Length::points(55.0));
    }));
    assert_parity(&store, &layout, &prev, None, "sibling reflow");
    assert!(layout.changed_rects().contains(&a0) && layout.changed_rects().contains(&a1));
    assert!(!layout.changed_rects().contains(&branch_b));

    // display: none toggle (hide then show).
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(a0).display(Display::None);
    }));
    assert_parity(&store, &layout, &prev, None, "display none hide");

    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(a0).display(Display::Flex);
    }));
    assert_parity(&store, &layout, &prev, None, "display none show");

    // Newly created & mounted node.
    let prev = snapshot_rects(&store, &layout);
    let mut new_child = NodeId::NULL;
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        new_child = make_box(tx, 60.0, 20.0);
        tx.set_children(branch_b, &[b_leaf, new_child]);
    }));
    assert_parity(&store, &layout, &prev, None, "new child");
    assert!(layout.changed_rects().contains(&new_child));

    // Hoisted overlay move.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(overlay).inset_left(Length::points(180.0));
    }));
    assert_eq!(layout.changed_rects(), &[overlay]);
    assert_parity(&store, &layout, &prev, None, "hoisted overlay move");

    // @container query flip.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(cq_box).width(Length::points(450.0));
    }));
    assert_parity(&store, &layout, &prev, None, "container query flip");
    assert!(layout.changed_rects().contains(&cq_leaf));

    // DynLayoutEngine forwarding + dead root signaling `all_rects_changed == true`.
    let mut dyn_engine: DynLayoutEngine = Box::new(layout);
    assert!(!dyn_engine.all_rects_changed());
    assert!(dyn_engine.changed_rects().contains(&cq_leaf));
    assert!(!dyn_engine.compute_layout(&store, NodeId::ROOT, VP));
    assert!(dyn_engine.changed_rects().is_empty());
    assert!(dyn_engine.compute_layout(&store, NodeId::NULL, VP));
    assert!(dyn_engine.all_rects_changed());
    assert!(dyn_engine.changed_rects().is_empty());
}

#[test]
fn state_box_patch_hover_active_focus_vs_paint_only() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let mut interaction = InteractionTracker::new();

    let (paint_only, hover_hide, active_abs, focus_container) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);

        let paint_only = make_box(&mut tx, 100.0, 30.0);
        tx.edit::<Interaction>(paint_only).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Visual::OPACITY, 0.5);
        tx.set_resource(
            paint_only,
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                p,
            )])),
        );

        let hover_hide = make_box(&mut tx, 100.0, 30.0);
        tx.edit::<Interaction>(hover_hide).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Layout::DISPLAY, Display::None);
        tx.set_resource(
            hover_hide,
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                p,
            )])),
        );

        let active_abs = make_box(&mut tx, 100.0, 30.0);
        tx.edit::<Interaction>(active_abs).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Layout::POSITION, Position::Absolute);
        tx.set_resource(
            active_abs,
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::ACTIVE,
                p,
            )])),
        );

        let focus_container = make_box(&mut tx, 300.0, 100.0);
        tx.edit::<Interaction>(focus_container).focusable(true);
        let mut p = RowPatch::new();
        p.set(Layout::CONTAINER_TYPE, ContainerType::Size);
        tx.set_resource(
            focus_container,
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::FOCUS,
                p,
            )])),
        );
        let focus_child = make_box(&mut tx, 50.0, 20.0);
        tx.set_children(focus_container, &[focus_child]);

        tx.set_children(
            NodeId::ROOT,
            &[paint_only, hover_hide, active_abs, focus_container],
        );
        tx.commit_into(&mut changes);
        (paint_only, hover_hide, active_abs, focus_container)
    };

    layout.sync_changes_with_interaction(&store, &changes, Some(&interaction));
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(layout.layout_of(hover_hide).unwrap().height, 30.0);

    // Paint-only hover rule must not trigger layout.
    let dirty = interaction.pointer_move(Some(paint_only));
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(!layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));

    // Hover display: none collapses height to 0.
    let prev = snapshot_rects(&store, &layout);
    let dirty = interaction.pointer_move(Some(hover_hide));
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(layout.layout_of(hover_hide).unwrap().height, 0.0);
    assert_parity(&store, &layout, &prev, Some(&interaction), "hover hide");

    // Active position: absolute lifts to (0, 0).
    let prev = snapshot_rects(&store, &layout);
    let dirty = interaction.pointer_down(Some(active_abs));
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(layout.layout_of(active_abs).unwrap().y, 0.0);
    assert_parity(&store, &layout, &prev, Some(&interaction), "active abs");

    // Focus container_type: size activates cleanly.
    let prev = snapshot_rects(&store, &layout);
    let mut dirty = interaction.pointer_cancel_slice().to_vec();
    dirty.extend(interaction.focus_keyboard(Some(focus_container)));
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_parity(&store, &layout, &prev, Some(&interaction), "focus container");
}
