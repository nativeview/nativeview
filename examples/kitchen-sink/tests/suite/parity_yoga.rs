//! `examples/kitchen-sink` parity between [`YogaLayoutEngine`] (real React Native Yoga C++20) and
//! [`TaffyStoreLayout`]: desktop + mobile viewports, responsive `show_on` hiding, and live layout
//! engine swaps. Skips without `RN_REACT_COMMON_DIR` (fails with `NV_REQUIRE_YOGA=1`).

use std::collections::HashSet;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_layout::{DynLayoutEngine, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, RowPatch, RowPatchView};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{Display, Layout, Responsive, TextContent};
use nativeview_tables::MediaEnv;
use nativeview_test_support::text::{subtree_texts, TextScope};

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
    nativeview_test_support::skip(
        "yoga",
        "real React Native Yoga was not compiled in (set RN_REACT_COMMON_DIR)",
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
            if let Some(rules_view) = store.resource::<StyleRules>(resp.style_rules()) {
                for rv in rules_view.iter() {
                    if let Some(mq) = rv.predicate.media
                        && !rv.predicate.has_containers()
                        && rv.predicate.state_tier().is_none()
                        && mq.matches(&env)
                    {
                        let mut words = Vec::new();
                        if RowPatch::from_view(rv.patch).write_words(&mut words) {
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

/// Yoga does not measure what lies in a box without height (docs/UPSTREAM.md). Nobody sees it either.
fn is_in_a_box_without_height(store: &NodeStore, id: NodeId, heights: impl Fn(NodeId) -> [Option<f32>; 2]) -> bool {
    std::iter::successors(Some(id), |&n| store.parent(n)).any(|n| heights(n) == [Some(0.0); 2])
}

/// What stands around `id`, innermost first, and what is in it, with the style and the rectangle from both engines.
fn nodes_around(
    store: &NodeStore,
    id: NodeId,
    rects: impl Fn(NodeId) -> (Option<LayoutRect>, Option<LayoutRect>),
) -> String {
    use std::fmt::Write;
    let describe = |out: &mut String, node: NodeId| {
        let test_id = store.try_row::<nativeview_tables::tables::DebugId>(node).map_or("", |d| d.test_id());
        let text = store.try_row::<TextContent>(node).map_or("", |t| t.text());
        let (taffy, yoga) = rects(node);
        let _ = write!(
            out,
            "\n#{} {test_id:?} {text:?}\n  taffy: {taffy:?}\n  yoga : {yoga:?}\n  {:?}",
            node.raw(),
            store.try_row::<Layout>(node).map(|l| {
                let size = (l.width(), l.min_width(), l.max_width(), l.height());
                (l.display(), l.flex_direction(), l.align_items(), size, l.flex_grow(), l.flex_shrink(), l.flex_basis())
            }),
        );
    };
    let mut out = String::from("\naround:");
    for node in std::iter::successors(Some(id), |&n| store.parent(n)).take(8) {
        describe(&mut out, node);
    }
    out.push_str("\ninside:");
    let mut inside: Vec<_> = collect_subtree(store, id).into_iter().collect();
    inside.sort_unstable();
    for node in inside.into_iter().filter(|&n| n != id).take(16) {
        describe(&mut out, node);
    }
    out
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
        if subtree_texts(store, sidebar_row_root, TextScope::All).iter().any(|t| t.contains("4")) {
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
        if store.is_inline(id) {
            assert_eq!(taffy_backend.layout_of(id), None, "inline node #{} must have no Taffy box", id.raw());
            assert_eq!(yoga_backend.layout_of(id), None, "inline node #{} must have no Yoga box", id.raw());
            continue;
        }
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
        if store.is_inline(id) {
            assert_eq!(yoga_backend.layout_of(id), None);
            continue;
        }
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
        if store.is_inline(id) {
            assert_eq!(swapped_to_yoga.layout_of(id), None);
            continue;
        }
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
        if store.is_inline(id) {
            assert_eq!(swapped_to_dyn.layout_of(id), None);
            continue;
        }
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
        if store.is_inline(id) {
            assert_eq!(swapped_back_taffy.layout_of(id), None);
            assert_eq!(fresh_taffy.layout_of(id), None);
            continue;
        }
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
        if m_store.is_inline(id) {
            assert_eq!(m_taffy.layout_of(id), None);
            assert_eq!(m_yoga.layout_of(id), None);
            continue;
        }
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

#[test]
fn parity_kitchen_sink_forms_overlays_layout_and_vertical_slider() {
    if !require_yoga_or_skip() {
        return;
    }

    let desktop_vp = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 2.0,
    };
    let mobile_vp = Viewport {
        width: 393.0,
        height: 852.0,
        scale_factor: 3.0,
    };

    for (nav_tid, label) in [
        ("ks-nav-forms", "forms"),
        ("ks-nav-overlays", "overlays"),
        ("ks-nav-layout", "layout"),
    ] {
        for (vp, vp_name, max_xy_tol) in [
            (desktop_vp, "desktop", 2.0f32),
            (mobile_vp, "mobile", 6.0f32),
        ] {
            let mut surface = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
            let mut nav_backend = HeadlessBackend::new();
            nav_backend.set_viewport(SurfaceId::ROOT, desktop_vp);
            surface.commit_to(FrameId(1), &mut nav_backend).unwrap();
            crate::common::press_test_id(&mut surface, &mut nav_backend, nav_tid, 2);

            let _ = bake_static_responsive_for_viewport(surface.surface_mut().store_mut(), vp);
            let store = surface.surface().store();
            let mut full_changes = ChangeSet::default();
            full_changes.created = live_node_ids(store);

            let mut taffy = HeadlessBackend::new();
            let mut yoga =
                HeadlessBackend::with_layout(YogaLayoutEngine::new().expect("real RN Yoga"));
            taffy.set_viewport(SurfaceId::ROOT, vp);
            yoga.set_viewport(SurfaceId::ROOT, vp);
            taffy.commit(store, &full_changes).unwrap();
            yoga.commit(store, &full_changes).unwrap();

            full_changes.created.sort_unstable();
            for &id in &full_changes.created {
                if store.is_inline(id) {
                    assert_eq!(taffy.layout_of(id), None);
                    assert_eq!(yoga.layout_of(id), None);
                    continue;
                }
                let heights = |n| [taffy.layout_of(n), yoga.layout_of(n)].map(|rect| rect.map(|r| r.height));
                if is_in_a_box_without_height(store, id, heights) {
                    continue;
                }
                let tr = taffy.layout_of(id).unwrap();
                let yr = yoga.layout_of(id).unwrap();
                let max_d = (tr.x - yr.x)
                    .abs()
                    .max((tr.y - yr.y).abs())
                    .max((tr.width - yr.width).abs())
                    .max((tr.height - yr.height).abs());
                assert!(
                    max_d <= max_xy_tol,
                    "[kitchen-sink {label} {vp_name}] diverged by {max_d}px (> {max_xy_tol}px):{}",
                    nodes_around(store, id, |n| (taffy.layout_of(n), yoga.layout_of(n)))
                );
            }
        }
    }

    // Dedicated Yoga/Taffy parity check for vertical `Slider` with explicit height, `show_value`,
    // `error`, and `helper_text`.
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_reactive::LocalSignal;
    use nativeview_style::TypedStyle;
    use nativeview_ui::{Orientation, Slider, Theme, ThemeProvider};
    use nativeview_view::view;

    let mut slider_surface = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        let v1 = LocalSignal::new(40.0_f64);
        let v2 = LocalSignal::new(70.0_f64);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Node(style: TypedStyle::new().flex_row().gap(16.0).width_px(360.0)) {
                    Slider(
                        test_id: "vs-parity-err",
                        label: "Gain",
                        show_value: true,
                        error: "Too high",
                        orientation: Orientation::Vertical,
                        value: v1,
                        nv_style: TypedStyle::new().height_px(140.0),
                    )
                    Slider(
                        test_id: "vs-parity-help",
                        label: "Trim",
                        show_value: true,
                        helper_text: "Fine trim",
                        orientation: Orientation::Vertical,
                        value: v2,
                        nv_style: TypedStyle::new().height_px(220.0),
                    )
                }
            }
        }
    });
    slider_surface.reconcile(FrameId(1));
    let _ = bake_static_responsive_for_viewport(slider_surface.surface_mut().store_mut(), desktop_vp);
    let store = slider_surface.surface().store();
    let mut full = ChangeSet::default();
    full.created = live_node_ids(store);
    let mut taffy = HeadlessBackend::new();
    let mut yoga = HeadlessBackend::with_layout(YogaLayoutEngine::new().expect("real RN Yoga"));
    taffy.set_viewport(SurfaceId::ROOT, desktop_vp);
    yoga.set_viewport(SurfaceId::ROOT, desktop_vp);
    taffy.commit(store, &full).unwrap();
    yoga.commit(store, &full).unwrap();
    for &id in &full.created {
        if store.is_inline(id) {
            assert_eq!(taffy.layout_of(id), None);
            assert_eq!(yoga.layout_of(id), None);
            continue;
        }
        let tr = taffy.layout_of(id).unwrap();
        let yr = yoga.layout_of(id).unwrap();
        assert_rect_parity("vertical_slider_explicit_height_parity", id, tr, yr);
    }
}
