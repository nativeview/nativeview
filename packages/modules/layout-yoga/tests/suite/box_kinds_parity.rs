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
            assert_eq!(yr, tr, "{label}: node #{id:?}");
        }
    }

    // Direct `TaffyStoreLayout` sanity check so unused import never warns.
    let _ = TaffyStoreLayout::new().name();
}

#[test]
fn yoga_indefinite_percent_height_and_offset_display_none_match_taffy() {
    use nativeview_engine::{LayoutRect, StoreBackend};
    use nativeview_tables::tables::{FlexDirection, Overflow, Scroll, ScrollAxes, Visual};
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 2.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, pad, section, header, hidden_btn, hidden_child, card, pct_box, inner) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        let pad = tx.create();
        let section = tx.create();
        let header = tx.create();
        let hidden_btn = tx.create();
        let hidden_child = tx.create();
        let card = tx.create();
        let pct_box = tx.create();
        let inner = tx.create();
        tx.edit::<Layout>(scroller).width(Length::percent(100.0)).height(Length::percent(100.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Auto);
        tx.edit::<Layout>(pad)
            .width(Length::percent(100.0))
            .flex_direction(FlexDirection::Column)
            .padding_left(Length::points(14.0))
            .padding_top(Length::points(8.0));
        tx.edit::<Layout>(section).width(Length::percent(100.0)).flex_direction(FlexDirection::Column).row_gap(Length::points(16.0));
        tx.edit::<Layout>(header).width(Length::percent(100.0)).height(Length::points(97.5));
        tx.edit::<Layout>(hidden_btn).display(Display::None).width(Length::points(32.0)).height(Length::points(32.0));
        tx.edit::<Layout>(hidden_child).width(Length::points(16.0)).height(Length::points(16.0));
        tx.edit::<Layout>(card).width(Length::percent(100.0)).flex_direction(FlexDirection::Column).padding_top(Length::points(20.0)).padding_bottom(Length::points(20.0));
        tx.edit::<Layout>(pct_box).width(Length::percent(100.0)).height(Length::percent(100.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(inner).width(Length::percent(100.0)).height(Length::points(400.0));
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.set_children(scroller, &[pad]);
        tx.set_children(pad, &[section]);
        tx.set_children(section, &[header, hidden_btn, card]);
        tx.set_children(hidden_btn, &[hidden_child]);
        tx.set_children(card, &[pct_box]);
        tx.set_children(pct_box, &[inner]);
        tx.commit_into(&mut changes);
        (scroller, pad, section, header, hidden_btn, hidden_child, card, pct_box, inner)
    };

    let mut taffy = nativeview_backend_headless::HeadlessBackend::new();
    let mut yoga = nativeview_backend_headless::HeadlessBackend::with_layout(
        YogaLayoutEngine::new().expect("yoga"),
    );
    taffy.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    yoga.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    taffy.commit(&store, &changes).unwrap();
    yoga.commit(&store, &changes).unwrap();

    for id in [scroller, pad, section, header, hidden_btn, hidden_child, card, pct_box, inner] {
        assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "initial parity for {id:?}");
    }
    assert_eq!(yoga.layout_of(header).unwrap().height, 97.5, "header must not shrink");
    assert_eq!(yoga.layout_of(hidden_btn), Some(LayoutRect::default()));
    assert_eq!(yoga.layout_of(hidden_child), Some(LayoutRect::default()));

    // Ancestor-only dynamic flip (never touching `pct_box`!): `card` AUTO -> 200px (inner 160px)
    // -> `pct_box` (100%) becomes 160px, then back to AUTO -> returns to content height (400px)
    // without shrinking sibling `header`.
    for (card_h, expect_h) in [(Length::points(200.0), 160.0), (Length::AUTO, 400.0)] {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).height(card_h);
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(yoga.layout_of(pct_box), taffy.layout_of(pct_box), "ancestor-only card_h={card_h:?}");
        assert_eq!(yoga.layout_of(pct_box).unwrap().height, expect_h);
        assert_eq!(yoga.layout_of(header).unwrap().height, 97.5, "header must stay 97.5 after {card_h:?}");
    }
}

