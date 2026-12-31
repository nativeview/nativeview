//! `NvSceneView::scroll_offsets`: per-container visual shifts (minus
//! `Scroll::virtual_top_spacer`), sorted by node, republished on the tick after `scroll_by`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::NvScrollOffset;
use nativeview_tables::tables::{Layout, Scroll};
use nativeview_engine::Viewport;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_test_support::count_allocs;

/// Two 200x100 scroll containers (`plain = 2`, `spaced = 3` with a 30pt virtual top spacer),
/// each with six 50pt rows (max scroll 200).
fn scroll_frame() -> (Vec<u8>, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let plain = tx.create();
    let spaced = tx.create();
    for (container, spacer) in [(plain, None), (spaced, Some(30.0))] {
        tx.edit::<Layout>(container)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<Scroll>(container).virtual_top_spacer(spacer);
        let kids: Vec<NodeId> = (0..6)
            .map(|_| {
                let item = tx.create();
                tx.edit::<Layout>(item)
                    .width(Length::points(200.0))
                    .height(Length::points(50.0))
                    .flex_shrink(0.0);
                item
            })
            .collect();
        tx.set_children(container, &kids);
    }
    tx.set_children(NodeId::ROOT, &[plain, spaced]);
    tx.commit_into(&mut changes);
    let mut out = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut out);
    (out, plain, spaced)
}

fn published(rt: &SurfaceRuntime) -> (u64, Vec<NvScrollOffset>) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    let offsets = if v.scroll_count == 0 {
        assert!(v.scroll_offsets.is_null());
        Vec::new()
    } else {
        assert!(!v.scroll_offsets.is_null());
        // SAFETY: `guard` holds the reader lock; the runtime publishes `scroll_count` entries.
        unsafe { std::slice::from_raw_parts(v.scroll_offsets, v.scroll_count as usize) }.to_vec()
    };
    (v.frame_id, offsets)
}

fn shift(offsets: &[NvScrollOffset], node: u32) -> (f32, f32) {
    offsets
        .iter()
        .find(|s| s.node_id == node)
        .map_or((0.0, 0.0), |s| (s.x, s.y))
}

#[test]
fn scroll_offsets_publish_visual_shift_on_next_tick() {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .build();
    let (frame, plain, spaced) = scroll_frame();
    rt.submit_nv02(&frame).expect("submit");
    let (frame0, initial) = published(&rt);
    assert!(initial.iter().all(|s| (s.x, s.y) == (0.0, 0.0)), "{initial:?}");

    assert_eq!(rt.scroll_by(spaced, 0.0, 50.0).expect("scroll spaced"), (0.0, 50.0));
    assert_eq!(rt.scroll_by(plain, 0.0, 40.0).expect("scroll plain"), (0.0, 40.0));
    let (frame_before_tick, stale) = published(&rt);
    assert_eq!((frame_before_tick, stale), (frame0, initial), "scroll_by never mutates a published frame");

    assert!(rt.tick(0.0).expect("tick"), "a scroll change republishes");
    let (frame1, offsets) = published(&rt);
    assert!(frame1 > frame0);
    assert!(offsets.windows(2).all(|w| w[0].node_id < w[1].node_id), "sorted by node: {offsets:?}");
    assert_eq!(shift(&offsets, plain.raw()), (0.0, 40.0));
    assert_eq!(shift(&offsets, spaced.raw()), (0.0, 20.0), "virtual_top_spacer is subtracted");

    // Rects stay absolute and pre-scroll: the host applies the shift.
    let guard = rt.acquire_scene().expect("acquire");
    // SAFETY: reader lock held; node 4 (first row of `plain`) < node_capacity.
    let first_row = unsafe { *guard.view().rects.add(4) };
    assert_eq!(first_row.y, 0.0);
    drop(guard);

    // A no-op scroll does not republish.
    assert_eq!(rt.scroll_by(plain, 0.0, 0.0).expect("noop"), (0.0, 40.0));
    assert!(!rt.tick(0.0).expect("idle tick"));
    assert_eq!(published(&rt).0, frame1);

    // Clamped to content: the published shift equals the clamped offset; the spacer floors at 0.
    let (_, y) = rt.scroll_by(plain, 0.0, 10_000.0).expect("clamp");
    assert_eq!(y, 200.0);
    assert_eq!(rt.scroll_by(spaced, 0.0, -45.0).expect("into spacer"), (0.0, 5.0));
    assert!(rt.tick(0.0).expect("tick"));
    let (_, offsets) = published(&rt);
    assert_eq!(shift(&offsets, plain.raw()), (0.0, 200.0));
    assert_eq!(shift(&offsets, spaced.raw()), (0.0, 0.0), "shift never goes negative inside the spacer");
}

