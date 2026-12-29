//! A `text-overflow` cut changes what a paragraph paints, never what AccessKit reads: with a
//! geometry provider backed by the scene's `ParagraphStore` (as the Skia shell's), the accessible
//! value of a cut paragraph is its full logical text for 1-run and multi-run paragraphs.

use std::num::NonZeroU16;

use accesskit::TreeUpdate;
use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout, paragraph_text_str};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{
    Layout, TextContent, TextOverflow, Typography, WhiteSpace, core_realization_order,
};

/// Accessibility geometry over a real `LaidOutScene`, resolving paragraph text from its store.
struct SceneGeo<'a> {
    store: &'a NodeStore,
    scene: &'a LaidOutScene<TaffyStoreLayout>,
}

impl A11yGeometryProvider for SceneGeo<'_> {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.scene.layout_of(id)
    }

    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        self.scene.style_cascade().is_display_none(store, id)
    }

    fn paragraph_text(&self, paragraph_id: NodeId) -> Option<&str> {
        self.scene.paragraphs()?.paragraph_text_str(self.store, paragraph_id)
    }

    fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        self.scene.paragraphs()?.owner_paragraph(id)
    }
}

fn clamp(tx: &mut Transaction<'_>, id: NodeId, width: f32) {
    tx.edit::<Layout>(id).width(Length::points(width));
    tx.edit::<Typography>(id)
        .font_size(10.0)
        .max_lines(NonZeroU16::new(1))
        .white_space(WhiteSpace::NoWrap)
        .text_overflow(TextOverflow::Ellipsis);
}

/// The AccessKit label or value of `id` in a full tree update.
fn spoken(store: &NodeStore, scene: &LaidOutScene<TaffyStoreLayout>, id: NodeId) -> String {
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = SceneGeo { store, scene };
    let update: TreeUpdate = bridge.build_full_tree_update(store, &geo, "Truncation");
    let ak = bridge.encode_store_node_id(id);
    let node = &update.nodes.iter().find(|(nid, _)| *nid == ak).expect("node in tree").1;
    node.value().or(node.label()).expect("text node is named").to_owned()
}

fn painted(store: &NodeStore, scene: &LaidOutScene<TaffyStoreLayout>, id: NodeId) -> String {
    let view = scene
        .paragraphs()
        .expect("paragraphs")
        .paragraph_view(store, id)
        .expect("paragraph view");
    paragraph_text_str(&view).to_owned()
}

#[test]
fn cut_paragraphs_expose_their_full_text_to_accesskit() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (single, multi) = {
        let mut tx = store.tx();
        let [single, multi, a, b] = [(); 4].map(|_| tx.create());
        clamp(&mut tx, single, 60.0);
        tx.edit::<TextContent>(single).text("Hello wonderful world, read me in full");
        clamp(&mut tx, multi, 60.0);
        tx.edit::<TextContent>(multi).text("Read ");
        tx.edit::<TextContent>(a).text("the full article");
        tx.edit::<Typography>(a).font_weight(700);
        tx.edit::<TextContent>(b).text(" today");
        tx.set_children(multi, &[a, b]);
        tx.set_children(NodeId::ROOT, &[single, multi]);
        tx.commit_into(&mut changes);
        (single, multi)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    for (id, full) in [(single, "Hello wonderful world, read me in full"), (multi, "Read the full article today")] {
        let cut = painted(&store, &scene, id);
        assert!(cut.ends_with('\u{2026}') && cut.len() < full.len(), "{cut:?} is painted cut");
        assert_eq!(spoken(&store, &scene, id), full, "AccessKit reads the logical text, not {cut:?}");
    }

    // Widened so it fits: painted and spoken text agree.
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(single).width(Length::points(2000.0));
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    assert_eq!(painted(&store, &scene, single), "Hello wonderful world, read me in full");
    assert_eq!(spoken(&store, &scene, single), "Hello wonderful world, read me in full");
}
