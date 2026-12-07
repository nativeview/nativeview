//! `examples/kitchen-sink` parity between [`YogaLayoutEngine`] (real React Native Yoga C++20) and
//! [`TaffyStoreLayout`]: desktop + mobile viewports, responsive `show_on` hiding, and live layout
//! engine swaps. Skips without `RN_REACT_COMMON_DIR` (fails with `NV_REQUIRE_YOGA=1`).

#![cfg(not(target_arch = "wasm32"))]

use std::collections::HashSet;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{DynLayoutEngine, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, RowPatch, RowPatchView};
use nativeview_tables::tables::{Display, Layout, Responsive, ResponsiveRules, TextContent};
use nativeview_tables::MediaEnv;

const PARITY_TOLERANCE_PX: f32 = 1.0;

fn assert_rect_parity(label: &str, id: NodeId, taffy: LayoutRect, yoga: LayoutRect) {
    assert!(
        (taffy.x - yoga.x).abs() <= PARITY_TOLERANCE_PX
            && (taffy.y - yoga.y).abs() <= PARITY_TOLERANCE_PX
            && (taffy.width - yoga.width).abs() <= PARITY_TOLERANCE_PX
            && (taffy.height - yoga.height).abs() <= PARITY_TOLERANCE_PX,
        "[{label}] node #{} diverged beyond {PARITY_TOLERANCE_PX}px:\n  taffy: {taffy:?}\n  yoga : {yoga:?}",
        id.raw()
    );
}

fn require_yoga_or_skip() -> bool {
    if YogaLayoutEngine::is_available() {
        return true;
    }
    assert!(
        std::env::var_os("NV_REQUIRE_YOGA").is_none(),
        "NV_REQUIRE_YOGA is set but real React Native Yoga was not compiled in (set RN_REACT_COMMON_DIR)"
    );
    false
}

fn collect_subtree(store: &NodeStore, root: NodeId) -> HashSet<NodeId> {
    let mut out = HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if out.insert(id) {
            stack.extend_from_slice(store.children(id));
        }
    }
    out
}

fn subtree_contains_text(store: &NodeStore, root: NodeId, needle: &str) -> bool {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains(needle))
        {
            return true;
        }
        stack.extend_from_slice(store.children(id));
    }
    false
}

fn live_node_ids(store: &NodeStore) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        out.push(id);
        stack.extend_from_slice(store.children(id));
    }
    out
}

/// Bakes viewport-evaluated `Responsive` (`show_on` + `ResponsiveRules`) into static `Layout`
/// rows and detaches `Responsive` so both `TaffyStoreLayout` (which evaluates `@media` /
/// `@container` natively) and `YogaLayoutEngine` (which intentionally ignores `Responsive`)
/// lay out the exact same resolved tree for `viewport`.
fn bake_static_responsive_for_viewport(store: &mut NodeStore, viewport: Viewport) -> ChangeSet {
    let env = MediaEnv {
        width_pt: viewport.width,
        height_pt: viewport.height,
        ..MediaEnv::default()
    };
    let ids = live_node_ids(store);
    let mut hidden = Vec::new();
    let mut patches = Vec::new();
    let mut with_responsive = Vec::new();
    for id in ids {
        if let Some(resp) = store.try_row::<Responsive>(id) {
            with_responsive.push(id);
            if resp.show_on().is_some_and(|mq| !mq.matches(&env)) {
                hidden.push(id);
            }
            if let Some(rules_view) = store.resource::<ResponsiveRules>(resp.rules()) {
                for (mq, pv) in rules_view.iter() {
                    if mq.matches(&env) {
                        let mut words = Vec::new();
                        if RowPatch::from_view(pv).write_words(&mut words) {
                            patches.push((id, words));
                        }
                    }
                }
            }
        }
    }
    let mut tx = store.tx();
    for (id, words) in &patches {
        if let Some(view) = RowPatchView::from_words(words) {
            tx.apply_row_patch(*id, view);
        }
    }
    for id in hidden {
        tx.edit::<Layout>(id).display(Display::None);
    }
    for id in with_responsive {
        tx.detach::<Responsive>(id);
    }
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    changes
}