#[test]
fn maintain_visible_content_position_publishes_compensated_scroll_offset_pre_paint() {
    use nativeview_tables::tables::{FlexDirection, MaintainVisibleContentPosition, ScrollAxes};

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 200.0,
            height: 150.0,
            scale_factor: 1.0,
        })
        .build();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(200.0))
            .height(Length::points(150.0));
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let kids: Vec<NodeId> = (0..6)
            .map(|_| {
                let item = tx.create();
                tx.edit::<Layout>(item)
                    .width(Length::points(200.0))
                    .height(Length::points(50.0))
                    .flex_shrink(0.0);
                item
            })
            .collect();
        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        enc.encode(&store, &changes, &mut wire);
        (sc, kids)
    };
    rt.submit_nv02(&wire).expect("submit frame 0");
    assert_eq!(rt.scroll_by(scroller, 0.0, 100.0).expect("scroll"), (0.0, 100.0));
    assert!(rt.tick(0.0).expect("tick"));

    // Prepend 2 items (100px total) -> published NvSceneView::scroll_offsets immediately jumps
    // from 100.0 to 200.0 on the very same submit_nv02 frame for all native hosts!
    wire.clear();
    {
        let mut tx = store.tx();
        let mut prepended = Vec::new();
        for _ in 0..2 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(200.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            prepended.push(item);
        }
        prepended.extend_from_slice(&items);
        items = prepended;
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
        enc.encode(&store, &changes, &mut wire);
    }
    rt.submit_nv02(&wire).expect("submit prepend frame");
    let (_, offsets) = published(&rt);
    assert_eq!(shift(&offsets, scroller.raw()), (0.0, 200.0));
}

/// A native scroll view says where it is after each step. That costs one call, and nothing at all if the runtime has it there.
#[test]
fn a_native_scroller_says_where_it_is_in_one_call() {
    let mut rt = RuntimeBuilder::new().viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 }).build();
    let (frame, plain, _) = scroll_frame();
    rt.submit_nv02(&frame).expect("submit");
    rt.tick(0.016).expect("tick");
    let wakes = Arc::new(AtomicU32::new(0));
    let woken = Arc::clone(&wakes);
    rt.set_wake_callback(Arc::new(move || {
        woken.fetch_add(1, Ordering::Relaxed);
    }));

    let (first, _) = published(&rt);
    assert_eq!(rt.scroll_to(plain, 0.0, 0.0).unwrap(), (0.0, 0.0));
    assert_eq!(wakes.load(Ordering::Relaxed), 0, "it is there already");
    rt.tick(0.016).expect("tick");
    assert_eq!(published(&rt).0, first, "so there is no frame");

    for (y, is_at) in [(40.0, 40.0), (40.0, 40.0), (10.5, 10.5), (1_000.0, 200.0), (-5.0, 0.0), (60.0, 60.0)] {
        assert_eq!(rt.scroll_to(plain, 0.0, y).unwrap(), (0.0, is_at));
        rt.tick(0.016).expect("tick");
        assert_eq!(shift(&published(&rt).1, plain.raw()), (0.0, is_at));
    }
    assert!(wakes.load(Ordering::Relaxed) > 0, "a new place is worth a frame");

    let (_, allocs) = count_allocs(|| {
        for step in 0..100 {
            rt.scroll_to(plain, 0.0, step as f32).unwrap();
        }
    });
    assert_eq!(allocs, 0);
}
