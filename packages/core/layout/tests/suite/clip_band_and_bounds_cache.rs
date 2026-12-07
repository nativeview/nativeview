//! Integration tests for:
//! 1. Per-subtree `has_clipping_descendant` bit & O(1) fast clip-walk skip (RN #60522, #59284,
//!    #59924, #60230).
//! 2. Viewport-banded O(log N) visibility/hit culling on 2,000+ item lists, RTL horizontal
//!    scrollers, `display: contents`, and non-monotonic fallback (RN #59246).
//! 3. Incremental flat slot-indexed scroll content bounds cache (`overflowInset` / RN #59999,
//!    #60496) & unchanged-subtree layout/inheritance reuse (RN #59302, #57414).
//! 4. `CountingAlloc == 0` on steady-state 2,500-row scroll ticks.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_engine::Viewport;
use nativeview_layout::{
    HeuristicTextMeasurer, LaidOutScene, ScrollInputKind, TaffyStoreLayout, TextMeasurer,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    ContainerType, Direction, Display, FlexDirection, Isolation, Layout, Overflow, Position,
    Scroll, ScrollAxes, TextContent, Typography, Visual,
};
use nativeview_test_support::measure_allocs;

const VP: Viewport = Viewport {
    width: 400.0,
    height: 400.0,
    scale_factor: 1.0,
};

fn build_2k_vertical_list(
    row_count: usize,
    row_h: f32,
) -> (NodeStore, ChangeSet, LaidOutScene<TaffyStoreLayout>, NodeId, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, rows) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let mut rows = Vec::with_capacity(row_count);
        for _ in 0..row_count {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(VP.width))
                .height(Length::points(row_h))
                .flex_shrink(0.0);
            rows.push(r);
        }
        tx.set_children(sc, &rows);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, rows)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);
    (store, changes, scene, scroller, rows)
}