#[test]
fn parity_examples_kitchen_sink_nodestore_and_live_swap() {
    if !require_yoga_or_skip() {
        return;
    }

    let viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 2.0,
    };

    let mut surface = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    surface.reconcile(FrameId(1));
    let _ = bake_static_responsive_for_viewport(surface.surface_mut().store_mut(), viewport);
    let store = surface.surface().store();
    let mut full_changes = ChangeSet::default();
    full_changes.created = live_node_ids(store);
    let changes = &full_changes;

    // Kitchen Sink mounts its 248px desktop sidebar (`ShowOn(min_width(900))`); lay out at
    // desktop width so the full tree (toolbar, sidebar, badges, scrollview, cards) matches reality.
    let mut taffy_backend = HeadlessBackend::new();
    taffy_backend.set_viewport(SurfaceId::ROOT, viewport);
    taffy_backend.commit(store, changes).unwrap();

    let mut yoga_backend =
        HeadlessBackend::with_layout(YogaLayoutEngine::new().expect("real RN Yoga available"));
    yoga_backend.set_viewport(SurfaceId::ROOT, viewport);
    yoga_backend.commit(store, changes).unwrap();

    let mut node_ids = live_node_ids(store);
    node_ids.sort_unstable();
    assert!(
        node_ids.len() >= 300,
        "expected full kitchen-sink UI tree (>= 300 nodes), found {} nodes",
        node_ids.len()
    );

    // Desktop 1280x800 @ 2x across all >= 300 kitchen-sink nodes (with zero app-code workarounds):
    // Yoga (`YGErrataNone`) omits CSS Flexbox §4.5 `min-width: auto = min-content` on overflowing
    // row items, causing at most a 1.5px shrink-ratio split strictly inside the single
    // `SidebarNavItem` row containing `"Motion, Graphics & Resilience"` + `Badge("4")`.
    // Every node outside that pinned row subtree MUST stay within `<= 1.0px`.
    let motion_text_id = node_ids
        .iter()
        .copied()
        .find(|&id| {
            store
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text().contains("Motion, Graphics & Resilience"))
        })
        .expect("expected SidebarNavItem text node in kitchen-sink");
    let mut sidebar_row_root = motion_text_id;
    while let Some(parent) = store.parent(sidebar_row_root) {
        sidebar_row_root = parent;
        if subtree_contains_text(store, sidebar_row_root, "4") {
            break;
        }
    }
    let pinned_sidebar_subtree = collect_subtree(store, sidebar_row_root);
    assert!(
        pinned_sidebar_subtree.len() >= 3 && pinned_sidebar_subtree.len() <= 10,
        "expected compact SidebarNavItem subtree, got {} nodes",
        pinned_sidebar_subtree.len()
    );

    let mut desktop_over_1px = 0usize;
    for &id in &node_ids {
        let tr = taffy_backend.layout_of(id).unwrap();
        let yr = yoga_backend.layout_of(id).unwrap();
        let max_d = (tr.x - yr.x)
            .abs()
            .max((tr.y - yr.y).abs())
            .max((tr.width - yr.width).abs())
            .max((tr.height - yr.height).abs());
        if max_d > PARITY_TOLERANCE_PX {
            desktop_over_1px += 1;
            assert!(
                pinned_sidebar_subtree.contains(&id),
                "[examples/kitchen-sink desktop] unexpected node #{} outside pinned SidebarNavItem subtree diverged by {max_d}px:\n  taffy: {tr:?}\n  yoga : {yr:?}",
                id.raw()
            );
            assert!(
                max_d <= 2.0,
                "[examples/kitchen-sink desktop] SidebarNavItem node #{} diverged by {max_d}px (> 2px CSS §4.5 bound):\n  taffy: {tr:?}\n  yoga : {yr:?}",
                id.raw()
            );
        }
    }
    assert!(
        desktop_over_1px <= pinned_sidebar_subtree.len(),
        "unexpected desktop divergences: {desktop_over_1px}"
    );

    // Mobile 393x852 @ 3x raw (unfiltered 248px desktop sidebar still open, squeezing two-column
    // cards down to ~13px content width): stress-tests that Yoga produces zero NaNs/collapses and
    // stays finite across all nodes even under extreme negative-space flex-shrink stress.
    let mobile_vp = Viewport {
        width: 393.0,
        height: 852.0,
        scale_factor: 3.0,
    };
    let empty = ChangeSet::default();
    taffy_backend.set_viewport(SurfaceId::ROOT, mobile_vp);
    yoga_backend.set_viewport(SurfaceId::ROOT, mobile_vp);
    taffy_backend.commit(store, &empty).unwrap();
    yoga_backend.commit(store, &empty).unwrap();
    for &id in &node_ids {
        let yr = yoga_backend.layout_of(id).unwrap();
        assert!(
            yr.x.is_finite()
                && yr.y.is_finite()
                && yr.width.is_finite()
                && yr.height.is_finite()
                && yr.width >= 0.0
                && yr.height >= 0.0,
            "mobile raw node #{} produced invalid rect: {yr:?}",
            id.raw()
        );
    }

    // Restore desktop viewport for live engine swap parity checks below.
    taffy_backend.set_viewport(SurfaceId::ROOT, viewport);
    yoga_backend.set_viewport(SurfaceId::ROOT, viewport);
    taffy_backend.commit(store, &empty).unwrap();
    yoga_backend.commit(store, &empty).unwrap();

    // Live swap Taffy -> Yoga -> Box<dyn StoreLayoutEngine> -> Taffy with EMPTY/incremental
    // ChangeSet (verifying full-tree seeding even without caller-synthesized `changes.created`!).
    let mut swapped_to_yoga: HeadlessBackend<YogaLayoutEngine> =
        taffy_backend.swap_layout_engine(YogaLayoutEngine::new().unwrap());
    let mut incremental_root_touch = ChangeSet::default();
    incremental_root_touch.touched.push(NodeId::ROOT);
    incremental_root_touch.effects.push(nativeview_store::effect::LAYOUT);
    swapped_to_yoga
        .commit(store, &incremental_root_touch)
        .unwrap();
    assert_eq!(swapped_to_yoga.layout_engine().name(), "yoga");
    for &id in &node_ids {
        let sr = swapped_to_yoga.layout_of(id).unwrap();
        let yr = yoga_backend.layout_of(id).unwrap();
        assert_rect_parity("kitchen_sink_after_incremental_swap_to_yoga", id, sr, yr);
    }

    let boxed_yoga: DynLayoutEngine = Box::new(YogaLayoutEngine::new().unwrap());
    let mut swapped_to_dyn: HeadlessBackend<DynLayoutEngine> =
        swapped_to_yoga.swap_layout_engine(boxed_yoga);
    swapped_to_dyn.commit(store, &empty).unwrap();
    assert_eq!(swapped_to_dyn.layout_engine().name(), "yoga");
    for &id in &node_ids {
        let dr = swapped_to_dyn.layout_of(id).unwrap();
        let yr = yoga_backend.layout_of(id).unwrap();
        assert_rect_parity("kitchen_sink_after_empty_swap_to_dyn_yoga", id, dr, yr);
    }

    let mut swapped_back_taffy: HeadlessBackend<TaffyStoreLayout> =
        swapped_to_dyn.swap_layout_engine(TaffyStoreLayout::new());
    swapped_back_taffy.commit(store, &empty).unwrap();
    let mut fresh_taffy = HeadlessBackend::new();
    fresh_taffy.set_viewport(SurfaceId::ROOT, viewport);
    fresh_taffy.commit(store, changes).unwrap();
    for &id in &node_ids {
        let tr = swapped_back_taffy.layout_of(id).unwrap();
        let fr = fresh_taffy.layout_of(id).unwrap();
        assert_rect_parity("kitchen_sink_after_swap_back_to_taffy", id, tr, fr);
    }

    let mut mobile_surface = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    mobile_surface.reconcile(nativeview_abi::FrameId(1));
    let desktop_only: Vec<NodeId> = live_node_ids(mobile_surface.surface().store())
        .into_iter()
        .filter(|&id| {
            mobile_surface
                .surface()
                .store()
                .try_row::<Responsive>(id)
                .and_then(|r| r.show_on())
                .is_some_and(|mq| mq.min_width_opt().is_some_and(|min_w| (min_w as f32) > mobile_vp.width))
        })
        .collect();
    assert!(!desktop_only.is_empty(), "expected desktop-only ShowOn nodes in kitchen-sink");
    let _ = bake_static_responsive_for_viewport(mobile_surface.surface_mut().store_mut(), mobile_vp);
    let m_store = mobile_surface.surface().store();
    let mut m_full = ChangeSet::default();
    m_full.created = live_node_ids(m_store);
    let mut m_taffy = HeadlessBackend::new();
    let mut m_yoga = HeadlessBackend::with_layout(YogaLayoutEngine::new().unwrap());
    m_taffy.set_viewport(SurfaceId::ROOT, mobile_vp);
    m_yoga.set_viewport(SurfaceId::ROOT, mobile_vp);
    m_taffy.commit(m_store, &m_full).unwrap();
    m_yoga.commit(m_store, &m_full).unwrap();
    // Mobile 393x852 @ 3x with responsive `ShowOn` & `@media` rules baked (real mobile shell):
    // every node stays within `<= 2.0px` vertical 3x pixel-grid rounding and `<= 1.0px` height;
    // any horizontal CSS §9.7 shrink divergence stays `<= 6.0px` on at most a few flex items.
    let mut mobile_resp_over_1px = 0usize;
    for &id in &m_full.created {
        let tr = m_taffy.layout_of(id).unwrap();
        let yr = m_yoga.layout_of(id).unwrap();
        let dx = (tr.x - yr.x).abs();
        let dy = (tr.y - yr.y).abs();
        let dw = (tr.width - yr.width).abs();
        let dh = (tr.height - yr.height).abs();
        assert!(
            dy <= 2.0 && dh <= PARITY_TOLERANCE_PX,
            "[examples/kitchen-sink mobile responsive] node #{} diverged vertically (dy={dy}px dh={dh}px):\n  taffy: {tr:?}\n  yoga : {yr:?}",
            id.raw()
        );
        let horiz_d = dx.max(dw);
        if horiz_d > PARITY_TOLERANCE_PX {
            mobile_resp_over_1px += 1;
            assert!(
                horiz_d <= 6.0,
                "[examples/kitchen-sink mobile responsive] node #{} diverged beyond CSS §9.7 horizontal shrink bound ({horiz_d}px):\n  taffy: {tr:?}\n  yoga : {yr:?}",
                id.raw()
            );
        }
    }
    assert!(
        mobile_resp_over_1px <= 16,
        "unexpected mobile responsive horizontal divergences > 1px: {mobile_resp_over_1px}"
    );
}
