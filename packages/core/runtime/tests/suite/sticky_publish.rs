//! Integration tests for publish-time cascaded `Position::Sticky` and container-relative (`cqw`)
//! inset resolution in `NvSceneView`'s published `Layout` table (`LayoutStickyShadow`).

use std::hint::black_box;

use nativeview_abi::table::NvTableView;
use nativeview_abi::{NodeId, NvSceneView};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, RowPatch, TableSlot, Transaction};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    ContainerType, FlexDirection, Layout, Position, Responsive, Scroll, ScrollAxes,
};
use nativeview_test_support::measure_allocs;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

fn vp(width: f32) -> Viewport {
    Viewport { width, height: 400.0, scale_factor: 1.0 }
}

fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view.tables` is valid for `table_count` entries while guard is held.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

fn node_has_table_bit(view: &NvSceneView, id: NodeId, slot: TableSlot) -> bool {
    let idx = id.index();
    if idx >= view.node_capacity as usize || view.rows.is_null() {
        return false;
    }
    // SAFETY: `idx < view.node_capacity` and `view.rows` is valid for `node_capacity` rows.
    let row = unsafe { &*view.rows.add(idx) };
    let s = slot.0 as usize;
    (row.table_set[s >> 5] & (1u32 << (s & 31))) != 0
}

fn read_layout_words(view: &NvSceneView, id: NodeId) -> Option<&[u32]> {
    if !node_has_table_bit(view, id, Layout::slot()) {
        return None;
    }
    let tv = find_table(view, Layout::slot())?;
    let w = tv.words as usize;
    let idx = id.index();
    if idx >= tv.row_count as usize || tv.rows.is_null() {
        return None;
    }
    // SAFETY: dense `Layout` table holds `row_count * words` contiguous `u32` words.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(&rows[idx * w..(idx + 1) * w])
}

fn read_scroll_y(view: &NvSceneView, id: NodeId) -> Option<f32> {
    if view.scroll_count == 0 || view.scroll_offsets.is_null() {
        return None;
    }
    // SAFETY: `view.scroll_offsets` holds `scroll_count` entries while guard is held.
    let offs = unsafe { std::slice::from_raw_parts(view.scroll_offsets, view.scroll_count as usize) };
    offs.iter().find(|o| o.node_id == id.raw()).map(|o| o.y)
}

struct WireSession {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl WireSession {
    fn new(width: f32) -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(vp(width)).build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
        r
    }

    fn resize(&mut self, width: f32) -> bool {
        self.rt.set_viewport(vp(width)).expect("set_viewport");
        self.rt.tick(0.0).expect("tick")
    }
}

#[test]
fn cascaded_sticky_cqw_and_synthetic_layout_bit_publish_and_revert() {
    let mut s = WireSession::new(500.0);
    let (hdr, no_base_layout) = s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(500.0)).height(Length::points(400.0));
        let container = tx.create();
        tx.edit::<Layout>(container)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column)
            .container_type(ContainerType::Size);

        let hdr = tx.create();
        tx.edit::<Layout>(hdr)
            .position(Position::Relative)
            .width(Length::points(400.0))
            .height(Length::points(40.0));
        let mut patch = RowPatch::new();
        patch.set(Layout::POSITION, Position::Sticky);
        patch.set(Layout::INSET_TOP, Length::cqw(10.0));
        tx.edit::<Responsive>(hdr).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::min_width(300)), patch),
        ])));

        let no_base = tx.create();
        let mut synth_patch = RowPatch::new();
        synth_patch.set(Layout::POSITION, Position::Sticky);
        synth_patch.set(Layout::INSET_TOP, Length::points(12.0));
        tx.edit::<Responsive>(no_base).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(RulePredicate::media(MediaQuery::min_width(300)), synth_patch),
        ])));

        tx.set_children(container, &[hdr, no_base]);
        tx.set_children(NodeId::ROOT, &[container]);
        (hdr, no_base)
    });

    // Repeated full responsive toggles verify synthetic bits + bounded scratch across 10 cycles.
    for _ in 0..10 {
        {
            let g = s.rt.acquire_scene().expect("scene at 500px");
            let words = read_layout_words(g.view(), hdr).expect("hdr layout row");
            assert_eq!(Layout::POSITION.get(words), Position::Sticky);
            assert_eq!(Layout::INSET_TOP.get(words), Length::points(40.0));

            assert!(node_has_table_bit(g.view(), no_base_layout, Layout::slot()));
            let s_words = read_layout_words(g.view(), no_base_layout).expect("synthetic layout row");
            assert_eq!(Layout::POSITION.get(s_words), Position::Sticky);
            assert_eq!(Layout::INSET_TOP.get(s_words), Length::points(12.0));
        }

        s.resize(250.0);
        {
            let g = s.rt.acquire_scene().expect("scene at 250px");
            let words = read_layout_words(g.view(), hdr).expect("hdr layout row");
            assert_eq!(Layout::POSITION.get(words), Position::Relative);
            assert!(!node_has_table_bit(g.view(), no_base_layout, Layout::slot()));
        }

        s.resize(500.0);
    }
}

#[test]
fn base_only_cqw_sticky_resolves_updates_on_container_resize_and_settles() {
    let mut s = WireSession::new(500.0);
    let (container, hdr, sibling) = s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(500.0)).height(Length::points(400.0));
        let container = tx.create();
        tx.edit::<Layout>(container)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column)
            .container_type(ContainerType::Size);
        let hdr = tx.create();
        tx.edit::<Layout>(hdr)
            .position(Position::Sticky)
            .inset_top(Length::cqw(10.0))
            .width(Length::points(400.0))
            .height(Length::points(40.0));
        let sibling = tx.create();
        tx.edit::<Layout>(sibling).width(Length::points(100.0)).height(Length::points(40.0));
        tx.set_children(container, &[hdr, sibling]);
        tx.set_children(NodeId::ROOT, &[container]);
        (container, hdr, sibling)
    });

    {
        let g = s.rt.acquire_scene().expect("initial base cqw scene");
        assert_eq!(Layout::INSET_TOP.get(read_layout_words(g.view(), hdr).expect("hdr")), Length::points(40.0));
    }

    // Unrelated sibling layout mutation keeps sticky shadow synced in place.
    s.commit(|tx| {
        tx.edit::<Layout>(sibling).width(Length::points(160.0));
    });
    {
        let g = s.rt.acquire_scene().expect("after sibling mutation");
        assert_eq!(Layout::INSET_TOP.get(read_layout_words(g.view(), hdr).expect("hdr")), Length::points(40.0));
        assert_eq!(Layout::WIDTH.get(read_layout_words(g.view(), sibling).expect("sib")), Length::points(160.0));
    }

    // Resize query container to 200px without touching `hdr` -> `10cqw` updates to `20px`.
    s.commit(|tx| {
        tx.edit::<Layout>(container).width(Length::points(200.0));
    });
    {
        let g = s.rt.acquire_scene().expect("resized container scene");
        assert_eq!(Layout::INSET_TOP.get(read_layout_words(g.view(), hdr).expect("hdr")), Length::points(20.0));
    }

    // Remove sticky positioning -> shadow settles cleanly.
    s.commit(|tx| {
        tx.edit::<Layout>(hdr).position(Position::Relative).inset_top(Length::AUTO);
    });
    {
        let g = s.rt.acquire_scene().expect("settled scene");
        let words = read_layout_words(g.view(), hdr).expect("hdr layout");
        assert_eq!(Layout::POSITION.get(words), Position::Relative);
        assert_eq!(Layout::INSET_TOP.get(words), Length::AUTO);
    }
}

#[test]
fn warmed_scroll_only_frame_with_sticky_shadow_is_zero_alloc() {
    let mut s = WireSession::new(500.0);
    let (scroller, hdr) = s.commit(|tx| {
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(500.0)).height(Length::points(400.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(400.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column)
            .container_type(ContainerType::Size);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let hdr = tx.create();
        tx.edit::<Layout>(hdr)
            .position(Position::Sticky)
            .inset_top(Length::cqw(10.0))
            .width(Length::points(400.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        let body = tx.create();
        tx.edit::<Layout>(body)
            .width(Length::points(400.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[hdr, body]);
        tx.set_children(NodeId::ROOT, &[sc]);
        (sc, hdr)
    });

    // Warm one full scroll + publish cycle.
    let warm_off = s.rt.scroll_by(scroller, 0.0, 10.0).expect("warm scroll");
    assert!(warm_off.1 > 0.0, "fixture must overflow vertically");
    assert!(s.rt.tick(0.0).expect("warm tick"), "warm scroll must publish");
    let frame_before = s.rt.acquire_scene().expect("warm scene").view().frame_id;

    // Measured scroll + publish + acquire_scene hits the O(1) epoch fast path with 0 heap allocs.
    let ((off, published, frame_after, pub_scroll_y, top), stats) = measure_allocs(|| {
        let off = s.rt.scroll_by(scroller, 0.0, 20.0).expect("steady scroll");
        let published = s.rt.tick(0.0).expect("steady tick");
        let g = s.rt.acquire_scene().expect("steady scene");
        let v = g.view();
        let fid = v.frame_id;
        let sy = read_scroll_y(v, scroller).unwrap_or(0.0);
        let top = Layout::INSET_TOP.get(read_layout_words(v, hdr).expect("hdr"));
        black_box((off, published, fid, sy, top))
    });
    assert!(published, "scroll_by + tick must publish a new scene frame");
    assert!(frame_after > frame_before, "frame_id must advance on scroll publish");
    assert!((off.1 - 30.0).abs() < 1e-3, "expected cumulative scroll y=30, got {}", off.1);
    assert!((pub_scroll_y - 30.0).abs() < 1e-3, "published scroll y must match 30, got {pub_scroll_y}");
    assert_eq!(top, Length::points(40.0));
    assert_eq!(stats.allocs, 0, "scroll-only publish with active sticky shadow must allocate 0");
}