#[test]
fn has_clipping_descendant_deep_nesting_contents_detach_and_recycle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (branch_a, contents_wrap, mid, deep_clip, leaf, branch_b, detached_clip) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        let branch_a = tx.create();
        let contents_wrap = tx.create();
        let mid = tx.create();
        let deep_clip = tx.create();
        let leaf = tx.create();
        let branch_b = tx.create();
        let detached_clip = tx.create();

        tx.edit::<Layout>(contents_wrap).display(Display::Contents);
        tx.edit::<Visual>(deep_clip).overflow_y(Overflow::Hidden);
        tx.edit::<Visual>(detached_clip).overflow_y(Overflow::Hidden);
        for &n in &[branch_a, mid, deep_clip, leaf, branch_b, detached_clip] {
            tx.edit::<Layout>(n)
                .width(Length::points(100.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
        }

        // Populate branch_b with 200 unclipped leaves so we verify O(1) skip.
        let mut b_kids = Vec::with_capacity(200);
        for _ in 0..200 {
            let k = tx.create();
            tx.edit::<Layout>(k)
                .width(Length::points(10.0))
                .height(Length::points(10.0));
            b_kids.push(k);
        }
        tx.set_children(branch_b, &b_kids);
        tx.set_children(deep_clip, &[leaf]);
        tx.set_children(mid, &[deep_clip]);
        tx.set_children(contents_wrap, &[mid]);
        tx.set_children(branch_a, &[contents_wrap]);
        tx.set_children(NodeId::ROOT, &[branch_a, branch_b]);
        // `detached_clip` is live in store but NOT connected to ROOT.
        tx.commit_into(&mut changes);
        (branch_a, contents_wrap, mid, deep_clip, leaf, branch_b, detached_clip)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    assert!(scene.has_clipping_descendant(&store, NodeId::ROOT));
    assert!(scene.has_clipping_descendant(&store, branch_a));
    assert!(
        scene.has_clipping_descendant(&store, contents_wrap),
        "display: contents wrapper must propagate descendant clipping bit"
    );
    assert!(scene.has_clipping_descendant(&store, mid));
    assert!(
        !scene.has_clipping_descendant(&store, deep_clip),
        "clipping node itself has no clipping descendant"
    );
    assert!(scene.subtree_clips(&store, deep_clip));
    assert!(!scene.has_clipping_descendant(&store, leaf));
    assert!(!scene.has_clipping_descendant(&store, branch_b));
    assert!(!scene.subtree_clips(&store, branch_b));
    assert!(
        !scene.subtree_clips(&store, detached_clip),
        "detached node must return false in O(1)"
    );

    let mut found = Vec::new();
    let count = scene.for_each_clipping_descendant(&store, NodeId::ROOT, |id| found.push(id));
    assert_eq!(count, 1);
    assert_eq!(found, vec![deep_clip]);
    assert_eq!(
        scene.for_each_clipping_descendant(&store, branch_b, |_| panic!("unclipped branch must skip")),
        0
    );

    // Hide `deep_clip` via `display: none` -> ancestors clear immediately.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(deep_clip).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(!scene.has_clipping_descendant(&store, NodeId::ROOT));
    assert!(!scene.has_clipping_descendant(&store, branch_a));
    assert!(!scene.has_clipping_descendant(&store, contents_wrap));
    assert!(!scene.subtree_clips(&store, deep_clip));

    // Restore `deep_clip` -> ancestors re-mark; then remove `deep_clip` and recycle slot.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(deep_clip).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(scene.has_clipping_descendant(&store, branch_a));

    {
        let mut tx = store.tx();
        tx.set_children(mid, &[]);
        tx.remove(deep_clip);
        let recycled = tx.create();
        tx.edit::<Layout>(recycled)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.set_children(mid, &[recycled]);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(!scene.has_clipping_descendant(&store, NodeId::ROOT));
    assert!(!scene.subtree_clips(&store, deep_clip));
}

#[test]
fn viewport_banded_culling_2k_vertical_rtl_contents_and_non_monotonic_fallback() {
    // 1. 2,500-row vertical scroll list (40px rows, 400px viewport).
    let (store, _changes, mut scene, scroller, rows) = build_2k_vertical_list(2_500, 40.0);

    let mut vis = Vec::new();
    let n0 = scene.for_each_visible_scroll_item(&store, scroller, 0.0, |id| vis.push(id));
    assert_eq!(n0, 10, "400px viewport / 40px rows = 10 visible rows");
    assert_eq!(&vis[..], &rows[0..10]);

    // Scroll to y = 50,020px -> rows 1250 (50000..50040) through 1260 (50400..50440) = 11 rows.
    let (_, sy, changed) = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 50_020.0);
    assert!(changed);
    assert_eq!(sy, 50_020.0);
    vis.clear();
    let n_mid = scene.for_each_visible_scroll_item(&store, scroller, 0.0, |id| vis.push(id));
    assert_eq!(n_mid, 11);
    assert_eq!(&vis[..], &rows[1250..1261]);

    // Buffered band (+80px = 2 rows before & after).
    vis.clear();
    let n_buf = scene.for_each_visible_scroll_item(&store, scroller, 80.0, |id| vis.push(id));
    assert_eq!(n_buf, 15);
    assert_eq!(&vis[..], &rows[1248..1263]);

    // Banded O(log N) hit-test hits exact visible row at (50, 30) -> y_content = 50_050 -> row 1251!
    assert_eq!(scene.hit_test_painted(&store, 50.0, 30.0), Some(rows[1251]));
    // Near bottom of viewport (y = 390) -> y_content = 50_410 -> row 1260!
    assert_eq!(scene.hit_test_painted(&store, 50.0, 390.0), Some(rows[1260]));

    // 2. 2,000-column RTL horizontal scroll container (`BandAxis::HorizontalDesc`).
    let mut rtl_store = NodeStore::new();
    let mut rtl_changes = ChangeSet::default();
    let (rtl_sc, cols) = {
        let mut tx = rtl_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(100.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row)
            .direction(Direction::Rtl);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Horizontal);
        let mut cols = Vec::with_capacity(2_000);
        for _ in 0..2_000 {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .width(Length::points(50.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            cols.push(c);
        }
        tx.set_children(sc, &cols);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut rtl_changes);
        (sc, cols)
    };
    let mut rtl_scene = LaidOutScene::new(TaffyStoreLayout::new());
    rtl_scene.set_viewport(Viewport {
        width: 300.0,
        height: 100.0,
        scale_factor: 1.0,
    });
    rtl_scene.commit_frame(&rtl_store, &rtl_changes);
    assert_eq!(rtl_scene.scroll_content_size(&rtl_store, rtl_sc), Some((100_000.0, 100.0)));

    // Scroll left in RTL (`sx = -25_000.0`): columns 500..506 (6 columns of 50px = 300px) visible!
    let (sx, _, _) = rtl_scene.set_scroll_offset_clamped(&rtl_store, rtl_sc, -25_000.0, 0.0);
    assert_eq!(sx, -25_000.0);
    vis.clear();
    let n_rtl = rtl_scene.for_each_visible_scroll_item(&rtl_store, rtl_sc, 0.0, |id| vis.push(id));
    assert_eq!(n_rtl, 6, "300px RTL viewport / 50px columns = 6 visible columns");
    assert_eq!(&vis[..], &cols[500..506]);
    // Rightmost visible column at x = 275 is col 500; leftmost at x = 25 is col 505.
    assert_eq!(rtl_scene.hit_test_painted(&rtl_store, 275.0, 50.0), Some(cols[500]));
    assert_eq!(rtl_scene.hit_test_painted(&rtl_store, 25.0, 50.0), Some(cols[505]));

    // 3. `display: contents` wrapping 2,000 rows keeps monotonic band active!
    let mut c_store = NodeStore::new();
    let mut c_changes = ChangeSet::default();
    let (c_sc, c_rows) = {
        let mut tx = c_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(sc).isolation(Isolation::Isolate);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let wrap = tx.create();
        tx.edit::<Layout>(wrap).display(Display::Contents);
        let mut rows = Vec::with_capacity(2_000);
        for _ in 0..2_000 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(300.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            rows.push(r);
        }
        tx.set_children(wrap, &rows);
        tx.set_children(sc, &[wrap]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut c_changes);
        (sc, rows)
    };
    let mut c_scene = LaidOutScene::new(TaffyStoreLayout::new());
    c_scene.set_viewport(Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    c_scene.commit_frame(&c_store, &c_changes);
    let _ = c_scene.set_scroll_offset_clamped(&c_store, c_sc, 0.0, 10_000.0);
    vis.clear();
    let n_c = c_scene.for_each_visible_scroll_item(&c_store, c_sc, 0.0, |id| vis.push(id));
    assert_eq!(n_c, 10);
    assert_eq!(&vis[..], &c_rows[500..510]);

    // 4. Non-monotonic fallback (sticky header + large negative margin item) stays 100% exact!
    let mut nm_store = NodeStore::new();
    let mut nm_changes = ChangeSet::default();
    let (nm_sc, sticky_hdr, pulled_up) = {
        let mut tx = nm_store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(sc).isolation(Isolation::Isolate);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let mut kids = Vec::with_capacity(64);
        let sticky_hdr = tx.create();
        tx.edit::<Layout>(sticky_hdr)
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .width(Length::points(300.0))
            .height(Length::points(30.0))
            .flex_shrink(0.0);
        kids.push(sticky_hdr);
        for _ in 0..60 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            kids.push(r);
        }
        let pulled_up = tx.create();
        tx.edit::<Layout>(pulled_up)
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .margin_top(Length::points(-2400.0))
            .flex_shrink(0.0);
        kids.push(pulled_up);
        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut nm_changes);
        (sc, sticky_hdr, pulled_up)
    };
    let mut nm_scene = LaidOutScene::new(TaffyStoreLayout::new());
    nm_scene.set_viewport(Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    nm_scene.commit_frame(&nm_store, &nm_changes);
    let _ = nm_scene.set_scroll_offset_clamped(&nm_store, nm_sc, 0.0, 100.0);
    vis.clear();
    let _ = nm_scene.for_each_visible_scroll_item(&nm_store, nm_sc, 0.0, |id| vis.push(id));
    assert!(vis.contains(&sticky_hdr), "sticky header must stay visible when scrolled");
    assert_eq!(
        nm_scene.hit_test_painted(&nm_store, 50.0, 10.0),
        Some(sticky_hdr),
        "sticky header must still receive hits at y=10"
    );
    // At scroll y=0, `pulled_up` overlaps top via negative margin -> must be included!
    let _ = nm_scene.set_scroll_offset_clamped(&nm_store, nm_sc, 0.0, 0.0);
    vis.clear();
    let _ = nm_scene.for_each_visible_scroll_item(&nm_store, nm_sc, 0.0, |id| vis.push(id));
    assert!(vis.contains(&pulled_up), "negative-margin overlapping child must not be culled");
}

#[test]
fn incremental_scroll_bounds_cache_hits_and_exact_invalidation() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc_a, rows_a, wrap_a, sc_b, rows_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Row);
        let sc_a = tx.create();
        let sc_b = tx.create();
        for &sc in &[sc_a, sc_b] {
            tx.edit::<Layout>(sc)
                .width(Length::points(200.0))
                .height(Length::points(400.0))
                .flex_direction(FlexDirection::Column)
                .flex_shrink(0.0);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        }
        let wrap_a = tx.create();
        tx.edit::<Layout>(wrap_a).display(Display::Contents);
        let mut rows_a = Vec::with_capacity(500);
        for _ in 0..500 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(200.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            rows_a.push(r);
        }
        tx.set_children(wrap_a, &rows_a);
        tx.set_children(sc_a, &[wrap_a]);

        let mut rows_b = Vec::with_capacity(100);
        for _ in 0..100 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(200.0))
                .height(Length::points(30.0))
                .flex_shrink(0.0);
            rows_b.push(r);
        }
        tx.edit::<Visual>(rows_a[0]).background(Rgba::BLACK);
        tx.edit::<Typography>(rows_b[0]).color(Rgba::BLACK);
        tx.set_children(sc_b, &rows_b);
        tx.set_children(NodeId::ROOT, &[sc_a, sc_b]);
        tx.commit_into(&mut changes);
        (sc_a, rows_a, wrap_a, sc_b, rows_b)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);

    // Prime both scroll containers.
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 10_000.0)));
    assert_eq!(scene.scroll_content_size(&store, sc_b), Some((200.0, 3_000.0)));
    let (hits0, rec0) = scene.scroll_bounds_cache_stats();

    // Steady-state scroll ticks must hit cache 100% with 0 recomputations.
    for _ in 0..50 {
        let _ = scene.apply_scroll_chain(&store, rows_a[0], 0.0, 12.0, ScrollInputKind::Instant);
        assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 10_000.0)));
    }
    let (hits1, rec1) = scene.scroll_bounds_cache_stats();
    assert_eq!(rec1, rec0, "scroll ticks must not recompute scroll content bounds");
    assert!(hits1 >= hits0 + 100, "expected >= 100 cache hits, got {}", hits1 - hits0);

    // Paint-only edit keeps BOTH scroll containers cached!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(rows_a[0]).background(Rgba::rgb(255, 0, 0));
        tx.edit::<Typography>(rows_b[0]).color(Rgba::WHITE);
        tx.commit_into(&mut changes);
    }
    let out = scene.commit_frame(&store, &changes);
    assert!(!out.layout_ran);
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 10_000.0)));
    assert_eq!(scene.scroll_content_size(&store, sc_b), Some((200.0, 3_000.0)));
    let (_, rec2) = scene.scroll_bounds_cache_stats();
    assert_eq!(rec2, rec1, "paint-only commits must keep scroll bounds cached");

    // Resize a row in `sc_b` ONLY -> `sc_b` recomputes, `sc_a` stays cached!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rows_b[0]).height(Length::points(130.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let (hits_before_a, rec_before_a) = scene.scroll_bounds_cache_stats();
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 10_000.0)));
    let (hits_after_a, rec_after_a) = scene.scroll_bounds_cache_stats();
    assert_eq!(rec_after_a, rec_before_a, "unrelated sibling edit must keep sc_a cached");
    assert_eq!(hits_after_a, hits_before_a + 1);
    assert_eq!(scene.scroll_content_size(&store, sc_b), Some((200.0, 3_100.0)));

    // Hide a row inside `display: contents` wrapper `wrap_a` -> invalidates `sc_a`!
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(rows_a[499]).display(Display::None);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 9_980.0)));

    // Append a child inside `wrap_a` -> invalidates `sc_a`!
    {
        let mut tx = store.tx();
        let extra = tx.create();
        tx.edit::<Layout>(extra)
            .width(Length::points(200.0))
            .height(Length::points(220.0))
            .flex_shrink(0.0);
        tx.append_child(wrap_a, extra);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 10_200.0)));

    // `virtual_total_height` edit invalidates `sc_a`!
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc_a).virtual_total_height(Some(50_000.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 50_000.0)));

    // `LaidOutScene::reset()` clears cached bounds cleanly!
    scene.reset();
    assert_eq!(scene.scroll_bounds_cache_stats(), (0, 0));
    assert_eq!(scene.scroll_content_size(&store, sc_a), None);
    scene.commit_frame(&store, &ChangeSet::default());
    assert_eq!(scene.scroll_content_size(&store, sc_a), Some((200.0, 50_000.0)));
}

