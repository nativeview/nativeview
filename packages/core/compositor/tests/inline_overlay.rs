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
