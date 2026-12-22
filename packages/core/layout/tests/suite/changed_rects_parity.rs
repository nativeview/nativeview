//! Exactness tests for `StoreLayoutEngine::changed_rects() -> Option<&[NodeId]>` (including
//! `DynLayoutEngine` forwarding) and `NodeStyleFlags::HAS_STATE_BOX_PATCH` across
//! `:hover`/`:active`/`:focus` box vs paint-only state rules.

use std::collections::HashMap;
use std::sync::Arc;

use nativeview_abi::{InteractionEvent, TimestampUs};
use nativeview_engine::tracker::PointerKey;
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_tables::interaction::FocusModality;

/// Hovers `n` with the mouse (flat: no ancestor chain), returning the dirty nodes.
fn hover(t: &mut InteractionTracker, n: NodeId) -> Vec<NodeId> {
    t.pointer_move_with(PointerKey::MOUSE, Some(n), |_| None).to_vec()
}
use nativeview_layout::{DynLayoutEngine, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Display, FlexDirection, Interaction, Layout, Overlay, OverlayFlags,
    OverlayLayer, Position, Responsive, Visual, core_realization_order,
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
    assert!(
        layout.changed_rects().is_some(),
        "{label}: expected Some(changed_rects)"
    );
    let got_slice = layout.changed_rects().unwrap_or(&[]);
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
    let mut got_changed = got_slice.to_vec();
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
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(400)),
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

    // Clean frame: Some(&[]).
    assert!(!layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(layout.changed_rects(), Some(&[][..]));

    // Single leaf move: ONLY abs_badge changes.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(abs_badge).inset_top(Length::points(25.0));
    }));
    assert_eq!(layout.changed_rects(), Some(&[abs_badge][..]));
    assert_parity(&store, &layout, &prev, None, "single leaf move");

    // Sibling reflow: growing a0 shifts a1, leaves branch_b untouched.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(a0).height(Length::points(55.0));
    }));
    assert_parity(&store, &layout, &prev, None, "sibling reflow");
    let changed = layout.changed_rects().unwrap();
    assert!(changed.contains(&a0) && changed.contains(&a1));
    assert!(!changed.contains(&branch_b));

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
    assert!(layout.changed_rects().unwrap().contains(&new_child));

    // Hoisted overlay move.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(overlay).inset_left(Length::points(180.0));
    }));
    assert_eq!(layout.changed_rects(), Some(&[overlay][..]));
    assert_parity(&store, &layout, &prev, None, "hoisted overlay move");

    // @container query flip.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(cq_box).width(Length::points(450.0));
    }));
    assert_parity(&store, &layout, &prev, None, "container query flip");
    assert!(layout.changed_rects().unwrap().contains(&cq_leaf));

    // DynLayoutEngine forwarding + dead root signaling `None`.
    let mut dyn_engine: DynLayoutEngine = Box::new(layout);
    assert!(dyn_engine.changed_rects().unwrap().contains(&cq_leaf));
    assert!(!dyn_engine.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(dyn_engine.changed_rects(), Some(&[][..]));
    assert!(dyn_engine.compute_layout(&store, NodeId::NULL, VP));
    assert_eq!(dyn_engine.changed_rects(), None);
}

