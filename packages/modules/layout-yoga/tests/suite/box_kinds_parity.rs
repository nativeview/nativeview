//! The published `box_kinds` fact is engine-agnostic: the runtime resolves it from the shared
//! `StyleCascade`, so a Yoga-backed runtime publishes the same kind per node as the default
//! Taffy one, for every base-row and pseudo-state input Yoga supports (`@media` / `@container`
//! are Taffy-only), across commits that flip them.

use crate::require as require_yoga;

use nativeview_abi::{InteractionEvent, SceneFact};
use nativeview_engine::Viewport;
use nativeview_layout_yoga::YogaLayoutEngine;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{Display, Interaction, Layout, Overlay, OverlayFlags, Responsive};

fn box_kinds(rt: &SurfaceRuntime) -> Vec<u8> {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    // SAFETY: reader lock held; the runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let e = table[SceneFact::ALL.iter().position(|&f| f == SceneFact::BoxKinds).expect("registered")];
    // SAFETY: reader lock held; a per-node u8 fact borrows `count` bytes.
    unsafe { std::slice::from_raw_parts(e.data, e.count as usize) }.to_vec()
}

/// The same store edits fed to a Taffy and a Yoga runtime.
struct Pair {
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    taffy: SurfaceRuntime,
    yoga: SurfaceRuntime,
}

impl Pair {
    fn new() -> Self {
        let vp = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
        Self {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
            taffy: RuntimeBuilder::new().viewport(vp).build(),
            yoga: RuntimeBuilder::new()
                .viewport(vp)
                .layout(Box::new(YogaLayoutEngine::new().expect("yoga")))
                .build(),
        }
    }

    /// Commits `f` to both runtimes and asserts they publish identical kinds.
    fn commit<R>(&mut self, what: &str, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.taffy.submit_nv02(&self.buf).expect("taffy submit");
        self.yoga.submit_nv02(&self.buf).expect("yoga submit");
        assert_eq!(box_kinds(&self.yoga), box_kinds(&self.taffy), "{what}: Yoga publishes Taffy's kinds");
        r
    }
}

#[test]
fn yoga_publishes_the_same_box_kinds_as_taffy() {
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    let mut p = Pair::new();
    let [none, contents, closed, guarded, plain] = p.commit("mount", |tx| {
        let ids = [(); 5].map(|_| tx.create());
        let [none, contents, closed, guarded, plain] = ids;
        tx.edit::<Layout>(none).display(Display::None);
        tx.edit::<Layout>(contents).display(Display::Contents);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        tx.edit::<Layout>(guarded).height(Length::points(20.0));
        tx.edit::<Interaction>(guarded).listen(InteractionEvent::Press);
        tx.set_resource(
            guarded,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::DISABLED,
                RowPatch::new().display(Display::None),
            )])),
        );
        tx.edit::<Layout>(plain).height(Length::points(10.0));
        tx.set_children(NodeId::ROOT, &ids);
        ids
    });
    p.commit("flip every kind", |tx| {
        tx.edit::<Layout>(none).display(Display::Contents);
        tx.edit::<Layout>(contents).display(Display::Flex);
        tx.edit::<Overlay>(closed).options(OverlayFlags::OPEN);
        tx.edit::<Interaction>(guarded).disabled(true);
        tx.edit::<Layout>(plain).display(Display::None);
    });
    p.commit("flip back", |tx| {
        tx.edit::<Layout>(none).display(Display::None);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        tx.edit::<Interaction>(guarded).disabled(false);
    });
}

