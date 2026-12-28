//! An open `nv.overlay` card mounted inside a paragraph (a hover card under a link run) is a
//! top-layer box: the compositor walk reaches it through the paragraph's inline runs, gives it and
//! its content `RenderChunk`s, and replays its background; closing it drops the chunks.

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    CompositorScene, LocalPaintOp, ReplaySink, SceneSyncEnv, SyncCommitParams, replay_scene_into,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Accessibility, AriaRole, ColorSchemeHint, DebugId, Direction, Layout, Overlay, OverlayFlags,
    OverlayLayer, TextContent, Visual,
};

nativeview_test_support::install_counting_allocator!();

const CARD_BG: Rgba = Rgba::rgb(220, 38, 38);
const VIEWPORT: Viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };

#[derive(Default)]
struct FillSink {
    fills: Vec<ColorRgba>,
}

impl ReplaySink for FillSink {
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn push_transform(&mut self, _: [f32; 6]) {}
    fn pop_transform(&mut self) {}
    fn push_clip(&mut self, _: LayoutRect, _: f32) {}
    fn pop_clip(&mut self) {}
    fn paint_local_op(&mut self, _: &CompositorScene, op: LocalPaintOp, _: f32, _: f32, _: f32, _: f32) {
        if let LocalPaintOp::FillRoundedRect { color, .. } = op {
            self.fills.push(color);
        }
    }
    fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
    fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
}

fn sync(
    store: &NodeStore,
    changes: &ChangeSet,
    layout: &mut LaidOutScene<TaffyStoreLayout>,
    comp: &mut CompositorScene,
) {
    let outcome = layout.commit_frame(store, changes);
    let env = SceneSyncEnv::minimal(store, layout, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes,
            viewport: VIEWPORT,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
}

fn card_fills(comp: &CompositorScene) -> usize {
    let mut sink = FillSink::default();
    replay_scene_into(comp, &mut sink);
    sink.fills.iter().filter(|&&c| c == ColorRgba::from(CARD_BG)).count()
}

#[test]
fn open_overlay_inside_paragraph_gets_render_chunks_and_paints() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para, link, card, card_text) = {
        let mut tx = store.tx();
        let [p, link, label, card, card_text] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[link]);
        tx.set_children(link, &[label, card]);
        tx.set_children(card, &[card_text]);
        // Room above the paragraph: the card anchors above its link run.
        tx.edit::<Layout>(p).width(Length::points(320.0)).margin_top(Length::points(120.0));
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<DebugId>(link).id("api-link");
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<Overlay>(card)
            .layer(OverlayLayer::Popover)
            .anchor_id("api-link")
            .options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(200.0));
        tx.edit::<Visual>(card).background(CARD_BG);
        tx.edit::<TextContent>(card_text).text("Quick doc");
        tx.commit_into(&mut changes);
        (p, link, card, card_text)
    };
    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VIEWPORT);
    let mut comp = CompositorScene::new();
    sync(&store, &changes, &mut layout, &mut comp);

    assert!(comp.chunk_for_node(para).is_some());
    assert!(comp.chunk_for_node(link).is_none(), "inline runs paint inside the paragraph");
    assert!(comp.chunk_for_node(card).is_some(), "the open card gets a RenderChunk");
    assert!(comp.chunk_for_node(card_text).is_some(), "and so does its content");
    assert_eq!(card_fills(&comp), 1, "the card's background replays");

    // Closing the card drops its chunks and its paint.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(card).options(OverlayFlags::empty());
        tx.commit_into(&mut changes);
    }
    sync(&store, &changes, &mut layout, &mut comp);
    assert!(comp.chunk_for_node(card).is_none());
    assert_eq!(card_fills(&comp), 0);

    // Reopening restores them.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(card).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    sync(&store, &changes, &mut layout, &mut comp);
    assert!(comp.chunk_for_node(card).is_some() && comp.chunk_for_node(card_text).is_some());
    assert_eq!(card_fills(&comp), 1);
}


/// `(is_rtl, is_dark)` of `id`'s chunk.
fn rtl_dark(comp: &CompositorScene, id: NodeId) -> (bool, bool) {
    let meta = comp.chunk_for_node(id).expect("chunk");
    (meta.is_rtl(), meta.is_dark_color_scheme())
}

