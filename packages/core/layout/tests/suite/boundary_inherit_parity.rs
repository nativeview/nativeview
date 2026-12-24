//! Bit-exact parity tests for relayout containment boundaries (`ContainerType::Size` +
//! `Contain::LAYOUT`) and subtree-scoped `propagate_inheritance` vs a fresh full-root pass.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{HeuristicTextMeasurer, TaffyStoreLayout, TextMeasurer};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, Direction, Display, FlexDirection, Layout, Overflow, Overlay, OverlayFlags,
    OverlayLayer, Position, Responsive, TextContent, Typography, Visual,
    core_realization_order,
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

fn assert_full_parity(
    store: &NodeStore,
    layout: &TaffyStoreLayout,
    prev: &HashMap<NodeId, Option<LayoutRect>>,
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
    if layout.capture_box_edges() {
        fresh.set_capture_box_edges(true);
    }
    fresh.invalidate_all(store);
    assert!(fresh.compute_layout(store, NodeId::ROOT, VP));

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
        assert!(
            same_rect_bits(got, want),
            "{label}: rect mismatch for {id:?}: incremental={got:?} vs fresh={want:?}"
        );
        if layout.capture_box_edges() {
            assert_eq!(layout.box_edges_of(id), fresh.box_edges_of(id), "{label}: edges {id:?}");
        }
        assert_eq!(layout.resolved_rtl(id), fresh.resolved_rtl(id), "{label}: rtl {id:?}");
        assert_eq!(layout.resolved_text(id), fresh.resolved_text(id), "{label}: text {id:?}");
        if want.is_some() && !same_rect_bits(prev.get(&id).copied().flatten(), want) {
            expected_changed.push(id);
        }
    }
    expected_changed.sort_unstable();
    let mut got_changed = got_slice.to_vec();
    got_changed.sort_unstable();
    let mut dedup = got_changed.clone();
    dedup.dedup();
    assert_eq!(got_changed.len(), dedup.len(), "{label}: duplicate changed_rects");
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
    f: impl FnOnce(&mut Transaction<'_>),
) -> bool {
    let mut tx = store.tx();
    f(&mut tx);
    tx.commit_into(changes);
    layout.sync_changes(store, changes);
    layout.compute_layout(store, NodeId::ROOT, VP)
}

struct CountingMeasurer {
    calls: Arc<AtomicUsize>,
}

impl TextMeasurer for CountingMeasurer {
    fn measure(
        &self,
        text: &str,
        style: &nativeview_layout::TextStyle<&str>,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        HeuristicTextMeasurer.measure(text, style, max_width)
    }
}