#[test]
fn yoga_nested_grow_stretch_abs_cb_and_row_max_height_match_taffy() {
    use nativeview_engine::StoreBackend;
    use nativeview_tables::tables::{AlignItems, AlignSelf, FlexDirection, Position};
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 800.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (
        col_outer, grow_mid, grow_grandchild,
        auto_col, row_wrap, row_tall, row_stretched, row_grandchild, row_max_h_item,
        rel_cb, rel_content, abs_pct, abs_child,
    ) = {
        let mut tx = store.tx();
        // 1) Nested grow grandchild %: col_outer (Auto <-> 200) -> grow_mid (flex_grow 1, height auto) -> grow_grandchild (50%).
        let col_outer = tx.create();
        let grow_mid = tx.create();
        let grow_grandchild = tx.create();
        let grow_leaf = tx.create();
        tx.edit::<Layout>(col_outer).width(Length::points(200.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(grow_mid).width(Length::percent(100.0)).flex_grow(1.0).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(grow_grandchild).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.edit::<Layout>(grow_leaf).width(Length::points(40.0)).height(Length::points(30.0));
        tx.set_children(col_outer, &[grow_mid]);
        tx.set_children(grow_mid, &[grow_grandchild]);
        tx.set_children(grow_grandchild, &[grow_leaf]);

        // 2) Auto-height column -> nowrap flex row with 120px sibling + stretched item (grandchild 50%)
        //    + stretched item with `max-height: 50%` (clamped to 60px matching Taffy `stretch_max_cross`).
        let auto_col = tx.create();
        let row_wrap = tx.create();
        let row_tall = tx.create();
        let row_stretched = tx.create();
        let row_grandchild = tx.create();
        let row_max_h_item = tx.create();
        tx.edit::<Layout>(auto_col).width(Length::points(300.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(row_wrap).width(Length::percent(100.0)).flex_direction(FlexDirection::Row).align_items(AlignItems::Stretch);
        tx.edit::<Layout>(row_tall).width(Length::points(60.0)).height(Length::points(120.0));
        tx.edit::<Layout>(row_stretched).width(Length::points(80.0)).align_self(AlignSelf::Stretch).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(row_grandchild).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.edit::<Layout>(row_max_h_item).width(Length::points(80.0)).align_self(AlignSelf::Stretch).max_height(Length::percent(50.0));
        tx.set_children(auto_col, &[row_wrap]);
        tx.set_children(row_wrap, &[row_tall, row_stretched, row_max_h_item]);
        tx.set_children(row_stretched, &[row_grandchild]);

        // 3) Absolute box with `height: 50%` inside `relative` CB (starts 200px definite -> 100px,
        //    so `abs_child` 50% -> 50px; then CB flips to Auto -> indefinite).
        let rel_cb = tx.create();
        let rel_content = tx.create();
        let abs_pct = tx.create();
        let abs_child = tx.create();
        let abs_leaf = tx.create();
        tx.edit::<Layout>(rel_cb).position(Position::Relative).width(Length::points(200.0)).height(Length::points(200.0));
        tx.edit::<Layout>(rel_content).width(Length::points(100.0)).height(Length::points(160.0));
        tx.edit::<Layout>(abs_pct).position(Position::Absolute).inset_top(Length::points(0.0)).inset_left(Length::points(0.0)).width(Length::points(80.0)).height(Length::percent(50.0));
        tx.edit::<Layout>(abs_child).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.edit::<Layout>(abs_leaf).width(Length::points(20.0)).height(Length::points(24.0));
        tx.set_children(rel_cb, &[rel_content, abs_pct]);
        tx.set_children(abs_pct, &[abs_child]);
        tx.set_children(abs_child, &[abs_leaf]);

        tx.set_children(NodeId::ROOT, &[col_outer, auto_col, rel_cb]);
        tx.commit_into(&mut changes);
        (
            col_outer, grow_mid, grow_grandchild,
            auto_col, row_wrap, row_tall, row_stretched, row_grandchild, row_max_h_item,
            rel_cb, rel_content, abs_pct, abs_child,
        )
    };

    let mut taffy = nativeview_backend_headless::HeadlessBackend::new();
    let mut yoga = nativeview_backend_headless::HeadlessBackend::with_layout(
        YogaLayoutEngine::new().expect("yoga"),
    );
    taffy.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    yoga.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    taffy.commit(&store, &changes).unwrap();
    yoga.commit(&store, &changes).unwrap();

    for id in [col_outer, auto_col, row_wrap, row_tall, row_stretched, row_grandchild, row_max_h_item, rel_cb, rel_content, abs_pct, abs_child] {
        assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "initial parity for {id:?}");
    }
    assert_eq!(yoga.layout_of(row_grandchild).unwrap().height, 60.0, "nested nowrap stretched row grandchild 50% of 120px");
    assert_eq!(yoga.layout_of(row_max_h_item).unwrap().height, 60.0, "stretched row item max-height 50% of 120px");
    assert_eq!(yoga.layout_of(abs_child).unwrap().height, 50.0, "abs 50% of definite 200px CB -> child 50% = 50px");

    // Ancestor-only delta on `col_outer`: Auto -> 200px (must resync grandchild `grow_grandchild` through `grow_mid`!).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(col_outer).height(Length::points(200.0));
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(yoga.layout_of(grow_mid), taffy.layout_of(grow_mid));
        assert_eq!(yoga.layout_of(grow_grandchild), taffy.layout_of(grow_grandchild));
        assert_eq!(yoga.layout_of(grow_grandchild).unwrap().height, 100.0);
    }

    // Ancestor-only delta on `rel_cb` (200px -> Auto): CSS Positioned Layout 3 §4.1 / Taffy
    // `oof.rs:561-701` resolves OOF `height: 50%` against CB's used 160px height (definite -> 80px,
    // child 50% -> 40px); then OOF `height: Auto` without bottom inset is indefinite (24px leaf);
    // then OOF top+bottom stretch (`10..10`) is definite (140px -> child 50% = 70px).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rel_cb).height(Length::AUTO);
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(yoga.layout_of(abs_pct), taffy.layout_of(abs_pct));
        assert_eq!(yoga.layout_of(abs_child), taffy.layout_of(abs_child));
        assert_eq!(yoga.layout_of(abs_child).unwrap().height, 40.0);
    }
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(abs_pct).height(Length::AUTO);
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(yoga.layout_of(abs_pct), taffy.layout_of(abs_pct));
        assert_eq!(yoga.layout_of(abs_child), taffy.layout_of(abs_child));
        assert_eq!(yoga.layout_of(abs_child).unwrap().height, 24.0, "auto-height unstretched OOF is indefinite");
    }
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(abs_pct).inset_top(Length::points(10.0)).inset_bottom(Length::points(10.0));
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(yoga.layout_of(abs_pct), taffy.layout_of(abs_pct));
        assert_eq!(yoga.layout_of(abs_child), taffy.layout_of(abs_child));
        assert_eq!(yoga.layout_of(abs_child).unwrap().height, 70.0, "top+bottom stretched abs (140px) -> child 50% = 70px");
    }
    // Sibling height delta in `row_wrap` (`row_tall` 120 -> 160) updates deferred `row_grandchild` & `row_max_h_item`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(row_tall).height(Length::points(160.0));
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        assert_eq!(yoga.layout_of(row_grandchild), taffy.layout_of(row_grandchild));
        assert_eq!(yoga.layout_of(row_max_h_item), taffy.layout_of(row_max_h_item));
        assert_eq!(yoga.layout_of(row_grandchild).unwrap().height, 80.0);
        assert_eq!(yoga.layout_of(row_max_h_item).unwrap().height, 80.0);
    }
}

