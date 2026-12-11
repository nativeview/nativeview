//! An `nv.overlay` card mounted or reparented under an inline run in a steady-state frame (the
//! inheritance walk already ran, so edits take the localized path) inherits through the run:
//! its `resolved_text` / `resolved_rtl` follow the link and its own paragraph compiles with them.

use nativeview_abi::NV_BASE_DIR_RTL;
use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    Direction, Layout, Overlay, OverlayFlags, OverlayLayer, TextContent, Typography,
};

const VP: Viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };

fn frame(store: &NodeStore, changes: &ChangeSet, layout: &mut TaffyStoreLayout) {
    layout.sync_changes(store, changes);
    assert!(layout.compute_layout(store, NodeId::ROOT, VP));
}

/// An open card with one text child; returns `(card, text)`.
fn card(tx: &mut Transaction<'_>, text: &str) -> (NodeId, NodeId) {
    let [card, card_text] = [(); 2].map(|_| tx.create());
    tx.set_children(card, &[card_text]);
    tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
    tx.edit::<Layout>(card).width(Length::points(200.0));
    tx.edit::<TextContent>(card_text).text(text);
    (card, card_text)
}

/// The card content inherits the rtl, 24pt link: resolved state and its compiled paragraph.
fn assert_inherits_link(layout: &TaffyStoreLayout, store: &NodeStore, card: NodeId, text: NodeId, s: &str) {
    for id in [card, text] {
        assert_eq!(layout.resolved_text(id).font_size, 24.0, "{id:?} inherits the link's font size");
        assert!(layout.resolved_rtl(id), "{id:?} inherits the link's direction");
    }
    let paras = layout.paragraphs();
    assert_eq!(paras.paragraph_text_str(store, text), Some(s));
    let runs = paras.paragraph_runs_slice(text);
    assert!(!runs.is_empty() && runs.iter().all(|r| r.font_size == 24.0), "{runs:?}");
    assert_eq!(paras.paragraph_of(text).expect("span").base_direction, NV_BASE_DIR_RTL);
    let r = layout.layout_of(text).expect("card text box");
    assert!(r.width > 0.0 && r.height > 0.0, "{r:?}");
}

#[test]
fn overlay_mounted_or_reparented_under_inline_run_inherits_through_it() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();

    // p: "See " + link(rtl, 24pt)["MemoryCameraBackend"]; p2: other(14pt)["Other", B].
    let (p, link, label, other, other_label, (b, b_text)) = {
        let mut tx = store.tx();
        let [p, link, label, p2, other, other_label] = [(); 6].map(|_| tx.create());
        let b = card(&mut tx, "Moved");
        tx.set_children(NodeId::ROOT, &[p, p2]);
        tx.set_children(p, &[link]);
        tx.set_children(link, &[label]);
        tx.set_children(p2, &[other]);
        tx.set_children(other, &[other_label, b.0]);
        for para in [p, p2] {
            tx.edit::<Layout>(para).width(Length::points(320.0));
        }
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<TextContent>(p2).text("And ");
        tx.edit::<Typography>(link).font_size(24.0);
        tx.edit::<Layout>(link).direction(Direction::Rtl);
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<Typography>(other).font_size(14.0);
        tx.edit::<TextContent>(other_label).text("Other");
        tx.commit_into(&mut changes);
        (p, link, label, other, other_label, b)
    };
    frame(&store, &changes, &mut layout);
    assert!(layout.inherit_walk_count() > 0, "steady state: later edits walk locally");
    assert_eq!(layout.resolved_text(b_text).font_size, 14.0);
    assert!(!layout.resolved_rtl(b_text));

    // 1. A newly created card mounted under the link.
    let full_walks = layout.full_inherit_walk_count();
    let (a, a_text) = {
        let mut tx = store.tx();
        let a = card(&mut tx, "Mounted");
        tx.set_children(link, &[label, a.0]);
        tx.commit_into(&mut changes);
        a
    };
    frame(&store, &changes, &mut layout);
    assert_inherits_link(&layout, &store, a, a_text, "Mounted");
    assert_eq!(layout.full_inherit_walk_count(), full_walks, "the mount walks from its paragraph");
    assert_eq!(layout.paragraphs().paragraph_text_str(&store, p), Some("See MemoryCameraBackend"));

    // 2. An existing card reparented from another paragraph's run to the link.
    {
        let mut tx = store.tx();
        tx.set_children(other, &[other_label]);
        tx.set_children(link, &[label, a, b]);
        tx.commit_into(&mut changes);
    }
    frame(&store, &changes, &mut layout);
    assert_inherits_link(&layout, &store, b, b_text, "Moved");
    assert_inherits_link(&layout, &store, a, a_text, "Mounted");
    assert_eq!(layout.full_inherit_walk_count(), full_walks, "the reparent walks locally");

    // 3. Moving it back restores the other run's inheritance.
    {
        let mut tx = store.tx();
        tx.set_children(link, &[label, a]);
        tx.set_children(other, &[other_label, b]);
        tx.commit_into(&mut changes);
    }
    frame(&store, &changes, &mut layout);
    assert_eq!(layout.resolved_text(b_text).font_size, 14.0);
    assert!(!layout.resolved_rtl(b) && !layout.resolved_rtl(b_text));
    let runs = layout.paragraphs().paragraph_runs_slice(b_text);
    assert!(runs.iter().all(|r| r.font_size == 14.0), "{runs:?}");
}
