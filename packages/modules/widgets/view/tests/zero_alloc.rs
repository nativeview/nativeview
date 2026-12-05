//! `CountingAlloc` zero-allocation steady-state verification for `ViewWidgetBatchSession`,
//! reactive `widget_style_modifier`, reactive `widget_action_effect`, and `WidgetScenePublisher`.

mod common;

use nativeview_store::NodeId;
use nativeview_tables::tables::TextContent;
use nativeview_test_support::measure_allocs;
use nativeview_view::{Node, Text, View};
use nativeview_widgets::{
    ImageAccentMode, WidgetAction, WidgetActionPayload, WidgetEntryInput, WidgetFamily,
    WidgetProducer, WidgetScenePublisher, WidgetStyle, WidgetStyleValue, WidgetTimelineMeta,
    WIDGET_STYLE_ACCENTABLE, WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_PRIVACY_SENSITIVE,
};
use nativeview_widgets_view::{
    use_widget_entry, widget_action_effect, widget_style_modifier, InlineWidgetAction,
    ViewWidgetProducer,
};

use common::{find_node_by_test_id, quick_complete, RustSceneReader, TodoOp};

nativeview_test_support::install_counting_allocator!();

fn lightweight_timeline_widget() -> impl View {
    let entry = use_widget_entry();
    Node::new()
        .test_id("card")
        .with(widget_style_modifier(move || {
            entry.with(|snap| {
                let phase = snap.state_bytes.first().copied().unwrap_or(0) % 4;
                let cfg_privacy = snap.config.first().copied().unwrap_or(0) % 2 == 1;
                WidgetStyleValue::default()
                    .container_relative_shape(true)
                    .accentable(phase % 2 == 1)
                    .privacy_sensitive(cfg_privacy)
                    .image_accent_mode(if phase >= 2 {
                        ImageAccentMode::Accented
                    } else {
                        ImageAccentMode::Auto
                    })
            })
        }))
        .with(widget_action_effect(move || {
            entry.with(|snap| {
                let phase = u64::from(snap.state_bytes.first().copied().unwrap_or(0) % 4);
                InlineWidgetAction::<16>::encode_with(quick_complete::SPEC, |w| {
                    w.write_u64(100 + phase)
                })
                .expect("inline encode fits")
            })
        }))
        .child(
            Node::new().test_id("clock-label").child(Text(move || {
                entry.with(|snap| match snap.state_bytes.first().copied().unwrap_or(0) % 4 {
                    0 => "00:00",
                    1 => "01:00",
                    2 => "02:00",
                    _ => "03:00",
                })
            })),
        )
}

#[test]
fn view_batch_session_steady_state_render_and_publish_are_zero_alloc() {
    let producer = ViewWidgetProducer::single("clock", lightweight_timeline_widget, |_, _| {
        Ok(WidgetTimelineMeta::default())
    });

    let initial_cfg = [0u8, 1, 2, 3];
    let mut session = producer
        .begin_batch("clock", WidgetFamily::SystemSmall, &initial_cfg)
        .expect("begin batch");
    let mut publisher = WidgetScenePublisher::new();

    // Warm entries 0..4 with non-empty changing `state_bytes` + `config` to prime NodeStore,
    // ResourceStore dedup table, StringPool, and publisher slab capacities.
    let mut stable_cap = 0usize;
    for i in 0..4u8 {
        let state_buf = [i, i.wrapping_mul(3), 0xAA, 0x55];
        let cfg_buf = [i % 2, i, 0x10, 0x20];
        let input = WidgetEntryInput {
            kind: "clock",
            family: WidgetFamily::SystemSmall,
            config: &cfg_buf,
            effective_epoch_s: i64::from(i),
            state_bytes: &state_buf,
        };
        let store = session.render_entry(&input).expect("warm render");
        stable_cap = store.node_rows().len();
        let view = publisher.publish(store).expect("warm publish");
        let _ = RustSceneReader::open(view).expect("warm open");
    }

    // Measure 20 steady-state entries (4..24) with non-empty changing `state_bytes` + `config`,
    // reactive `widget_style_modifier`, and reactive `widget_action_effect`!
    let ((), reused_stats) = measure_allocs(|| {
        for i in 4..24u8 {
            let state_buf = [i, i.wrapping_mul(3), 0xAA, 0x55];
            let cfg_buf = [i % 2, i, 0x10, 0x20];
            let input = WidgetEntryInput {
                kind: "clock",
                family: WidgetFamily::SystemSmall,
                config: &cfg_buf,
                effective_epoch_s: i64::from(i),
                state_bytes: &state_buf,
            };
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

    // Verify final rendered store reflects entry 23 (`23 % 4 == 3`, `23 % 2 == 1`).
    let final_store = session.current_store().expect("current store after batch");
    let card_id = find_node_by_test_id(final_store, "card").expect("card node");
    let label_container = find_node_by_test_id(final_store, "clock-label").expect("label node");

    let mut found_text: Option<&str> = None;
    for &cid in final_store.children(label_container) {
        if let Some(t) = final_store.try_row::<TextContent>(cid) {
            found_text = Some(t.text());
        }
    }
    if found_text.is_none() {
        for (idx, row) in final_store.node_rows().iter().enumerate().skip(1) {
            if row.is_live() {
                let id = NodeId::new(idx as u32, row.generation);
                if let Some(t) = final_store.try_row::<TextContent>(id)
                    && !t.text().is_empty()
                {
                    found_text = Some(t.text());
                }
            }
        }
    }
    assert_eq!(
        found_text,
        Some("03:00"),
        "final TextContent must reflect entry 23 (23 % 4 == 3)"
    );

    let style_row = final_store
        .try_row::<WidgetStyle>(card_id)
        .expect("final WidgetStyle row");
    assert_eq!(
        style_row.style_flags(),
        WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE
            | WIDGET_STYLE_ACCENTABLE
            | WIDGET_STYLE_PRIVACY_SENSITIVE,
        "final WidgetStyle flags must reflect entry 23 state_bytes + config"
    );
    assert_eq!(style_row.image_accent_mode(), ImageAccentMode::Accented);

    let action_row = final_store
        .try_row::<WidgetAction>(card_id)
        .expect("final WidgetAction row");
    let payload_bytes = final_store
        .resource::<WidgetActionPayload>(action_row.payload())
        .expect("final WidgetAction payload resource");
    let decoded = quick_complete::decode_and_invoke(payload_bytes, None)
        .expect("decode final WidgetAction payload");
    assert_eq!(
        decoded,
        TodoOp::Complete { id: 103 },
        "final WidgetAction payload must reflect entry 23 (100 + 23 % 4 == 103)"
    );
}