#[test]
fn yoga_pass2_stretched_host_preserves_padding_border_and_inline_placeholders() {
    use nativeview_engine::StoreBackend;
    use nativeview_tables::tables::{
        AlignItems, AlignSelf, BorderStyle, Display, FlexDirection, TextContent, Typography, Visual,
    };
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    nativeview_tables::tables::register_core_tables();
    let vp = Viewport { width: 420.0, height: 600.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (row_tall, padded_host, padded_pct, inline_host, top_spacer, para, badge, badge_inner) = {
        let mut tx = store.tx();
        let auto_col = tx.create();
        let row_wrap = tx.create();
        let row_tall = tx.create();
        let padded_host = tx.create();
        let padded_pct = tx.create();
        let inline_host = tx.create();
        let top_spacer = tx.create();
        let para = tx.create();
        let badge = tx.create();
        let badge_inner = tx.create();
        let tail_text = tx.create();

        tx.edit::<Layout>(auto_col).width(Length::points(360.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(row_wrap)
            .width(Length::percent(100.0))
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Stretch);
        tx.edit::<Layout>(row_tall).width(Length::points(60.0)).height(Length::points(120.0));

        // 1) Padded + bordered stretched host: vertical inset = 10+10 + 4+4 = 28 -> inner height 92 -> 50% = 46.
        tx.edit::<Layout>(padded_host)
            .width(Length::points(100.0))
            .align_self(AlignSelf::Stretch)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(10.0))
            .padding_bottom(Length::points(10.0))
            .padding_left(Length::points(6.0))
            .padding_right(Length::points(6.0));
        tx.edit::<Visual>(padded_host).border_width(4.0).border_style(BorderStyle::Solid);
        tx.edit::<Layout>(padded_pct).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.set_children(padded_host, &[padded_pct]);

        // 2) Stretched host with a 50% spacer above a paragraph containing an inline placeholder + child box.
        tx.edit::<Layout>(inline_host)
            .width(Length::points(140.0))
            .align_self(AlignSelf::Stretch)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(top_spacer).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.edit::<Layout>(para).width(Length::percent(100.0));
        tx.edit::<Typography>(para).font_size(14.0);
        tx.edit::<TextContent>(para).text("Hi ");
        tx.edit::<Layout>(badge)
            .display(Display::InlineBlock)
            .width(Length::points(24.0))
            .height(Length::points(16.0));
        tx.edit::<Layout>(badge_inner).width(Length::points(10.0)).height(Length::points(8.0));
        tx.edit::<TextContent>(tail_text).text("!");
        tx.set_children(badge, &[badge_inner]);
        tx.set_children(para, &[badge, tail_text]);
        tx.set_children(inline_host, &[top_spacer, para]);

        tx.set_children(row_wrap, &[row_tall, padded_host, inline_host]);
        tx.set_children(auto_col, &[row_wrap]);
        tx.set_children(NodeId::ROOT, &[auto_col]);
        tx.commit_into(&mut changes);
        (row_tall, padded_host, padded_pct, inline_host, top_spacer, para, badge, badge_inner)
    };

    let mut taffy = nativeview_backend_headless::HeadlessBackend::new();
    let mut yoga = nativeview_backend_headless::HeadlessBackend::with_layout(
        YogaLayoutEngine::new().expect("yoga"),
    );
    taffy.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    yoga.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    taffy.commit(&store, &changes).unwrap();
    yoga.commit(&store, &changes).unwrap();

    for id in [padded_host, padded_pct, inline_host, top_spacer, para] {
        assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "initial parity for {id:?}");
    }
    for id in [badge, badge_inner] {
        crate::rect_parity::assert_rect_parity(
            "initial-placeholder",
            id,
            taffy.layout_of(id).expect("taffy placeholder"),
            yoga.layout_of(id).expect("yoga placeholder"),
        );
    }
    let pr = yoga.layout_of(padded_pct).unwrap();
    assert_eq!((pr.width, pr.height), (80.0, 46.0), "padded+bordered host inner 50% height");
    assert!(yoga.layout_of(badge).unwrap().y >= 60.0, "inline placeholder shifted below 60px spacer");
    assert_eq!(yoga.layout_of(badge_inner).unwrap().y, yoga.layout_of(badge).unwrap().y);

    // Grow `row_tall` 120 -> 160 and verify both Pass-2 subtrees re-sync cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(row_tall).height(Length::points(160.0));
        tx.commit_into(&mut changes);
        taffy.commit(&store, &changes).unwrap();
        yoga.commit(&store, &changes).unwrap();
        for id in [padded_host, padded_pct, inline_host, top_spacer, para] {
            assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "delta parity for {id:?}");
        }
        for id in [badge, badge_inner] {
            crate::rect_parity::assert_rect_parity(
                "delta-placeholder",
                id,
                taffy.layout_of(id).expect("taffy delta placeholder"),
                yoga.layout_of(id).expect("yoga delta placeholder"),
            );
        }
        assert_eq!(yoga.layout_of(padded_pct).unwrap().height, 66.0);
        assert!(yoga.layout_of(badge).unwrap().y >= 80.0);
    }
}