#[test]
fn unchanged_subtree_layout_reuse_on_append_and_size_boundaries() {
    struct CountingMeasurer(Arc<AtomicUsize>);
    impl TextMeasurer for CountingMeasurer {
        fn measure(
            &self,
            text: &str,
            style: &nativeview_layout::TextStyle<&str>,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            self.0.fetch_add(1, Ordering::Relaxed);
            HeuristicTextMeasurer.measure(text, style, max_width)
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let measure_calls = Arc::new(AtomicUsize::new(0));
    let mut layout = TaffyStoreLayout::new();
    layout.set_text_measurer(Arc::new(CountingMeasurer(Arc::clone(&measure_calls))));

    let (boundary_a, list_a, sibling_b) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Row);

        let boundary_a = tx.create();
        tx.edit::<Layout>(boundary_a)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .container_type(ContainerType::Size)
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let list_a = tx.create();
        tx.edit::<Layout>(list_a)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let mut rows = Vec::with_capacity(1_000);
        for _ in 0..1_000 {
            let r = tx.create();
            tx.edit::<Layout>(r)
                .width(Length::points(400.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            rows.push(r);
        }
        tx.set_children(list_a, &rows);
        tx.set_children(boundary_a, &[list_a]);

        let sibling_b = tx.create();
        tx.edit::<Layout>(sibling_b)
            .width(Length::points(400.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let mut texts = Vec::with_capacity(32);
        for i in 0..32 {
            let t = tx.create();
            tx.edit::<TextContent>(t).text(&format!("Sibling text item {i}"));
            texts.push(t);
        }
        tx.set_children(sibling_b, &texts);
        tx.set_children(NodeId::ROOT, &[boundary_a, sibling_b]);
        tx.commit_into(&mut changes);
        (boundary_a, list_a, sibling_b)
    };

    let vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    let visited_before = layout.inherit_nodes_visited();
    let boundaries_before = layout.boundary_pass_count();
    let measures_before = measure_calls.load(Ordering::Relaxed);

    // Append 1 new row to `list_a` inside `ContainerType::Size` boundary `boundary_a`.
    let appended = {
        let mut tx = store.tx();
        let r = tx.create();
        tx.edit::<Layout>(r)
            .width(Length::points(400.0))
            .height(Length::points(20.0))
            .flex_shrink(0.0);
        tx.append_child(list_a, r);
        tx.commit_into(&mut changes);
        r
    };
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    let visited_delta = layout.inherit_nodes_visited() - visited_before;
    assert!(
        visited_delta <= 4,
        "appending 1 row to a 1,000-row list must skip unchanged existing siblings in propagate_inheritance, visited {visited_delta} nodes"
    );
    assert_eq!(
        layout.boundary_pass_count(),
        boundaries_before + 1,
        "pure append inside ContainerType::Size boundary must run boundary-scoped pass"
    );
    assert_eq!(
        measure_calls.load(Ordering::Relaxed),
        measures_before,
        "untouched sibling panel must incur 0 text measurement calls"
    );

    // Exact bit-for-bit parity vs fresh layout.
    let mut fresh = TaffyStoreLayout::new();
    fresh.invalidate_all(&store);
    assert!(fresh.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(layout.layout_of(appended), fresh.layout_of(appended));
    assert_eq!(layout.layout_of(boundary_a), fresh.layout_of(boundary_a));
    assert_eq!(layout.layout_of(sibling_b), fresh.layout_of(sibling_b));

    // Detaching `appended` from `list_a` without destroying it must NOT leave stale `layout_of`.
    {
        let kids: Vec<NodeId> = store
            .children(list_a)
            .iter()
            .copied()
            .filter(|&c| c != appended)
            .collect();
        let mut tx = store.tx();
        tx.set_children(list_a, &kids);
        tx.commit_into(&mut changes);
    }
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(
        layout.layout_of(appended),
        None,
        "detached node must clear layout_of cleanly"
    );
}

#[test]
fn steady_state_2500_row_scroll_tick_and_band_queries_allocate_zero_bytes() {
    let (store, _changes, mut scene, scroller, rows) = build_2k_vertical_list(2_500, 40.0);

    // Warm caches & stacking plan once.
    let _ = scene.scroll_content_size(&store, scroller);
    let _ = scene.has_clipping_descendant(&store, NodeId::ROOT);
    let _ = scene.hit_test_painted(&store, 50.0, 50.0);
    let _ = scene.for_each_visible_scroll_item(&store, scroller, 80.0, |_| {});
    let _ = scene.for_each_clipping_descendant(&store, NodeId::ROOT, |_| {});
    let _ = scene.apply_scroll_chain(&store, rows[0], 0.0, 25.0, ScrollInputKind::Instant);

    // Positive control: verify CountingAlloc is active in this test binary.
    assert!(
        measure_allocs(|| std::hint::black_box(vec![1u8; 64])).1.allocs > 0,
        "CountingAlloc positive control must observe heap allocation"
    );

    let (_, stats) = measure_allocs(|| {
        for _ in 0..64 {
            let out = scene.apply_scroll_chain(&store, rows[0], 0.0, 35.0, ScrollInputKind::Instant);
            assert!(out.consumed_y);
            assert_eq!(scene.scroll_content_size(&store, scroller), Some((400.0, 100_000.0)));
            assert!(scene.has_clipping_descendant(&store, NodeId::ROOT));
            assert!(!scene.has_clipping_descendant(&store, scroller));
            assert_eq!(scene.for_each_clipping_descendant(&store, scroller, |_| {}), 0);
            let mut visited = 0usize;
            let n = scene.for_each_visible_scroll_item(&store, scroller, 40.0, |_| visited += 1);
            assert_eq!(n, visited);
            assert!(n <= 14, "expected O(visible) rows, visited {n}");
            assert!(scene.hit_test_painted(&store, 50.0, 50.0).is_some());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state 2,500-row scroll tick + band queries must allocate 0 bytes, got {stats:?}"
    );
}
