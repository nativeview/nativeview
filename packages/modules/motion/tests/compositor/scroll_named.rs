//! On hosts that draw everything themselves, a node follows a scroll container by its name in the frame that scrolls.

use nativeview_abi::{Key64, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::{
    write_scroll_animations, write_scroll_name, MotionDriver, ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Scroll, ScrollAxes, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

const TEXT: Key64 = Key64::of("text");
const OTHER: Key64 = Key64::of("other");

fn follow(name: Key64) -> ScrollAnimationSpec {
    let source = ScrollTimelineSource::named(name, -100.0..900.0);
    ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, source, 100.0, -900.0)
}

#[test]
fn a_node_outside_follows_without_an_allocation_and_changes_to_another_container() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 200.0, scale_factor: 1.0 });
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Row);
    let follower = tx.create();
    tx.edit::<Layout>(follower).width(Length::points(50.0)).height(Length::points(50.0));
    tx.edit::<Visual>(follower).background(Rgba::rgb(40, 80, 160));
    write_scroll_animations(&mut tx, follower, &[follow(TEXT)]);
    let [text, other] = [TEXT, OTHER].map(|name| {
        let scroller = tx.create();
        tx.edit::<Layout>(scroller).width(Length::points(100.0)).height(Length::points(200.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        write_scroll_name(&mut tx, scroller, Some(name));
        let content = tx.create();
        tx.edit::<Layout>(content).width(Length::points(100.0)).height(Length::points(1_000.0)).flex_shrink(0.0);
        tx.set_children(scroller, &[content]);
        scroller
    });
    tx.set_children(NodeId::ROOT, &[follower, text, other]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("mounted");

    let shift = |backend: &SkiaBackend, store: &NodeStore| backend.animated_transform(store, follower).map_or(0.0, |it| it.translate_y);
    backend.set_scroll_offset(&store, text, 0.0, 130.0);
    assert!((shift(&backend, &store) + 130.0).abs() < 0.01);
    backend.set_scroll_offset(&store, other, 0.0, 40.0);
    assert!((shift(&backend, &store) + 130.0).abs() < 0.01, "another container counts for nothing");
    let ((), AllocStats { allocs, .. }) = measure_allocs(|| {
        for step in 0..32_u8 {
            backend.set_scroll_offset(&store, text, 0.0, 200.0 + f32::from(step));
        }
    });
    assert_eq!(allocs, 0, "while somebody scrolls");

    let mut tx = store.tx();
    write_scroll_animations(&mut tx, follower, &[follow(OTHER)]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("changed");
    assert!((shift(&backend, &store) + 40.0).abs() < 0.01, "it takes over the offset: {}", shift(&backend, &store));
}