/// A card under an `rtl` + dark link inherits both through the inline run: the full walk (which
/// reaches the card through the paragraph's runs) and the dirty walk (which resolves it from its
/// DOM ancestors) agree.
#[test]
fn open_overlay_inherits_direction_and_color_scheme_through_its_inline_run() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para, link, card, card_text) = {
        let mut tx = store.tx();
        let [p, link, label, card, card_text] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[link]);
        tx.set_children(link, &[label, card]);
        tx.set_children(card, &[card_text]);
        tx.edit::<Layout>(p).width(Length::points(320.0)).margin_top(Length::points(120.0));
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<DebugId>(link).id("api-link");
        tx.edit::<Layout>(link).direction(Direction::Rtl);
        tx.edit::<Visual>(link).color_scheme(ColorSchemeHint::Dark);
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<Overlay>(card)
            .layer(OverlayLayer::Popover)
            .anchor_id("api-link")
            .options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(200.0));
        tx.edit::<Visual>(card).background(CARD_BG);
        tx.edit::<TextContent>(card_text).text("Quick doc");
        tx.commit_into(&mut changes);
        (p, link, card, card_text)
    };
    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VIEWPORT);
    let mut comp = CompositorScene::new();
    sync(&store, &changes, &mut layout, &mut comp);
    assert_eq!(rtl_dark(&comp, para), (false, false), "the paragraph keeps the root's state");
    assert!(comp.chunk_for_node(link).is_none());
    assert_eq!(rtl_dark(&comp, card), (true, true), "full walk: the card inherits the link's");
    assert_eq!(rtl_dark(&comp, card_text), (true, true), "and passes it to its content");

    // A paint-only edit re-emits the card through the dirty walk: same inherited state.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).background(Rgba::rgb(37, 99, 235));
        tx.commit_into(&mut changes);
    }
    sync(&store, &changes, &mut layout, &mut comp);
    assert_eq!(rtl_dark(&comp, card), (true, true), "dirty walk matches the full walk");
    assert_eq!(rtl_dark(&comp, card_text), (true, true));

    // Reopening rebuilds the card's chunks through the full walk again.
    for options in [OverlayFlags::empty(), OverlayFlags::OPEN] {
        let mut tx = store.tx();
        tx.edit::<Overlay>(card).options(options);
        tx.commit_into(&mut changes);
        sync(&store, &changes, &mut layout, &mut comp);
    }
    assert_eq!(rtl_dark(&comp, card), (true, true));
    assert_eq!(rtl_dark(&comp, card_text), (true, true));
}

#[derive(Default)]
struct TextRectSink {
    paragraph_rects: Vec<LayoutRect>,
    text_rects: Vec<LayoutRect>,
}

impl ReplaySink for TextRectSink {
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn push_transform(&mut self, _: [f32; 6]) {}
    fn pop_transform(&mut self) {}
    fn push_clip(&mut self, _: LayoutRect, _: f32) {}
    fn pop_clip(&mut self) {}
    fn paint_local_op(&mut self, _: &CompositorScene, op: LocalPaintOp, _: f32, _: f32, _: f32, _: f32) {
        match op {
            LocalPaintOp::DrawParagraph { local_rect, .. } => self.paragraph_rects.push(local_rect),
            LocalPaintOp::DrawText { local_rect, .. } => self.text_rects.push(local_rect),
            _ => {}
        }
    }
    fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
    fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
}

/// Inside a padded parent (300px with 20px left+right padding => 260px content box), a 50%-wide
/// paragraph (`130px`) with 10% horizontal padding resolves `26px` insets and `78px` content width
/// identically across compositor `DrawParagraph`, `DrawText`, and hit-testing.
#[test]
fn padded_parent_percent_padding_paint_and_hit_test_agree() {
    use nativeview_tables::tables::{Interaction, Typography};
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para, link) = {
        let mut tx = store.tx();
        let [parent, para, link, plain] = [(); 4].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[para, plain]);
        tx.set_children(para, &[link]);
        tx.edit::<Layout>(parent)
            .width(Length::points(300.0))
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(20.0));
        tx.edit::<Layout>(para)
            .width(Length::percent(50.0))
            .padding_left(Length::percent(10.0))
            .padding_right(Length::percent(10.0));
        tx.edit::<Typography>(para).font_size(14.0).color(Rgba::rgb(10, 10, 10));
        tx.edit::<TextContent>(para).text("");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(link).focusable(true);
        tx.edit::<Typography>(link).font_weight(700).color(Rgba::rgb(0, 90, 200));
        tx.edit::<TextContent>(link).text("Link");
        tx.edit::<Layout>(plain)
            .width(Length::percent(50.0))
            .padding_left(Length::percent(10.0))
            .padding_right(Length::percent(10.0));
        tx.edit::<Typography>(plain).font_size(14.0).color(Rgba::rgb(10, 10, 10));
        tx.edit::<TextContent>(plain).text("Plain");
        tx.commit_into(&mut changes);
        (para, link)
    };
    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VIEWPORT);
    let mut comp = CompositorScene::new();
    sync(&store, &changes, &mut layout, &mut comp);

    let mut sink = TextRectSink::default();
    replay_scene_into(&comp, &mut sink);
    assert_eq!(sink.paragraph_rects.len(), 1, "expected 1 DrawParagraph op: {:?}", sink.paragraph_rects);
    assert_eq!(sink.text_rects.len(), 1, "expected 1 DrawText op: {:?}", sink.text_rects);
    for (kind, r) in [("DrawParagraph", sink.paragraph_rects[0]), ("DrawText", sink.text_rects[0])] {
        assert!((r.x - 26.0).abs() <= 0.5 && (r.width - 78.0).abs() <= 0.5, "{kind} rect must use 26px inset / 78px content width: {r:?}");
    }
    let pr = layout.layout_of(para).expect("para rect");
    let mid_y = pr.y + pr.height * 0.5;
    assert_eq!(layout.hit_test_painted(&store, 38.0, mid_y), Some(para), "padding zone must hit para");
    assert_eq!(layout.hit_test_painted(&store, 50.0, mid_y), Some(link), "content origin (20+26+4) must hit link");
}

