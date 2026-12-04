//! `CountingAlloc` zero-allocation steady-state verification for `ViewWidgetBatchSession` and
//! `WidgetScenePublisher`.

mod common;

use nativeview_test_support::measure_allocs;
use nativeview_view::{Node, Text, View};
use nativeview_widgets::{
    WidgetEntryInput, WidgetFamily, WidgetProducer, WidgetScenePublisher, WidgetTimelineMeta,
};
use nativeview_widgets_view::{use_widget_entry, widget_style, ViewWidgetProducer};

use common::RustSceneReader;

nativeview_test_support::install_counting_allocator!();

fn lightweight_timeline_widget() -> impl View {
    let entry = use_widget_entry();
    Node::new()
        .with(widget_style().container_relative_shape().accentable())
        .child(Text(move || {
            entry.with(|snap| match snap.effective_epoch_s % 4 {
                0 => "00:00",
                1 => "01:00",
                2 => "02:00",
                _ => "03:00",
            })
        }))
}

#[test]
fn view_batch_session_steady_state_render_and_publish_are_zero_alloc() {
    let producer = ViewWidgetProducer::single("clock", lightweight_timeline_widget, |_, _| {
        Ok(WidgetTimelineMeta::default())
    });

    let mut session = producer
        .begin_batch("clock", WidgetFamily::SystemSmall, &[])
        .expect("begin batch");
    let mut publisher = WidgetScenePublisher::new();

    let mut input = WidgetEntryInput {
        kind: "clock",
        family: WidgetFamily::SystemSmall,
        config: &[],
        effective_epoch_s: 0,
        state_bytes: &[],
    };

    // Warm entries 0..4 to prime NodeStore / publisher slab capacities.
    let mut stable_cap = 0usize;
    for i in 0..4i64 {
        input.effective_epoch_s = i;
        let store = session.render_entry(&input).expect("warm render");
        stable_cap = store.node_rows().len();
        let view = publisher.publish(store).expect("warm publish");
        let _ = RustSceneReader::open(view).expect("warm open");
    }

    // Measure 20 steady-state entries reusing ONE `ReactiveSurface` + `NodeStore` + publisher!
    let ((), reused_stats) = measure_allocs(|| {
        for i in 4..24i64 {
            input.effective_epoch_s = i;
            let store = session.render_entry(&input).expect("steady render");
            assert_eq!(
                store.node_rows().len(),
                stable_cap,
                "NodeStore capacity must stay flat across reused entries"
            );
            let view = publisher.publish(store).expect("steady publish");
            assert!(view.frame_id >= 5);
        }
    });

    assert_eq!(
        reused_stats.allocs, 0,
        "ViewWidgetBatchSession steady-state render_entry + publish must allocate 0, got {reused_stats:?}"
    );
}