#[test]
fn yoga_pass2_stretched_host_inherits_rtl_direction_and_logical_padding() {
    use nativeview_engine::StoreBackend;
    use nativeview_tables::tables::{AlignItems, AlignSelf, Direction, FlexDirection, Layout};
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let (row_tall, rtl_host, sub_row, first, second) = {
        let mut tx = store.tx();
        let rtl_root = tx.create();
        let row_wrap = tx.create();
        let row_tall = tx.create();
        let rtl_host = tx.create();
        let sub_row = tx.create();
        let first = tx.create();
        let second = tx.create();
        tx.edit::<Layout>(rtl_root).direction(Direction::Rtl).width(Length::points(360.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(row_wrap).width(Length::percent(100.0)).flex_direction(FlexDirection::Row).align_items(AlignItems::Stretch);
        tx.edit::<Layout>(row_tall).width(Length::points(40.0)).height(Length::points(100.0));
        tx.edit::<Layout>(rtl_host)
            .width(Length::points(160.0))
            .align_self(AlignSelf::Stretch)
            .flex_direction(FlexDirection::Column)
            .padding_inline_logical(true)
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(4.0));
        tx.edit::<Layout>(sub_row).flex_direction(FlexDirection::Row).width(Length::percent(100.0)).height(Length::percent(50.0));
        tx.edit::<Layout>(first).width(Length::points(30.0)).height(Length::points(20.0));
        tx.edit::<Layout>(second).width(Length::points(40.0)).height(Length::points(20.0));
        tx.set_children(sub_row, &[first, second]);
        tx.set_children(rtl_host, &[sub_row]);
        tx.set_children(row_wrap, &[row_tall, rtl_host]);
        tx.set_children(rtl_root, &[row_wrap]);
        tx.set_children(NodeId::ROOT, &[rtl_root]);
        tx.commit_into(&mut changes);
        (row_tall, rtl_host, sub_row, first, second)
    };
    let mut taffy = nativeview_backend_headless::HeadlessBackend::new();
    let mut yoga = nativeview_backend_headless::HeadlessBackend::with_layout(YogaLayoutEngine::new().expect("yoga"));
    taffy.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    yoga.set_viewport(nativeview_abi::SurfaceId::ROOT, vp);
    taffy.commit(&store, &changes).unwrap();
    yoga.commit(&store, &changes).unwrap();
    for id in [rtl_host, sub_row, first, second] {
        assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "initial RTL Pass-2 parity for {id:?}");
    }
    assert!(yoga.layout_of(first).unwrap().x > yoga.layout_of(second).unwrap().x, "RTL horizontal children must stay right-to-left");
    assert_eq!(yoga.layout_of(sub_row).unwrap().height, 50.0);
    let mut tx = store.tx();
    tx.edit::<Layout>(row_tall).height(Length::points(140.0));
    tx.commit_into(&mut changes);
    taffy.commit(&store, &changes).unwrap();
    yoga.commit(&store, &changes).unwrap();
    for id in [rtl_host, sub_row, first, second] {
        assert_eq!(yoga.layout_of(id), taffy.layout_of(id), "delta RTL Pass-2 parity for {id:?}");
    }
    assert_eq!(yoga.layout_of(sub_row).unwrap().height, 70.0);
}