#[test]
fn relayout_containment_boundary_parity_and_warm_ancestors() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut layout = TaffyStoreLayout::new();
    layout.set_text_measurer(Arc::new(CountingMeasurer {
        calls: Arc::clone(&calls),
    }));

    let (
        outer_leaf,
        inner_text,
        rel_abs,
        inner_leaf,
        inner_cq_leaf,
        inner_overlay,
        scroll_child,
        static_leaf,
        maybe_escape,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);

        let sibling_text = tx.create();
        tx.edit::<TextContent>(sibling_text)
            .text("Outside sibling text");

        let outer_size = make_box(&mut tx, 500.0, 400.0);
        tx.edit::<Layout>(outer_size)
            .container_type(ContainerType::Size)
            .position(Position::Relative)
            .flex_direction(FlexDirection::Column)
            .padding_left(Length::points(12.0))
            .padding_top(Length::points(8.0));
        let outer_leaf = make_box(&mut tx, 100.0, 30.0);
        let inner_text = tx.create();
        tx.edit::<TextContent>(inner_text).text("Inside boundary");
        let rel_abs = make_box(&mut tx, 24.0, 24.0);
        tx.edit::<Layout>(rel_abs)
            .position(Position::Absolute)
            .inset_right(Length::points(6.0))
            .inset_top(Length::points(6.0));

        let inner_size = make_box(&mut tx, 300.0, 200.0);
        tx.edit::<Layout>(inner_size)
            .container_type(ContainerType::Size)
            .flex_direction(FlexDirection::Column);
        let inner_leaf = make_box(&mut tx, 60.0, 24.0);
        let inner_cq_leaf = make_box(&mut tx, 40.0, 20.0);
        tx.edit::<Responsive>(inner_cq_leaf)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::container(ContainerQuery::min_width(200)),
                RowPatch::new().width_px(150.0),
            )])));
        let inner_overlay = make_box(&mut tx, 140.0, 70.0);
        tx.edit::<Layout>(inner_overlay)
            .inset_left(Length::points(30.0))
            .inset_top(Length::points(40.0));
        tx.edit::<Overlay>(inner_overlay)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.set_children(inner_size, &[inner_leaf, inner_cq_leaf, inner_overlay]);

        let scroll_box = make_box(&mut tx, 200.0, 100.0);
        tx.edit::<Visual>(scroll_box)
            .overflow_x(Overflow::Scroll)
            .overflow_y(Overflow::Scroll);
        let scroll_child = make_box(&mut tx, 180.0, 250.0);
        tx.set_children(scroll_box, &[scroll_child]);
        tx.set_children(
            outer_size,
            &[outer_leaf, inner_text, rel_abs, inner_size, scroll_box],
        );

        let static_size = make_box(&mut tx, 300.0, 200.0);
        tx.edit::<Layout>(static_size)
            .container_type(ContainerType::Size)
            .flex_direction(FlexDirection::Column);
        let static_leaf = make_box(&mut tx, 80.0, 30.0);
        let maybe_escape = make_box(&mut tx, 50.0, 20.0);
        tx.set_children(static_size, &[static_leaf, maybe_escape]);

        tx.set_children(NodeId::ROOT, &[sibling_text, outer_size, static_size]);
        tx.commit_into(&mut changes);
        (
            outer_leaf,
            inner_text,
            rel_abs,
            inner_leaf,
            inner_cq_leaf,
            inner_overlay,
            scroll_child,
            static_leaf,
            maybe_escape,
        )
    };

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_full_parity(&store, &layout, &HashMap::new(), "boundary initial");
    assert_eq!(layout.boundary_pass_count(), 0);
    assert_eq!(layout.layout_of(inner_cq_leaf).unwrap().width, 150.0);

    // 1. Style edit inside `inner_size`: boundary fast-path runs, 0 text measures outside!
    let prev = snapshot_rects(&store, &layout);
    calls.store(0, Ordering::Relaxed);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(inner_leaf).height(Length::points(48.0));
    }));
    assert_eq!(layout.boundary_pass_count(), 1);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_full_parity(&store, &layout, &prev, "inner_size style edit");

    // 2. Text edit inside `outer_size`: boundary fast-path runs.
    let prev = snapshot_rects(&store, &layout);
    calls.store(0, Ordering::Relaxed);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<TextContent>(inner_text)
            .text("Inside boundary updated text");
    }));
    assert_eq!(layout.boundary_pass_count(), 2);
    assert!(calls.load(Ordering::Relaxed) >= 1);
    assert_full_parity(&store, &layout, &prev, "outer_size text edit");

    // 3. Contained OOF edit (`rel_abs` inside positioned `outer_size`): stays on boundary path.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(rel_abs).inset_top(Length::points(32.0));
    }));
    assert_eq!(layout.boundary_pass_count(), 3);
    assert_eq!(layout.changed_rects(), Some(&[rel_abs][..]));
    assert_full_parity(&store, &layout, &prev, "contained OOF edit");

    // 4. Simultaneous nested edit (inner + outer): collapses cleanly to `outer_size`.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(inner_leaf).height(Length::points(36.0));
        tx.edit::<Layout>(outer_leaf).height(Length::points(44.0));
    }));
    assert_eq!(layout.boundary_pass_count(), 4);
    assert_full_parity(&store, &layout, &prev, "nested simultaneous edit");

    // 5. Hoisted overlay edit inside `inner_size`: falls back to full-root pass.
    let prev = snapshot_rects(&store, &layout);
    let bp = layout.boundary_pass_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(inner_overlay).inset_left(Length::points(90.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp);
    assert_full_parity(&store, &layout, &prev, "hoisted overlay edit");

    // 6. Scroll child edit inside `outer_size`: stays on boundary path.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(scroll_child).height(Length::points(320.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp + 1);
    assert_full_parity(&store, &layout, &prev, "scroll child edit");

    // 7. Dynamic OOF escape out of static `static_size`: detects escape & falls back cleanly.
    let prev = snapshot_rects(&store, &layout);
    let bp = layout.boundary_pass_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(maybe_escape)
            .position(Position::Absolute)
            .inset_left(Length::points(15.0))
            .inset_top(Length::points(15.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp);
    assert_full_parity(&store, &layout, &prev, "dynamic OOF escape");

    // 8. Subsequent edit inside `static_size` while OOF escapes: stays on full pass.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(static_leaf).height(Length::points(50.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp);
    assert_full_parity(&store, &layout, &prev, "post-escape static_size edit");

    // 9. `capture_box_edges` enabled: bit-exact `box_edges` parity.
    layout.set_capture_box_edges(true);
    let prev = snapshot_rects(&store, &layout);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_full_parity(&store, &layout, &prev, "capture_box_edges initial");
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(scroll_child).height(Length::points(400.0));
    }));
    assert_full_parity(&store, &layout, &prev, "capture_box_edges scroll edit");
}

