//! Runtime top-layer overlay publication tests (ABI v12):
//! - `NvSceneView::overlays` publishes open overlays in back-to-front order with exact viewport
//!   bounds, typed flags (`MODAL`, `BACKDROP_SCRIM`, `LIGHT_DISMISS`, `CLOSE_ON_ESCAPE`), `layer`
//!   and the scene's `backdrop_color`.
//! - `NvSceneView::facts` holds exactly one entry per registered `SceneFact`, in `ALL` order:
//!   `top_layer_states` is the `TopLayerIndex` column, zero-copy (`HOISTED` open roots, `HIDDEN`
//!   closed roots, covering every store slot even when nodes are created without an overlay
//!   change); `close_target` / `topmost_modal` are the scene's own answers.
//! - Scroll-before-overlay ordering: `scroll_by` and viewport `resize` immediately re-reconcile
//!   anchored overlays and republish updated `NvOverlayItem` coordinates.
//! - `SceneDelta` emits root-relative `local` geometry for open overlays with zero false
//!   `moved_indices` churn on steady-state frames.

mod zero_alloc;

use nativeview_abi::{
    ColorRgba, NvOverlayFlags, NvOverlayItem, NvOverlayLayer, SceneFact, SceneFactShape,
    NV_TOP_LAYER_STATE_HIDDEN, NV_TOP_LAYER_STATE_HOISTED, NV_TOP_LAYER_STATE_NONE,
};
use nativeview_engine::Viewport;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement, Scroll, Visual,
};
use nativeview_store::wire::WireEncoder;

fn read_overlays(rt: &SurfaceRuntime) -> (u64, Vec<NvOverlayItem>, Vec<u32>) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    let overlays = if v.overlay_count == 0 {
        assert!(v.overlays.is_null());
        Vec::new()
    } else {
        assert!(!v.overlays.is_null());
        // SAFETY: reader lock held; runtime guarantees `overlay_count` valid items.
        unsafe { std::slice::from_raw_parts(v.overlays, v.overlay_count as usize) }.to_vec()
    };
    let moved = if v.moved_count == 0 {
        Vec::new()
    } else {
        // SAFETY: reader lock held; runtime guarantees `moved_count` valid indices.
        unsafe { std::slice::from_raw_parts(v.moved_indices, v.moved_count as usize) }.to_vec()
    };
    (v.frame_id, overlays, moved)
}

/// The published scene facts, decoded.
struct Facts {
    states: Vec<u8>,
    close_target: u32,
    topmost_modal: u32,
}

/// Reads `NvSceneView::facts`, asserting its table shape: one entry per `SceneFact::ALL` in
/// order, each with the fact's stride and `node_capacity` (per node) or `1` (scalar) elements.
fn read_facts(rt: &SurfaceRuntime) -> Facts {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    assert_eq!(v.fact_count as usize, SceneFact::ALL.len());
    assert!(v.node_capacity > 0 && !v.facts.is_null());
    // SAFETY: reader lock held; runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let ids: Vec<u64> = table.iter().map(|e| e.fact_id.0).collect();
    assert_eq!(ids, SceneFact::ALL.map(SceneFact::id), "one entry per fact, in registry order");
    // The Rust reader validates each entry's stride and per-shape count like every host reader.
    let facts = guard.facts().expect("valid fact table");
    let bytes = |fact: SceneFact| facts.bytes(fact).to_vec();
    let scalar = |fact| u32::from_le_bytes(bytes(fact).try_into().expect("u32"));
    Facts {
        states: bytes(SceneFact::TopLayerStates),
        close_target: scalar(SceneFact::CloseTarget),
        topmost_modal: scalar(SceneFact::TopmostModal),
    }
}