#[test]
fn changed_rects_contents_toggle_detach_reattach_and_slot_reuse_at_same_rect() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    let (wrap, child, slot_box) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);
        let wrap = make_box(&mut tx, 200.0, 60.0);
        let child = make_box(&mut tx, 80.0, 30.0);
        tx.set_children(wrap, &[child]);
        let slot_box = make_box(&mut tx, 100.0, 40.0);
        tx.set_children(NodeId::ROOT, &[wrap, slot_box]);
        tx.commit_into(&mut changes);
        (wrap, child, slot_box)
    };
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));

    // 1. `display: contents` toggle (Flex -> Contents -> Flex).
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(wrap).display(Display::Contents);
    }));
    assert_parity(&store, &layout, &prev, None, "to display: contents");
    assert!(layout.changed_rects().unwrap().contains(&wrap));

    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.edit::<Layout>(wrap).display(Display::Flex);
    }));
    assert_parity(&store, &layout, &prev, None, "from display: contents");
    assert!(layout.changed_rects().unwrap().contains(&wrap));

    // 2. Detach live node `slot_box` without removing it, then re-attach at the exact same rect.
    let orig_rect = layout.layout_of(slot_box).unwrap();
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.set_children(NodeId::ROOT, &[wrap]);
    }));
    assert_eq!(layout.layout_of(slot_box), None);
    assert_parity(&store, &layout, &prev, None, "detach slot_box");

    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.set_children(NodeId::ROOT, &[wrap, slot_box]);
    }));
    assert_eq!(layout.layout_of(slot_box), Some(orig_rect));
    assert!(
        layout.changed_rects().unwrap().contains(&slot_box),
        "re-attached node at same rect must appear in changed_rects"
    );
    assert_parity(&store, &layout, &prev, None, "re-attach slot_box at same rect");

    // 3a. Coalesced remove + slot reuse before a single layout pass at the exact same rect.
    // `NodeStore` recycles freed slots on the next transaction after commit.
    let prev = snapshot_rects(&store, &layout);
    {
        let mut tx = store.tx();
        tx.remove(slot_box);
        tx.set_children(NodeId::ROOT, &[wrap]);
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    let mut reused = NodeId::NULL;
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        reused = make_box(tx, 100.0, 40.0);
        tx.set_children(NodeId::ROOT, &[wrap, reused]);
    }));
    assert_eq!(reused.index(), slot_box.index(), "slot should be reused");
    assert_ne!(reused.generation(), slot_box.generation());
    assert_eq!(layout.layout_of(reused), Some(orig_rect));
    assert!(
        layout.changed_rects().unwrap().contains(&reused),
        "slot-reused node at identical rect must appear in changed_rects"
    );
    assert_parity(&store, &layout, &prev, None, "coalesced slot reuse at same rect");

    // 3b. Remove with layout pass, then reuse the same slot at the same rect in the next pass.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        tx.remove(reused);
        tx.set_children(NodeId::ROOT, &[wrap]);
    }));
    assert_parity(&store, &layout, &prev, None, "remove reused before next reuse");
    let prev = snapshot_rects(&store, &layout);
    let mut reused2 = NodeId::NULL;
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, None, |tx| {
        reused2 = make_box(tx, 100.0, 40.0);
        tx.set_children(NodeId::ROOT, &[wrap, reused2]);
    }));
    assert_eq!(reused2.index(), slot_box.index(), "slot should be reused again");
    assert_ne!(reused2.generation(), reused.generation());
    assert_eq!(layout.layout_of(reused2), Some(orig_rect));
    assert!(layout.changed_rects().unwrap().contains(&reused2));
    assert_parity(&store, &layout, &prev, None, "sequential slot reuse at same rect");
    let _ = child;
}

#[test]
fn state_box_patch_hover_active_focus_vs_paint_only() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let mut interaction = InteractionTracker::new();

    let (paint_only, hover_hide, active_abs, focus_container, focus_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);

        let paint_only = make_box(&mut tx, 100.0, 30.0);
        tx.edit::<Interaction>(paint_only).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Visual::OPACITY, 0.5);
        tx.set_resource(
            paint_only,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                p,
            )])),
        );

        let hover_hide = make_box(&mut tx, 100.0, 30.0);
        tx.edit::<Interaction>(hover_hide).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Layout::DISPLAY, Display::None);
        tx.set_resource(
            hover_hide,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                p,
            )])),
        );

        let active_abs = make_box(&mut tx, 100.0, 30.0);
        tx.edit::<Interaction>(active_abs).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Layout::POSITION, Position::Absolute);
        tx.set_resource(
            active_abs,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::ACTIVE),
                p,
            )])),
        );

        let focus_container = make_box(&mut tx, 300.0, 100.0);
        tx.edit::<Interaction>(focus_container).focusable(true);
        let mut p = RowPatch::new();
        p.set(Layout::CONTAINER_TYPE, ContainerType::Size);
        tx.set_resource(
            focus_container,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
                p,
            )])),
        );
        let focus_child = make_box(&mut tx, 50.0, 20.0);
        tx.edit::<Responsive>(focus_child).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(200)),
                RowPatch::new().width_px(180.0),
            ),
        ])));
        tx.set_children(focus_container, &[focus_child]);

        tx.set_children(
            NodeId::ROOT,
            &[paint_only, hover_hide, active_abs, focus_container],
        );
        tx.commit_into(&mut changes);
        (paint_only, hover_hide, active_abs, focus_container, focus_child)
    };

    layout.sync_changes_with_interaction(&store, &changes, Some(&interaction));
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(layout.layout_of(hover_hide).unwrap().height, 30.0);

    // Paint-only hover rule must not trigger layout.
    let dirty = hover(&mut interaction, paint_only);
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(!layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));

    // Hover display: none collapses height to 0.
    let prev = snapshot_rects(&store, &layout);
    let dirty = hover(&mut interaction, hover_hide);
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(layout.layout_of(hover_hide).unwrap().height, 0.0);
    assert_parity(&store, &layout, &prev, Some(&interaction), "hover hide");

    // Active position: absolute lifts to (0, 0).
    let prev = snapshot_rects(&store, &layout);
    let _ = interaction.pointer_down_with(PointerKey::MOUSE, [0.0; 2], TimestampUs::ZERO, Some(active_abs), |_| None);
    let dirty = interaction.last_dirty().to_vec();
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(layout.layout_of(active_abs).unwrap().y, 0.0);
    assert_parity(&store, &layout, &prev, Some(&interaction), "active abs");

    // Before focus, `focus_container` is not a query container so `focus_child` keeps 50px.
    assert_eq!(layout.layout_of(focus_child).unwrap().width, 50.0);

    // Focus activates `container_type: size` -> `@container (min-width: 200)` now matches!
    let prev = snapshot_rects(&store, &layout);
    let mut dirty = interaction.pointer_cancel_all().to_vec();
    dirty.extend(interaction.set_focus(Some(focus_container), FocusModality::Keyboard));
    let _ = layout.sync_interaction_paragraphs(&store, &interaction, &dirty);
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    assert_eq!(
        layout.layout_of(focus_child).unwrap().width,
        180.0,
        ":focus {{ container_type: size }} must activate @container matching on descendants"
    );
    assert_parity(&store, &layout, &prev, Some(&interaction), "focus container");
}