#[test]
fn dark_mode_oracle_and_compositor_paragraph_parity() {
    use nativeview_compositor::paragraph_arena::build_oracle_paragraph;
    use nativeview_compositor::{NoFrameHooks, ResolvedChunkText};
    use nativeview_tables::media::MediaEnv;
    use nativeview_tables::tables::{TextAlign, Typography};

    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (dark_para, light_para) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));

        let dark_wrap = tx.create();
        tx.edit::<Visual>(dark_wrap).color_scheme(ColorSchemeHint::Dark);
        let dark_para = tx.create();
        tx.edit::<Layout>(dark_para).width(Length::points(240.0));
        tx.edit::<Typography>(dark_para).font_size(14.0).color(Rgba::rgb(240, 240, 240));
        tx.edit::<TextContent>(dark_para).text("Dark ");
        let dark_span = tx.create();
        tx.edit::<Typography>(dark_span).font_weight(700);
        tx.edit::<TextContent>(dark_span).text("paragraph");
        tx.set_children(dark_para, &[dark_span]);
        tx.set_children(dark_wrap, &[dark_para]);

        let light_wrap = tx.create();
        tx.edit::<Visual>(light_wrap).color_scheme(ColorSchemeHint::Light);
        let light_para = tx.create();
        tx.edit::<Layout>(light_para).width(Length::points(240.0));
        tx.edit::<Typography>(light_para).font_size(14.0).color(Rgba::rgb(20, 20, 20));
        tx.edit::<TextContent>(light_para).text("Light ");
        let light_span = tx.create();
        tx.edit::<Typography>(light_span).font_weight(700);
        tx.edit::<TextContent>(light_span).text("paragraph");
        tx.set_children(light_para, &[light_span]);
        tx.set_children(light_wrap, &[light_para]);

        tx.set_children(NodeId::ROOT, &[dark_wrap, light_wrap]);
        tx.commit_into(&mut changes);
        (dark_para, light_para)
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(VIEWPORT);
    layout.set_media_env(MediaEnv { dark_mode: true, ..MediaEnv::default() });
    let mut comp = CompositorScene::new();
    sync(&store, &changes, &mut layout, &mut comp);

    #[derive(Default)]
    struct ParaSink {
        found: Vec<(NodeId, bool, u64)>,
    }
    impl ReplaySink for ParaSink {
        fn push_opacity(&mut self, _: f32) {}
        fn pop_opacity(&mut self) {}
        fn push_transform(&mut self, _: [f32; 6]) {}
        fn pop_transform(&mut self) {}
        fn push_clip(&mut self, _: LayoutRect, _: f32) {}
        fn pop_clip(&mut self) {}
        fn paint_local_op(&mut self, scene: &CompositorScene, op: LocalPaintOp, _: f32, _: f32, _: f32, _: f32) {
            if let LocalPaintOp::DrawParagraph { para_slot, paint_hash, .. } = op {
                let p = scene.arenas().paragraph(para_slot).expect("paragraph slot");
                assert_eq!(p.paint_hash, paint_hash);
                self.found.push((p.span.owner_node_id, p.dark_scheme, paint_hash));
            }
        }
        fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {}
        fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {}
    }

    let mut sink = ParaSink::default();
    replay_scene_into(&comp, &mut sink);

    for (id, expected_dark, color) in [
        (dark_para, true, ColorRgba::rgb(240, 240, 240)),
        (light_para, false, ColorRgba::rgb(20, 20, 20)),
    ] {
        let rt = ResolvedChunkText {
            font_size: 14.0,
            font_weight: 400,
            text_align: TextAlign::Start,
            text_color: color,
            font_variations: nativeview_store::ResourceId::NONE,
        };
        let oracle = build_oracle_paragraph(&store, &layout, None, &NoFrameHooks, id, rt)
            .expect("oracle paragraph");
        let &(_, retained_dark, retained_hash) = sink
            .found
            .iter()
            .find(|&&(nid, _, _)| nid == id)
            .expect("expected DrawParagraph op for paragraph");
        assert_eq!(oracle.dark_scheme, expected_dark);
        assert_eq!(retained_dark, expected_dark);
        assert_eq!(
            oracle.paint_hash, retained_hash,
            "oracle and compositor paragraph paint_hash must match for dark_scheme={expected_dark}"
        );
    }
}