#[test]
fn runtime_publishes_overlays_tracks_scroll_and_resize_and_keeps_delta_stable() {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .build();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (scroller, anchor, pop, dlg) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        let spacer = tx.create();
        let anchor = tx.create();
        let pop = tx.create();
        let dlg = tx.create();

        tx.edit::<Layout>(scroller)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Scroll>(scroller);

        tx.edit::<Layout>(spacer)
            .width(Length::points(280.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(anchor)
            .width(Length::points(100.0))
            .height(Length::points(32.0))
            .flex_shrink(0.0);
        tx.edit::<DebugId>(anchor).id("btn-anchor");

        let filler = tx.create();
        tx.edit::<Layout>(filler)
            .width(Length::points(280.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(pop)
            .width(Length::points(180.0))
            .height(Length::points(80.0));
        tx.edit::<Overlay>(pop)
            .layer(OverlayLayer::Popover)
            .anchor_id("btn-anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(8.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::LIGHT_DISMISS);

        tx.edit::<Layout>(dlg)
            .width(Length::percent(50.0)) // 400px at 800w, 500px at 1000w
            .height(Length::points(160.0));
        tx.edit::<Overlay>(dlg)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM | OverlayFlags::CLOSE_ON_ESCAPE)
            .backdrop_color(nativeview_store::Rgba::new(1, 2, 3, 200));

        tx.set_children(scroller, &[spacer, anchor, pop, dlg, filler]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, anchor, pop, dlg)
    };
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nv02(&buf).expect("submit");

    let (_, ovs0, _) = read_overlays(&rt);
    assert_eq!(ovs0.len(), 2);
    // Modal layer (2) vs Popover layer (1): Popover sorts below Modal in back-to-front order!
    assert_eq!(ovs0[0].node_id, pop);
    assert_eq!(ovs0[0].layer, NvOverlayLayer::POPOVER);
    assert_eq!(ovs0[0].flags, NvOverlayFlags::LIGHT_DISMISS);
    assert_eq!(ovs0[0].backdrop_color, ColorRgba::rgba(15, 23, 42, 140).to_u32(), "table default scrim");
    assert!((ovs0[0].y - 140.0).abs() < 0.5, "below anchor (100 + 32 + 8 = 140): {:?}", ovs0[0]);
    assert_eq!(ovs0[0].anchor_node_id, anchor, "resolved anchor published");

    assert_eq!(ovs0[1].node_id, dlg);
    assert_eq!(ovs0[1].layer, NvOverlayLayer::MODAL);
    assert_eq!(
        ovs0[1].flags,
        NvOverlayFlags::MODAL | NvOverlayFlags::BACKDROP_SCRIM | NvOverlayFlags::CLOSE_ON_ESCAPE
    );
    assert_eq!(ovs0[1].backdrop_color, ColorRgba::rgba(1, 2, 3, 200).to_u32());
    assert!(ovs0[1].anchor_node_id.is_null(), "unanchored modal publishes 0");

    let facts = read_facts(&rt);
    assert_eq!(facts.close_target, dlg.raw(), "the escapable modal owns the close request");
    assert_eq!(facts.topmost_modal, dlg.raw());
    let states = facts.states;
    assert_eq!(states[pop.index()], NV_TOP_LAYER_STATE_HOISTED);
    assert_eq!(states[dlg.index()], NV_TOP_LAYER_STATE_HOISTED);
    assert_eq!(states[scroller.index()], NV_TOP_LAYER_STATE_NONE);
    assert_eq!(
        states.iter().filter(|&&s| s != NV_TOP_LAYER_STATE_NONE).count(),
        2,
        "only the two overlay roots carry a state: {states:?}"
    );
    assert!((ovs0[1].width - 400.0).abs() < 0.5);
    assert!((ovs0[1].x - 200.0).abs() < 0.5);

    // Steady-state unrelated commit must produce zero false `moved_indices` for open overlays!
    {
        let mut tx = store.tx();
        tx.edit::<DebugId>(scroller).test_id("main-scroll");
        tx.commit_into(&mut changes);
    }
    buf.clear();
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nv02(&buf).expect("noop geometry submit");
    let (_, _, moved) = read_overlays(&rt);
    assert!(
        !moved.contains(&(pop.index() as u32)) && !moved.contains(&(dlg.index() as u32)),
        "open overlays must not churn moved_indices on unrelated edits: {moved:?}"
    );

    // Scroll `scroller` by +50px -> tick republishes anchored popover shifted up by 50px!
    let (_, sy) = rt.scroll_by(scroller, 0.0, 50.0).expect("scroll_by");
    assert!((sy - 50.0).abs() < 0.5);
    assert!(rt.tick(0.0).expect("tick after scroll"));
    let (_, ovs1, _) = read_overlays(&rt);
    assert!(
        (ovs1[0].y - 90.0).abs() < 0.5,
        "anchored popover must shift up 50px on scroll (140 -> 90), got {:?}",
        ovs1[0]
    );

    // Resize viewport to 1000x700 -> tick republishes modal width (50% = 500px) re-centered at x=250!
    assert!(rt
        .set_viewport(Viewport {
            width: 1000.0,
            height: 700.0,
            scale_factor: 1.0,
        })
        .expect("set_viewport"));
    assert!(rt.tick(0.0).expect("tick after resize"));
    let (_, ovs2, _) = read_overlays(&rt);
    assert!(
        (ovs2[1].width - 500.0).abs() < 0.5 && (ovs2[1].x - 250.0).abs() < 0.5,
        "modal must resize and re-center on viewport resize: {:?}",
        ovs2[1]
    );

    // Closing the dialog publishes it HIDDEN (hosts keep its subtree, hidden) and drops its item.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(dlg).options(OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    buf.clear();
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nv02(&buf).expect("close submit");
    let (_, ovs3, _) = read_overlays(&rt);
    assert_eq!(ovs3.len(), 1);
    let facts = read_facts(&rt);
    assert_eq!(facts.close_target, 0, "a light-dismiss-only popover owns no close request");
    assert_eq!(facts.topmost_modal, 0, "no open modal, nothing inert");
    let states = facts.states;
    assert_eq!(states[dlg.index()], NV_TOP_LAYER_STATE_HIDDEN);
    assert_eq!(states[pop.index()], NV_TOP_LAYER_STATE_HOISTED);

    // Growing the store with plain nodes (no overlay change, no index recompute) still publishes
    // `node_capacity` readable state bytes.
    let before = read_facts(&rt).states.len();
    {
        let mut tx = store.tx();
        let mut kids = vec![];
        for _ in 0..(before * 2) {
            let n = tx.create();
            tx.edit::<Layout>(n).width(Length::points(1.0)).height(Length::points(1.0));
            kids.push(n);
        }
        let extra = tx.create();
        tx.set_children(extra, &kids);
        tx.set_children(NodeId::ROOT, &[scroller, extra]);
        tx.commit_into(&mut changes);
    }
    buf.clear();
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nv02(&buf).expect("grow submit");
    let grown = read_facts(&rt).states;
    assert!(grown.len() > before * 2, "capacity grew: {} -> {}", before, grown.len());
    assert_eq!(grown[dlg.index()], NV_TOP_LAYER_STATE_HIDDEN);
    assert_eq!(grown[pop.index()], NV_TOP_LAYER_STATE_HOISTED);
    assert!(grown[before..].iter().all(|&s| s == NV_TOP_LAYER_STATE_NONE));
}

#[test]
fn a_never_published_view_still_carries_every_fact() {
    let rt = RuntimeBuilder::new().build();
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    assert_eq!((v.node_capacity, v.fact_count as usize), (0, SceneFact::ALL.len()));
    // SAFETY: reader lock held; runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    for (e, fact) in table.iter().zip(SceneFact::ALL) {
        let count = match fact.shape() {
            SceneFactShape::PerNode => 0,
            SceneFactShape::Scalar => 1,
        };
        assert_eq!((e.fact_id.0, e.stride, e.count), (fact.id(), fact.elem().stride(), count), "{fact:?}");
        if count == 1 {
            // SAFETY: a scalar fact borrows 4 bytes of the runtime's fact box.
            assert_eq!(unsafe { e.data.cast::<u32>().read_unaligned() }, 0, "{fact:?} is none");
        }
    }
}

/// `(x, y, width, height)` of `node` in the published frame.
fn published_rect(rt: &SurfaceRuntime, node: NodeId) -> (f32, f32, f32, f32) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    assert!(node.index() < v.node_capacity as usize && !v.rects.is_null());
    // SAFETY: reader lock held; the runtime guarantees `node_capacity` rects.
    let rect = unsafe { std::slice::from_raw_parts(v.rects, v.node_capacity as usize) }[node.index()];
    (rect.x, rect.y, rect.width, rect.height)
}

/// A menu that gets another size while a page scrolls, without any change of the app, is published with its contents.
#[test]
fn the_contents_of_a_menu_are_published_as_large_as_the_menu() {
    const WINDOW: f32 = 300.0;
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: WINDOW, height: WINDOW, scale_factor: 1.0 })
        .build();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (page, anchor, menu, list, row) = {
        let mut tx = store.tx();
        let [page, spacer, anchor, filler, menu, list, row] = core::array::from_fn(|_| tx.create());
        tx.edit::<Layout>(page)
            .width(Length::points(WINDOW))
            .height(Length::points(WINDOW))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(page).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(page);
        for (node, width, height) in [(spacer, 10.0, 200.0), (anchor, 252.0, 36.0), (filler, 10.0, 600.0)] {
            tx.edit::<Layout>(node).width(Length::points(width)).height(Length::points(height)).flex_shrink(0.0);
        }
        tx.edit::<DebugId>(anchor).id("stage");
        tx.edit::<Layout>(menu).flex_direction(FlexDirection::Column);
        tx.edit::<Overlay>(menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("stage")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .viewport_padding_px(8.0)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE);
        tx.edit::<Layout>(list).flex_direction(FlexDirection::Column).min_height(Length::points(0.0));
        tx.edit::<Visual>(list).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(list);
        tx.edit::<Layout>(row).min_width(Length::points(232.0)).height(Length::points(128.0)).flex_shrink(0.0);
        tx.set_children(list, &[row]);
        tx.set_children(menu, &[list]);
        tx.set_children(page, &[spacer, anchor, filler]);
        tx.set_children(NodeId::ROOT, &[page, menu]);
        tx.commit_into(&mut changes);
        (page, anchor, menu, list, row)
    };
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nv02(&buf).expect("submit");

    // The painted menu, the list in it, and the row in the list have the width of the anchor, and the room there is.
    let check = |rt: &SurfaceRuntime, y: f32, height: f32| {
        let (_, overlays, moved) = read_overlays(rt);
        let [overlay] = overlays[..] else { panic!("one overlay: {overlays:?}") };
        assert_eq!((overlay.node_id, overlay.y, overlay.width, overlay.height), (menu, y, 252.0, height));
        let (_, _, width, list_height) = published_rect(rt, list);
        assert_eq!((width, list_height), (252.0, height), "the list");
        let (_, _, width, row_height) = published_rect(rt, row);
        assert_eq!((width, row_height), (252.0, 128.0), "the row");
        moved
    };
    let _ = check(&rt, 200.0 - 4.0 - 128.0, 128.0);
    for (by, y, height) in [(60.0, 8.0, 128.0), (10.0, 170.0, 122.0), (5.0, 165.0, 127.0), (15.0, 150.0, 128.0)] {
        rt.scroll_by(page, 0.0, by).expect("scroll_by");
        assert!(rt.tick(0.0).expect("tick after scrolling"));
        let moved = check(&rt, y, height);
        // Hosts move and resize what is in this list only.
        if height != 128.0 {
            assert!(moved.contains(&(list.index() as u32)), "the list is in {moved:?}");
        }
        assert!(!moved.contains(&(row.index() as u32)), "the row stays as it is: {moved:?}");
    }

    // The anchor gets wider and narrower: the row has to follow.
    for width in [280.0, 252.0] {
        let mut tx = store.tx();
        tx.edit::<Layout>(anchor).width(Length::points(width));
        tx.commit_into(&mut changes);
        buf.clear();
        enc.encode(&store, &changes, &mut buf);
        rt.submit_nv02(&buf).expect("submit");
        let (_, overlays, moved) = read_overlays(&rt);
        assert_eq!((overlays[0].width, published_rect(&rt, row).2), (width, width));
        assert!(moved.contains(&(row.index() as u32)), "the row is in {moved:?}");
    }
}
