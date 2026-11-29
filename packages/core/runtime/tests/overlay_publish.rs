//! Runtime top-layer overlay publication tests (ABI v12):
//! - `NveSceneView::overlays` publishes open overlays in back-to-front order with exact viewport
//!   bounds, typed flags (`MODAL`, `BACKDROP_SCRIM`, `LIGHT_DISMISS`, `CLOSE_ON_ESCAPE`), `layer`
//!   and the scene's `backdrop_color`.
//! - `NveSceneView::facts` holds exactly one entry per registered `SceneFact`, in `ALL` order:
//!   `top_layer_states` is the `TopLayerIndex` column, zero-copy (`HOISTED` open roots, `HIDDEN`
//!   closed roots, covering every store slot even when nodes are created without an overlay
//!   change); `close_target` / `topmost_modal` are the scene's own answers.
//! - Scroll-before-overlay ordering: `scroll_by` and viewport `resize` immediately re-reconcile
//!   anchored overlays and republish updated `NveOverlayItem` coordinates.
//! - `SceneDelta` emits root-relative `local` geometry for open overlays with zero false
//!   `moved_indices` churn on steady-state frames.

use nve_abi::{
    ColorRgba, NveOverlayFlags, NveOverlayItem, NveOverlayLayer, SceneFact, SceneFactShape,
    NVE_TOP_LAYER_STATE_HIDDEN, NVE_TOP_LAYER_STATE_HOISTED, NVE_TOP_LAYER_STATE_NONE,
};
use nve_engine::Viewport;
use nve_runtime::{RuntimeBuilder, SurfaceRuntime};
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::tables::{
    DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement, Scroll, Visual,
};
use nve_store::wire::WireEncoder;

fn read_overlays(rt: &SurfaceRuntime) -> (u64, Vec<NveOverlayItem>, Vec<u32>) {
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

/// Reads `NveSceneView::facts`, asserting its table shape: one entry per `SceneFact::ALL` in
/// order, each with the fact's stride and `node_capacity` (per node) or `1` (scalar) elements.
fn read_facts(rt: &SurfaceRuntime) -> Facts {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    assert_eq!(v.fact_count as usize, SceneFact::ALL.len());
    assert!(v.node_capacity > 0 && !v.facts.is_null());
    // SAFETY: reader lock held; runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let bytes = |fact: SceneFact| -> Vec<u8> {
        let e = table[SceneFact::ALL.iter().position(|&f| f == fact).expect("registered")];
        let count = match fact.shape() {
            SceneFactShape::PerNode => v.node_capacity,
            SceneFactShape::Scalar => 1,
        };
        assert_eq!((e.fact_id.0, e.stride, e.count), (fact.id(), fact.elem().stride(), count), "{fact:?}");
        assert!(!e.data.is_null(), "{fact:?}");
        // SAFETY: reader lock held; runtime guarantees `count * stride` bytes.
        unsafe { std::slice::from_raw_parts(e.data, (e.count * e.stride) as usize) }.to_vec()
    };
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
            .backdrop_color(nve_store::Rgba::new(1, 2, 3, 200));

        tx.set_children(scroller, &[spacer, anchor, pop, dlg, filler]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, anchor, pop, dlg)
    };
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nve2(&buf).expect("submit");

    let (_, ovs0, _) = read_overlays(&rt);
    assert_eq!(ovs0.len(), 2);
    // Modal layer (2) vs Popover layer (1): Popover sorts below Modal in back-to-front order!
    assert_eq!(ovs0[0].node_id, pop);
    assert_eq!(ovs0[0].layer, NveOverlayLayer::POPOVER);
    assert_eq!(ovs0[0].flags, NveOverlayFlags::LIGHT_DISMISS);
    assert_eq!(ovs0[0].backdrop_color, ColorRgba::rgba(15, 23, 42, 140).to_u32(), "table default scrim");
    assert!((ovs0[0].y - 140.0).abs() < 0.5, "below anchor (100 + 32 + 8 = 140): {:?}", ovs0[0]);
    assert_eq!(ovs0[0].anchor_node_id, anchor, "resolved anchor published");

    assert_eq!(ovs0[1].node_id, dlg);
    assert_eq!(ovs0[1].layer, NveOverlayLayer::MODAL);
    assert_eq!(
        ovs0[1].flags,
        NveOverlayFlags::MODAL | NveOverlayFlags::BACKDROP_SCRIM | NveOverlayFlags::CLOSE_ON_ESCAPE
    );
    assert_eq!(ovs0[1].backdrop_color, ColorRgba::rgba(1, 2, 3, 200).to_u32());
    assert!(ovs0[1].anchor_node_id.is_null(), "unanchored modal publishes 0");

    let facts = read_facts(&rt);
    assert_eq!(facts.close_target, dlg.raw(), "the escapable modal owns the close request");
    assert_eq!(facts.topmost_modal, dlg.raw());
    let states = facts.states;
    assert_eq!(states[pop.index()], NVE_TOP_LAYER_STATE_HOISTED);
    assert_eq!(states[dlg.index()], NVE_TOP_LAYER_STATE_HOISTED);
    assert_eq!(states[scroller.index()], NVE_TOP_LAYER_STATE_NONE);
    assert_eq!(
        states.iter().filter(|&&s| s != NVE_TOP_LAYER_STATE_NONE).count(),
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
    rt.submit_nve2(&buf).expect("noop geometry submit");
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
    rt.submit_nve2(&buf).expect("close submit");
    let (_, ovs3, _) = read_overlays(&rt);
    assert_eq!(ovs3.len(), 1);
    let facts = read_facts(&rt);
    assert_eq!(facts.close_target, 0, "a light-dismiss-only popover owns no close request");
    assert_eq!(facts.topmost_modal, 0, "no open modal, nothing inert");
    let states = facts.states;
    assert_eq!(states[dlg.index()], NVE_TOP_LAYER_STATE_HIDDEN);
    assert_eq!(states[pop.index()], NVE_TOP_LAYER_STATE_HOISTED);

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
    rt.submit_nve2(&buf).expect("grow submit");
    let grown = read_facts(&rt).states;
    assert!(grown.len() > before * 2, "capacity grew: {} -> {}", before, grown.len());
    assert_eq!(grown[dlg.index()], NVE_TOP_LAYER_STATE_HIDDEN);
    assert_eq!(grown[pop.index()], NVE_TOP_LAYER_STATE_HOISTED);
    assert!(grown[before..].iter().all(|&s| s == NVE_TOP_LAYER_STATE_NONE));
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
