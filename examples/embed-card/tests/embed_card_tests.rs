//! Headless end-to-end integration tests for `nativeview-embed-card`:
//! binary `set_props` decode, `nv.svg` vector row presence, button/tag presses ->
//! `drain_emitted_events` binary round-trip, imperative `reset_count` command, and
//! `measure_surface` intrinsic sizing.

use embed_card::{
    create_embed_card_app, EmbedCardOnIncrementEvent, EmbedCardOnTagSelectEvent, ThemeTone,
};
use nativeview_abi::hybrid::decode_bin_arg;
use nativeview_abi::{BinWriter, EventBatchBuf, FrameId, NvSizeConstraints, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_store::NodeStore;
use nativeview_svg::{Svg, SvgPicture};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

fn collect_all_text(store: &NodeStore) -> String {
    let mut out = Vec::new();
    for node in store.live_nodes() {
        if let Some(tc) = store.try_row::<TextContent>(node) {
            let t = tc.text();
            if !t.is_empty() {
                out.push(t.to_owned());
            }
        }
    }
    out.join(" | ")
}

fn encode_card_props(
    title: &str,
    count: i32,
    tone: ThemeTone,
    tags: &[&str],
    badge: Option<(&str, bool)>,
) -> Vec<u8> {
    let mut w = BinWriter::with_capacity(128);
    w.map(|m| {
        m.key("title").str(title);
        m.key("count").i64(i64::from(count));
        m.key("tone").i64(i64::from(tone as u32));
        m.key("tags").array(|a| {
            for tag in tags {
                a.item().str(tag);
            }
        });
        if let Some((label, highlighted)) = badge {
            m.key("badge").map(|bm| {
                bm.key("label").str(label);
                bm.key("highlighted").bool(highlighted);
            });
        }
    });
    w.finish().expect("valid NvBinValue map")
}

#[test]
fn binary_props_svg_events_command_and_intrinsic_measure_roundtrip() {
    let mut app = create_embed_card_app(SurfaceId::ROOT);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 },
    );

    // 1. Default render + intrinsic size without tags.
    app.commit_to(FrameId(1), &mut backend).expect("frame 1");
    let base_size = app.measure(NvSizeConstraints {
        min_w: 0.0,
        min_h: 0.0,
        max_w: 500.0,
        max_h: 500.0,
    });
    assert_eq!(base_size.width, 340.0);
    assert_eq!(base_size.height, 136.0);

    // Inline `nv.svg` row + `SvgPicture` resource exist on the icon node.
    let icon_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-icon")
        .expect("svg icon node mounted");
    let svg_row = app
        .surface()
        .store()
        .try_row::<Svg>(icon_node)
        .expect("embed-card-icon must carry a native nv.svg table row");
    assert!(
        app.surface()
            .store()
            .resource::<SvgPicture>(svg_row.picture())
            .is_some(),
        "embed-card-icon must resolve a live SvgPicture resource"
    );

    // 2. Apply binary `NvBinValue` props (title, count, enum tone, Vec<String> tags, struct badge).
    let props_bytes = encode_card_props(
        "Revenue Pulse",
        7,
        ThemeTone::Sunset,
        &["mobile", "rust", "svg"],
        Some(("LIVE", true)),
    );
    assert!(app.set_props_binary(&props_bytes).expect("decode props"));
    app.commit_to(FrameId(2), &mut backend).expect("frame 2");

    let rendered_text = collect_all_text(app.surface().store());
    assert!(rendered_text.contains("Revenue Pulse"), "text: {rendered_text}");
    assert!(rendered_text.contains("Count: 7"), "text: {rendered_text}");
    assert!(rendered_text.contains("LIVE"), "text: {rendered_text}");
    assert!(rendered_text.contains("#rust"), "text: {rendered_text}");

    // Intrinsic height grows once tags are present and respects max_w clamping.
    let with_tags_size = app.measure(NvSizeConstraints {
        min_w: 0.0,
        min_h: 0.0,
        max_w: 300.0,
        max_h: 500.0,
    });
    assert_eq!(with_tags_size.width, 300.0);
    assert!(with_tags_size.height > base_size.height);

    // 3. Tap `+1 Increment` button -> verify state update + binary `on_increment` payload.
    let inc_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-increment")
        .expect("increment button node");
    let rect = backend.layout_of(inc_node).unwrap_or_default();
    let mut press_batch = EventBatchBuf::new();
    press_batch.push_press(SurfaceId::ROOT, inc_node, TimestampUs(16_000), rect.x + 2.0, rect.y + 2.0);
    assert!(app.dispatch_events(press_batch.as_validated()));
    app.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert!(collect_all_text(app.surface().store()).contains("Count: 8"));

    let mut emitted = Vec::new();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_increment");
    let inc_ev: EmbedCardOnIncrementEvent =
        decode_bin_arg(&emitted[0].1).expect("decode on_increment");
    assert_eq!(inc_ev.new_count, 8);
    assert_eq!(inc_ev.source, "button");

    // 4. Tap second tag chip (`#rust`) -> verify binary `on_tag_select` payload.
    let tag_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-tag-1")
        .expect("second tag chip node");
    let tag_rect = backend.layout_of(tag_node).unwrap_or_default();
    let mut tag_batch = EventBatchBuf::new();
    tag_batch.push_press(
        SurfaceId::ROOT,
        tag_node,
        TimestampUs(32_000),
        tag_rect.x + 2.0,
        tag_rect.y + 2.0,
    );
    assert!(app.dispatch_events(tag_batch.as_validated()));
    app.commit_to(FrameId(4), &mut backend).expect("frame 4");

    emitted.clear();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_tag_select");
    let tag_ev: EmbedCardOnTagSelectEvent =
        decode_bin_arg(&emitted[0].1).expect("decode on_tag_select");
    assert_eq!(tag_ev.index, 1);
    assert_eq!(tag_ev.tag, "rust");

    // 5. Dispatch imperative `reset_count` command -> count resets to 0 and emits `on_increment(0, "reset")`.
    assert!(app.dispatch_command_binary("reset_count", &[]));
    app.commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert!(collect_all_text(app.surface().store()).contains("Count: 0"));

    emitted.clear();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_increment");
    let reset_ev: EmbedCardOnIncrementEvent =
        decode_bin_arg(&emitted[0].1).expect("decode reset on_increment");
    assert_eq!(reset_ev.new_count, 0);
    assert_eq!(reset_ev.source, "reset");
}
