//! Headless end-to-end integration tests for `nativeview-embed-card`:
//! - Initial render, fine-grained reactive `set_props_binary` updates (zero card-root remount),
//!   direct `nv.svg` table row + `SvgPicture` tint updates, badge toggle, keyed tag chips,
//!   button/tag presses -> binary outbound event emission, imperative `reset_count`/`resetCount`
//!   commands, and intrinsic `measure`.
//! - End-to-end Tier-1 `view_diff` / `nativeview_view_syntax` anchor parity and live
//!   `app.apply_hot_patch` text + style patching with zero remount and state preservation.

use embed_card::{
    EmbedCardOnIncrementEvent, EmbedCardOnTagSelectEvent, ThemeTone, create_embed_card_app,
};
use nativeview_abi::hybrid::decode_bin_arg;
use nativeview_abi::{
    BinWriter, ColorRgba, EventBatchBuf, FrameId, NvSizeConstraints, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{HotPatchMsg, NvApp, StoreBackend, Viewport};
use nativeview_store::{FlatResource, NodeStore, Rgba, RowPatch};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{TextContent, Typography, Visual};
use nativeview_view_syntax::{AnchorKey, ViewBlock, ViewNode, scan_file_views};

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

fn find_static_text_anchor(block: &ViewBlock, expected_text: &str) -> Option<AnchorKey> {
    for node in &block.children {
        match node {
            ViewNode::Element(el) => {
                if el.tag_name() == "Text"
                    && let Some(args) = &el.args
                    && args
                        .iter()
                        .any(|a| a.value().raw.trim() == format!("{expected_text:?}"))
                {
                    return Some(el.anchor);
                }
                if let Some(children) = &el.children
                    && let Some(found) = find_static_text_anchor(children, expected_text)
                {
                    return Some(found);
                }
            }
            ViewNode::If(if_node) => {
                for branch in &if_node.branches {
                    if let Some(found) = find_static_text_anchor(&branch.body, expected_text) {
                        return Some(found);
                    }
                }
                if let Some(else_block) = &if_node.else_branch
                    && let Some(found) = find_static_text_anchor(else_block, expected_text)
                {
                    return Some(found);
                }
            }
            ViewNode::Match(match_node) => {
                for arm in &match_node.arms {
                    if let Some(found) = find_static_text_anchor(&arm.body, expected_text) {
                        return Some(found);
                    }
                }
            }
            ViewNode::For(for_node) => {
                if let Some(found) = find_static_text_anchor(&for_node.body, expected_text) {
                    return Some(found);
                }
            }
            ViewNode::TextLit(_) | ViewNode::Expr(_) => {}
        }
    }
    None
}

#[test]
fn binary_props_svg_events_command_and_intrinsic_measure_roundtrip() {
    let mut app = create_embed_card_app(SurfaceId::ROOT);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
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

    // Capture stable NodeIds to prove fine-grained mount-once updates never remount the card.
    let root_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-root")
        .expect("root node mounted");
    let icon_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-icon")
        .expect("svg icon node mounted");
    let title_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-title")
        .expect("title node mounted");
    let count_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-count")
        .expect("count node mounted");
    let status_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-status")
        .expect("status node mounted");
    let inc_node = app
        .surface()
        .store()
        .get_by_test_id("embed-card-increment")
        .expect("increment button node");

    // Inline `nv.svg` row + `SvgPicture` resource + Ocean accent tint exist on the icon LeafNode.
    let svg_row = app
        .surface()
        .store()
        .try_row::<Svg>(icon_node)
        .expect("embed-card-icon must carry a native nv.svg table row");
    assert_eq!(svg_row.tint(), Some(Rgba::from(ColorRgba::rgb(14, 165, 233))));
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

    // Every top-level node updated in place without remounting!
    assert_eq!(app.surface().store().get_by_test_id("embed-card-root"), Ok(root_node));
    assert_eq!(app.surface().store().get_by_test_id("embed-card-icon"), Ok(icon_node));
    assert_eq!(app.surface().store().get_by_test_id("embed-card-title"), Ok(title_node));
    assert_eq!(app.surface().store().get_by_test_id("embed-card-count"), Ok(count_node));
    assert_eq!(app.surface().store().get_by_test_id("embed-card-status"), Ok(status_node));
    assert_eq!(app.surface().store().get_by_test_id("embed-card-increment"), Ok(inc_node));

    // Palette updated root background + SVG icon tint to Sunset.
    assert_eq!(
        app.surface().store().row::<Visual>(root_node).background(),
        Rgba::from(ColorRgba::rgb(35, 19, 26))
    );
    assert_eq!(
        app.surface().store().row::<Svg>(icon_node).tint(),
        Some(Rgba::from(ColorRgba::rgb(249, 115, 22)))
    );
    assert!(app.surface().store().get_by_test_id("embed-card-badge").is_ok());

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
    let rect = backend.layout_of(inc_node).unwrap_or_default();
    let mut press_batch = EventBatchBuf::new();
    press_batch.push_press(
        SurfaceId::ROOT,
        inc_node,
        TimestampUs(16_000),
        rect.x + 2.0,
        rect.y + 2.0,
    );
    assert!(app.dispatch_events(press_batch.as_validated()));
    app.commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert_eq!(app.surface().store().row::<TextContent>(count_node).text(), "Count: 8");

    let mut emitted = Vec::new();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_increment");
    let inc_ev: EmbedCardOnIncrementEvent =
        decode_bin_arg(&emitted[0].1).expect("decode on_increment");
    assert_eq!(inc_ev.new_count, 8);
    assert_eq!(inc_ev.source, "button");

    // 4. Reactive props update: switch tone to Forest, remove badge, update tags, keep host count=7
    //    -> user's incremented count=8 stays intact and root never remounts!
    let props_forest = encode_card_props(
        "Forest Pulse",
        7,
        ThemeTone::Forest,
        &["gpu", "native"],
        None,
    );
    assert!(app.set_props_binary(&props_forest).expect("decode forest props"));
    app.commit_to(FrameId(4), &mut backend).expect("frame 4");

    assert_eq!(app.surface().store().get_by_test_id("embed-card-root"), Ok(root_node));
    assert_eq!(app.surface().store().row::<TextContent>(title_node).text(), "Forest Pulse");
    assert_eq!(app.surface().store().row::<TextContent>(count_node).text(), "Count: 8");
    assert!(app.surface().store().get_by_test_id("embed-card-badge").is_err());
    assert_eq!(
        app.surface().store().row::<Svg>(icon_node).tint(),
        Some(Rgba::from(ColorRgba::rgb(16, 185, 129)))
    );
    let forest_text = collect_all_text(app.surface().store());
    assert!(forest_text.contains("#gpu"), "text: {forest_text}");
    assert!(forest_text.contains("#native"), "text: {forest_text}");
    assert!(!forest_text.contains("#rust"), "stale tag removed: {forest_text}");

    // 5. Host count change (7 -> 15) + badge re-shown + updated tags.
    let props_updated = encode_card_props(
        "Revenue Pulse",
        15,
        ThemeTone::Ocean,
        &["mobile", "rust", "svg"],
        Some(("BETA", false)),
    );
    assert!(app.set_props_binary(&props_updated).expect("decode updated props"));
    app.commit_to(FrameId(5), &mut backend).expect("frame 5");
    assert_eq!(app.surface().store().get_by_test_id("embed-card-root"), Ok(root_node));
    assert_eq!(app.surface().store().row::<TextContent>(count_node).text(), "Count: 15");
    assert!(app.surface().store().get_by_test_id("embed-card-badge").is_ok());
    assert!(collect_all_text(app.surface().store()).contains("BETA"));

    // 6. Tap second tag chip (`#rust`) -> verify status text update + binary `on_tag_select`.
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
    app.commit_to(FrameId(6), &mut backend).expect("frame 6");
    assert_eq!(
        app.surface().store().row::<TextContent>(status_node).text(),
        "Selected: rust"
    );

    emitted.clear();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_tag_select");
    let tag_ev: EmbedCardOnTagSelectEvent =
        decode_bin_arg(&emitted[0].1).expect("decode on_tag_select");
    assert_eq!(tag_ev.index, 1);
    assert_eq!(tag_ev.tag, "rust");

    // 7. Dispatch imperative `reset_count` command -> count resets to 0 and emits `on_increment(0, "reset")`.
    assert!(app.dispatch_command_binary("reset_count", &[]));
    app.commit_to(FrameId(7), &mut backend).expect("frame 7");
    assert_eq!(app.surface().store().row::<TextContent>(count_node).text(), "Count: 0");

    emitted.clear();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_increment");
    let reset_ev: EmbedCardOnIncrementEvent =
        decode_bin_arg(&emitted[0].1).expect("decode reset on_increment");
    assert_eq!(reset_ev.new_count, 0);
    assert_eq!(reset_ev.source, "reset");

    // 8. Also verify camelCase `resetCount` alias.
    assert!(app.dispatch_command_binary("resetCount", &[]));
    app.commit_to(FrameId(8), &mut backend).expect("frame 8");
    emitted.clear();
    app.drain_emitted_custom_events(|name, data| emitted.push((name.to_owned(), data.to_vec())));
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].0, "on_increment");

    #[cfg(debug_assertions)]
    assert!(
        app.surface().runtime().take_untracked_read_warnings().is_empty(),
        "EmbedCardView must perform zero untracked reactive reads during mount"
    );
}