#[test]
fn subtree_scoped_propagate_inheritance_parity_and_visit_drop() {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    const BRANCHES: usize = 30;
    let mut branches = Vec::with_capacity(BRANCHES);
    let mut wrappers = Vec::with_capacity(BRANCHES);
    let mut texts = Vec::with_capacity(BRANCHES);
    let mut leaves = Vec::with_capacity(BRANCHES);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column);
        for b in 0..BRANCHES {
            let branch = make_box(&mut tx, 400.0, 40.0);
            let wrapper = tx.create();
            tx.edit::<Layout>(wrapper).display(Display::Contents);
            let mut wkids = Vec::with_capacity(8);
            for _ in 0..7 {
                wkids.push(make_box(&mut tx, 20.0, 20.0));
            }
            let txt = tx.create();
            tx.edit::<TextContent>(txt).text(&format!("Branch {b}"));
            wkids.push(txt);
            tx.set_children(wrapper, &wkids);
            tx.set_children(branch, &[wrapper]);
            branches.push(branch);
            wrappers.push(wrapper);
            texts.push(txt);
            leaves.push(wkids[0]);
        }
        tx.set_children(NodeId::ROOT, &branches);
        tx.commit_into(&mut changes);
    }

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(layout.full_inherit_walk_count(), 1);
    assert!(layout.inherit_nodes_visited() >= 300);

    // 1. Localized Typography edit on branch 5: subtree walk only (~10 nodes, 0 full walks).
    let prev = snapshot_rects(&store, &layout);
    let full_before = layout.full_inherit_walk_count();
    let visited_before = layout.inherit_nodes_visited();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Typography>(branches[5]).font_size(24.0);
    }));
    assert_eq!(layout.full_inherit_walk_count(), full_before);
    assert!(layout.inherit_nodes_visited() - visited_before <= 15);
    assert_full_parity(&store, &layout, &prev, "localized typo edit");

    // 2. Simultaneous localized Typography edit on branch 3 + unrelated TextContent edit on branch 20.
    let prev = snapshot_rects(&store, &layout);
    let full_before = layout.full_inherit_walk_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Typography>(branches[3]).font_size(28.0);
        tx.edit::<TextContent>(texts[20])
            .text("Branch 20 much longer updated paragraph text");
    }));
    assert_eq!(layout.full_inherit_walk_count(), full_before);
    assert_full_parity(&store, &layout, &prev, "typo + unrelated text edit");

    // 3. Localized RTL direction edit on branch 12.
    let prev = snapshot_rects(&store, &layout);
    let full_before = layout.full_inherit_walk_count();
    let visited_before = layout.inherit_nodes_visited();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(branches[12]).direction(Direction::Rtl);
    }));
    assert_eq!(layout.full_inherit_walk_count(), full_before);
    assert!(layout.inherit_nodes_visited() - visited_before <= 15);
    assert_full_parity(&store, &layout, &prev, "localized RTL edit");

    // 4. Child-list edit inside a `display: contents` wrapper: promotes to owning box parent.
    let prev = snapshot_rects(&store, &layout);
    let full_before = layout.full_inherit_walk_count();
    let visited_before = layout.inherit_nodes_visited();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        let extra = make_box(tx, 30.0, 20.0);
        tx.set_children(wrappers[7], &[leaves[7], extra, texts[7]]);
    }));
    assert_eq!(layout.full_inherit_walk_count(), full_before);
    assert!(layout.inherit_nodes_visited() - visited_before <= 15);
    assert_full_parity(&store, &layout, &prev, "contents child edit");

    // 5. > 16 distinct dirty roots falls back cleanly to a full walk.
    let prev = snapshot_rects(&store, &layout);
    let full_before = layout.full_inherit_walk_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        for &br in &branches[0..20] {
            tx.edit::<Typography>(br).font_size(18.0);
        }
    }));
    assert_eq!(layout.full_inherit_walk_count(), full_before + 1);
    assert_full_parity(&store, &layout, &prev, "overflow fallback");
}