#[test]
fn subtree_inherit_rebuilds_parent_box_children_on_non_promoted_was_contents_flip() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let mut interaction = InteractionTracker::new();

    let (branch, inner, child_a, child_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);
        let branch = make_box(&mut tx, 400.0, 200.0);
        tx.edit::<Layout>(branch).flex_direction(FlexDirection::Row);
        let inner = make_box(&mut tx, 200.0, 100.0);
        tx.edit::<Layout>(inner).flex_direction(FlexDirection::Column);
        tx.edit::<Interaction>(inner).listen(InteractionEvent::Press);
        let mut p = RowPatch::new();
        p.set(Layout::DISPLAY, Display::Contents);
        tx.set_resource(
            inner,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                p,
            )])),
        );
        let child_a = make_box(&mut tx, 60.0, 30.0);
        let child_b = make_box(&mut tx, 60.0, 30.0);
        tx.set_children(inner, &[child_a, child_b]);
        tx.set_children(branch, &[inner]);
        tx.set_children(NodeId::ROOT, &[branch]);
        tx.commit_into(&mut changes);
        (branch, inner, child_a, child_b)
    };

    layout.sync_changes_with_interaction(&store, &changes, Some(&interaction));
    assert!(layout.compute_layout_with_interaction(&store, NodeId::ROOT, VP, Some(&interaction)));
    // Before hover: `inner` is Column, so `child_b` sits below `child_a` (x == 0, y == 30).
    assert_eq!(layout.layout_of(child_b).unwrap().x, 0.0);
    assert_eq!(layout.layout_of(child_b).unwrap().y, 30.0);

    // Hover `inner` and enqueue a non-promoted subtree inheritance root at `inner` via a
    // Typography edit: `propagate_inheritance` runs `!do_full` starting at `inner` (without
    // promoting to `branch`), flips `was_contents[inner]`, and must rebuild `branch`'s flattened
    // `box_children` so `child_a` and `child_b` lay out horizontally in `branch` (Row)!
    let _ = hover(&mut interaction, inner);
    let full_before = layout.full_inherit_walk_count();
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(
        &mut store,
        &mut changes,
        &mut layout,
        Some(&interaction),
        |tx| {
            tx.edit::<nativeview_tables::tables::Typography>(inner).font_size(20.0);
        },
    ));
    assert_eq!(layout.full_inherit_walk_count(), full_before);
    assert_eq!(
        layout.layout_of(child_b).unwrap().x,
        60.0,
        "parent Row must flatten children after non-promoted subtree was_contents flip"
    );
    assert_eq!(layout.layout_of(child_b).unwrap().y, 0.0);
    assert_parity(
        &store,
        &layout,
        &prev,
        Some(&interaction),
        "non-promoted was_contents flip",
    );
    let _ = (branch, child_a);
}