#[test]
fn view_syntax_scan_and_tier1_hot_patch_updates_in_place_preserving_state() {
    let src = include_str!("../src/ui.rs");
    let rel_file = "examples/embed-card/src/ui.rs";
    let calls = scan_file_views(src, rel_file).expect("scan_file_views must parse ui.rs cleanly");
    assert_eq!(calls.len(), 1, "expected exactly one view! block in embed-card/src/ui.rs");

    let block = calls[0]
        .body
        .as_ref()
        .expect("EmbedCardView view! block must parse without syntax errors");
    let btn_text_anchor = find_static_text_anchor(block, "+1 Increment")
        .expect("must locate anchored static `+1 Increment` Text node");
    assert_ne!(btn_text_anchor, AnchorKey::NONE);

    #[cfg(debug_assertions)]
    {
        use nativeview_hot_reload::AnchorKey as HotAnchorKey;

        let mut app = create_embed_card_app(SurfaceId::ROOT);
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 400.0,
                height: 300.0,
                scale_factor: 1.0,
            },
        );

        let initial_props = encode_card_props("Hot Patch Card", 5, ThemeTone::Ocean, &["hot"], None);
        assert!(app.set_props_binary(&initial_props).expect("initial props"));
        app.commit_to(FrameId(1), &mut backend).expect("frame 1");

        // Increment count interactively so live reactive state is non-default (count == 6).
        let root_node = app
            .surface()
            .store()
            .get_by_test_id("embed-card-root")
            .expect("root node");
        let inc_node = app
            .surface()
            .store()
            .get_by_test_id("embed-card-increment")
            .expect("increment button");
        let count_node = app
            .surface()
            .store()
            .get_by_test_id("embed-card-count")
            .expect("count text");

        let rect = backend.layout_of(inc_node).unwrap_or_default();
        let mut press = EventBatchBuf::new();
        press.push_press(
            SurfaceId::ROOT,
            inc_node,
            TimestampUs(10_000),
            rect.x + 2.0,
            rect.y + 2.0,
        );
        assert!(app.dispatch_events(press.as_validated()));
        app.commit_to(FrameId(2), &mut backend).expect("frame 2");
        assert_eq!(app.surface().store().row::<TextContent>(count_node).text(), "Count: 6");

        // Confirm bit-exact AnchorKey parity between `nativeview_view_syntax::scan_file_views` and
        // the live `HotPatchIndex` populated by `view!`.
        let anchored_nodes = app
            .surface()
            .hot_patch_index()
            .nodes_for(HotAnchorKey::new(btn_text_anchor.raw()));
        assert_eq!(
            anchored_nodes.len(),
            1,
            "expected bit-exact AnchorKey match for `+1 Increment` Text node"
        );
        let btn_text_node = anchored_nodes[0];
        assert_eq!(
            app.surface().store().row::<TextContent>(btn_text_node).text(),
            "+1 Increment"
        );
        assert_eq!(app.surface().store().row::<Typography>(btn_text_node).font_size(), 13.0);

        // Apply a Tier-1 TemplatePatch updating both text and font_size in place.
        let mut row_patch_words = Vec::new();
        assert!(
            RowPatch::new()
                .with(Typography::FONT_SIZE, 15.0f32)
                .write_words(&mut row_patch_words)
        );
        let patch = HotPatchMsg::TemplatePatch {
            generation: 1,
            template_key: btn_text_anchor.raw(),
            node_path: Vec::new(),
            target_test_id: None,
            row_patch_words,
            text_updates: Vec::new(),
            text_replacements: vec![("+1 Increment".to_owned(), "+1 Boost".to_owned())],
        };
        assert!(app.apply_hot_patch(&patch), "apply_hot_patch must accept anchored patch");
        app.commit_to(FrameId(3), &mut backend).expect("frame 3");

        // Verify live NodeStore updated in place with zero remount and preserved count state!
        assert_eq!(app.surface().store().get_by_test_id("embed-card-root"), Ok(root_node));
        assert_eq!(
            app.surface().store().row::<TextContent>(btn_text_node).text(),
            "+1 Boost"
        );
        assert_eq!(app.surface().store().row::<Typography>(btn_text_node).font_size(), 15.0);
        assert_eq!(app.surface().store().row::<TextContent>(count_node).text(), "Count: 6");
    }
}