#[test]
fn responsive_zero_to_one_media_contents_overlay_and_inline_typo() {
    // 1. 0 -> 1 with `@media { display: contents }` + InlineSize-only has 0 B boundary_records.
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let (inline_c, wrap, a, b, ov_host, ov, para, span) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
        let inline_c = make_box(&mut tx, 400.0, 100.0);
        tx.edit::<Layout>(inline_c).container_type(ContainerType::InlineSize);
        let wrap = make_box(&mut tx, 200.0, 80.0);
        tx.edit::<Layout>(wrap).flex_direction(FlexDirection::Column);
        let a = make_box(&mut tx, 50.0, 20.0);
        let b = make_box(&mut tx, 50.0, 20.0);
        tx.set_children(wrap, &[a, b]);
        let ov_host = make_box(&mut tx, 100.0, 40.0);
        let ov = make_box(&mut tx, 120.0, 60.0);
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.set_children(ov_host, &[ov]);
        let para = tx.create();
        tx.edit::<TextContent>(para);
        let span = tx.create();
        tx.edit::<TextContent>(span).text("Inline responsive span");
        tx.set_children(para, &[span]);
        tx.set_children(inline_c, &[wrap, ov_host, para]);
        tx.set_children(NodeId::ROOT, &[inline_c]);
        tx.commit_into(&mut changes);
        (inline_c, wrap, a, b, ov_host, ov, para, span)
    };
    assert!(store.is_inline_context_root(para) && store.is_inline(span));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(layout.responsive_node_count(), 0);
    assert!(!layout.has_boundary_records(), "InlineSize-only tree allocates 0 boundary slots");
    assert_eq!(layout.top_layer().hoisted(), &[ov]);

    // Transition 0 -> 1: `@media (min-width: 500) { display: contents }` on `wrap` flattens `a, b`
    // directly into `inline_c` on the very same commit!
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        let mut p = RowPatch::new();
        p.set(Layout::DISPLAY, Display::Contents);
        tx.edit::<Responsive>(wrap).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(500)),
            p,
        )])));
    }));
    assert_full_parity(&store, &layout, &prev, "0->1 media display:contents");

    // Inline span `Responsive` typography edit marks owning `para` dirty immediately.
    let h_before = layout.layout_of(para).unwrap().height;
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        let mut p = RowPatch::new();
        p.set(Typography::FONT_SIZE, 48.0);
        tx.edit::<Responsive>(span).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(500)),
            p,
        )])));
    }));
    assert!(layout.layout_of(para).unwrap().height > h_before);
    assert_full_parity(&store, &layout, &prev, "inline span media typography");

    // `@media { display: none }` on `ov_host` un-hoists `ov` immediately on the same commit.
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        let mut p = RowPatch::new();
        p.set(Layout::DISPLAY, Display::None);
        tx.edit::<Responsive>(ov_host).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(500)),
            p,
        )])));
    }));
    assert!(layout.top_layer().hoisted().is_empty(), "ov must un-hoist immediately");
    assert_full_parity(&store, &layout, &prev, "media display:none un-hoist");
    let _ = (inline_c, a, b);
}