#[test]
fn yoga_display_contents_matches_taffy_rects_and_root_fallback() {
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    use nativeview_engine::{LayoutRect, StoreBackend};
    use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
    use nativeview_tables::tables::{FlexDirection, Overflow, Scroll, ScrollAxes, Visual};

    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (row, c1, c2, a, b, d, e, scroller, sc_wrap, sc_child) = {
        let mut tx = store.tx();
        let row = tx.create();
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .padding_left(Length::points(10.0))
            .padding_top(Length::points(10.0));
        let sized = |tx: &mut Transaction<'_>, w: f32, h: f32| {
            let id = tx.create();
            tx.edit::<Layout>(id)
                .width(Length::points(w))
                .height(Length::points(h))
                .flex_shrink(0.0);
            id
        };
        let a = sized(&mut tx, 50.0, 20.0);
        let b = sized(&mut tx, 60.0, 20.0);
        let d = sized(&mut tx, 70.0, 20.0);
        let e = sized(&mut tx, 40.0, 20.0);
        let c1 = tx.create();
        let c2 = tx.create();
        for c in [c1, c2] {
            tx.edit::<Layout>(c)
                .display(Display::Contents)
                .width(Length::points(999.0));
        }
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(200.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        let sc_wrap = tx.create();
        tx.edit::<Layout>(sc_wrap).display(Display::Contents);
        let sc_child = tx.create();
        tx.edit::<Layout>(sc_child).width(Length::points(200.0));
        let inner = sized(&mut tx, 200.0, 150.0);

        tx.set_children(NodeId::ROOT, &[row, scroller]);
        tx.set_children(row, &[a, c1, e]);
        tx.set_children(c1, &[b, c2]);
        tx.set_children(c2, &[d]);
        tx.set_children(scroller, &[sc_wrap]);
        tx.set_children(sc_wrap, &[sc_child]);
        tx.set_children(sc_child, &[inner]);
        tx.commit_into(&mut changes);
        (row, c1, c2, a, b, d, e, scroller, sc_wrap, sc_child)
    };

    let mut taffy = nativeview_backend_headless::HeadlessBackend::new();
    let mut yoga = nativeview_backend_headless::HeadlessBackend::with_layout(
        YogaLayoutEngine::new().expect("yoga"),
    );
    taffy.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    yoga.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    taffy.commit(&store, &changes).unwrap();
    yoga.commit(&store, &changes).unwrap();

    for id in [NodeId::ROOT, row, c1, c2, a, b, d, e, scroller, sc_wrap, sc_child] {
        assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "initial parity for node #{id:?}");
    }
    assert_eq!(yoga.layout_of(c1), Some(LayoutRect::default()));
    assert_eq!(yoga.layout_of(c2), Some(LayoutRect::default()));
    assert_eq!(yoga.layout_of(b), Some(LayoutRect { x: 60.0, y: 10.0, width: 60.0, height: 20.0 }));
    assert_eq!(yoga.layout_of(d), Some(LayoutRect { x: 120.0, y: 10.0, width: 70.0, height: 20.0 }));
    assert_eq!(yoga.layout_of(sc_child).unwrap().height, 150.0);

    // Root `Display::Contents` computes to viewport box; flipping `c1` to `Flex` / `None` / back
    // stays in lockstep with Taffy.
    for (label, root_d, c1_d) in [
        ("root contents", Display::Contents, Display::Contents),
        ("c1 flex", Display::Contents, Display::Flex),
        ("c1 none", Display::Contents, Display::None),
        ("c1 contents again", Display::Flex, Display::Contents),
    ] {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).display(root_d);
        tx.edit::<Layout>(c1).display(c1_d).width(Length::points(80.0));
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(
            yoga.layout_of(NodeId::ROOT),
            Some(LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }),
            "{label}: root keeps viewport box"
        );
        for id in [row, c1, c2, a, b, d, e] {
            let tr = taffy.layout_of(id).unwrap();
            let yr = yoga.layout_of(id).unwrap();
            if c1_d == Display::None && matches!(id, x if x == b || x == c2 || x == d) {
                assert_eq!((yr.width, yr.height), (0.0, 0.0), "{label}: hidden descendant {id:?}");
            } else {
                assert_eq!(yr, tr, "{label}: node #{id:?}");
            }
        }
    }

    // Direct `TaffyStoreLayout` sanity check so unused import never warns.
    let _ = TaffyStoreLayout::new().name();
}