#[test]
fn boundary_envs_changed_with_open_overlay_and_panic_unwind_retry() {
    struct PanicOnceMeasurer(Arc<AtomicUsize>);
    impl TextMeasurer for PanicOnceMeasurer {
        fn measure(
            &self,
            text: &str,
            style: &nativeview_layout::TextStyle<&str>,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            HeuristicTextMeasurer.measure(text, style, max_width)
        }

        fn measure_paragraph(
            &self,
            paragraph: &nativeview_abi::NvTextParagraphView,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                std::panic::panic_any("simulated host TextMeasurer unwind during boundary pass");
            }
            HeuristicTextMeasurer.measure_paragraph(paragraph, max_width)
        }
    }

    let mut store = new_store();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let (push_box, nested_c, ov, para, span) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
        let outer = make_box(&mut tx, 600.0, 300.0);
        tx.edit::<Layout>(outer)
            .container_type(ContainerType::Size)
            .flex_direction(FlexDirection::Row);
        let push_box = make_box(&mut tx, 100.0, 100.0);
        let nested_c = tx.create();
        tx.edit::<Layout>(nested_c)
            .container_type(ContainerType::InlineSize)
            .flex_grow(1.0)
            .height(Length::points(100.0));
        let ov = make_box(&mut tx, 120.0, 60.0);
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        // Overlay hides itself when `nested_c` shrinks below 300px, forcing a legitimate
        // `top_layer_rerun` after the boundary pass detects `envs_changed`!
        let mut hide = RowPatch::new();
        hide.set(Layout::DISPLAY, Display::None);
        tx.edit::<Responsive>(ov)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::container(ContainerQuery::max_width(299)),
                hide,
            )])));
        let para = tx.create();
        tx.edit::<TextContent>(para);
        let span = tx.create();
        tx.edit::<TextContent>(span).text("Boundary rich text");
        tx.set_children(para, &[span]);
        tx.set_children(nested_c, &[ov, para]);
        tx.set_children(outer, &[push_box, nested_c]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (push_box, nested_c, ov, para, span)
    };
    assert!(store.is_inline_context_root(para) && store.is_inline(span));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    assert_eq!(layout.top_layer().hoisted(), &[ov]);

    // 1. Inline-only child edit inside `para` preserves boundary fast-path (Fix #10)!
    let bp = layout.boundary_pass_count();
    let prev = snapshot_rects(&store, &layout);
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        let extra = tx.create();
        tx.edit::<TextContent>(extra).text(" more");
        tx.set_children(para, &[span, extra]);
    }));
    assert_eq!(layout.boundary_pass_count(), bp + 1, "inline children edit stays on boundary path");
    assert_full_parity(&store, &layout, &prev, "inline children inside boundary");

    // 2. Growing `push_box` shrinks `nested_c` from 500 -> 200 inside `outer`: `envs_changed`
    //    flips `ov`'s `@container { display: none }`, triggering clean fallback without debug_assert!
    let bp = layout.boundary_pass_count();
    assert!(commit_and_layout(&mut store, &mut changes, &mut layout, |tx| {
        tx.edit::<Layout>(push_box).width(Length::points(400.0));
    }));
    assert_eq!(layout.boundary_pass_count(), bp, "fallback pass must not increment boundary_passes");
    assert!(layout.top_layer().hoisted().is_empty());
    assert_eq!(layout.changed_rects(), None, "top_layer_rerun signals None (full scan)");
    let mut fresh = TaffyStoreLayout::new();
    fresh.invalidate_all(&store);
    assert!(fresh.compute_layout(&store, NodeId::ROOT, VP));
    for idx in 0..store.capacity() {
        if let Some(id) = store.id_at(idx)
            && !store.is_inline(id)
        {
            assert!(same_rect_bits(layout.layout_of(id), fresh.layout_of(id)), "{id:?}");
        }
    }

    // 3. Panic/unwind during a boundary pass leaves engine dirty and recovers cleanly on retry.
    let panic_gate = Arc::new(AtomicUsize::new(1));
    layout.set_text_measurer(Arc::new(PanicOnceMeasurer(Arc::clone(&panic_gate))));
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    panic_gate.store(0, Ordering::Relaxed);
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(span).text("Trigger unwind inside boundary");
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        layout.compute_layout(&store, NodeId::ROOT, VP)
    }));
    assert!(unwound.is_err(), "expected measurer panic during boundary pass");
    // Retry succeeds cleanly and matches fresh full layout bit-for-bit.
    assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
    let mut fresh = TaffyStoreLayout::new();
    fresh.invalidate_all(&store);
    assert!(fresh.compute_layout(&store, NodeId::ROOT, VP));
    for idx in 0..store.capacity() {
        if let Some(id) = store.id_at(idx)
            && !store.is_inline(id)
        {
            assert!(same_rect_bits(layout.layout_of(id), fresh.layout_of(id)), "{id:?}");
        }
    }
    let _ = nested_c;
}
