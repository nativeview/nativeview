use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::HotPatchMsg;
use nativeview_hot_reload::AnchorKey;
use nativeview_reactive::Signal;
use nativeview_tables::tables::TextContent;
use nativeview_view::prelude::*;

#[test]
fn anchored_view_registers_patches_in_o1_and_unbinds_on_unmount() {
    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sh = Rc::clone(&show_h);
    const ANCHOR_KEY: u64 = 0xCAFE_BABE_1234_5678;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sh.borrow_mut() = Some(show);
        Node::new().child(Show::new(show, || {
            AnchoredView::new(ANCHOR_KEY, Node::new().child(Text("before")))
        }))
    });

    surface.reconcile(FrameId(1));
    assert_eq!(surface.hot_patch_index().bound_node_count(), 1);
    let bound = surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(ANCHOR_KEY));
    assert_eq!(bound.len(), 1);
    let anchored_node = bound[0];
    let text_node = surface.store().children(anchored_node)[0];
    assert_eq!(surface.store().row::<TextContent>(text_node).text(), "before");

    // Queue O(1) hot patch and drain on next reconcile.
    let patch = HotPatchMsg::TemplatePatch {
        generation: 1,
        template_key: ANCHOR_KEY,
        node_path: Vec::new(),
        target_test_id: None,
        row_patch_words: Vec::new(),
        text_updates: vec![(0, "after-hot-patch".into())],
        text_replacements: Vec::new(),
    };
    assert!(surface.enqueue_hot_patch(&patch));
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "after-hot-patch"
    );

    // Unmount anchored subtree via `Show`: reverse index evicts node in O(1).
    surface.run_in_runtime(|| show_h.borrow().expect("show").set(false));
    surface.reconcile(FrameId(3));
    assert_eq!(surface.hot_patch_index().bound_node_count(), 0);
    assert!(surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(ANCHOR_KEY))
        .is_empty());
}

#[test]
fn nested_anchored_view_keeps_innermost_anchor_key() {
    const OUTER_KEY: u64 = 0x1111_2222_3333_4444;
    const INNER_KEY: u64 = 0x5555_6666_7777_8888;
    const SIBLING_OUTER: u64 = 0x9999_AAAA_BBBB_CCCC;
    const SIBLING_INNER: u64 = 0xDDDD_EEEE_FFFF_0001;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .child(AnchoredView::new(
                OUTER_KEY,
                AnchoredView::new(INNER_KEY, Node::new().child(Text("inner"))),
            ))
            .child(AnchoredView::new(
                SIBLING_OUTER,
                (
                    AnchoredView::new(SIBLING_INNER, Node::new()),
                    Node::new(),
                ),
            ))
    });

    surface.reconcile(FrameId(1));

    // Nested single-node AnchoredView: innermost key wins and outer does not overwrite it.
    let inner_nodes = surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(INNER_KEY));
    assert_eq!(inner_nodes.len(), 1);
    assert_eq!(
        surface.hot_patch_index().anchor_of(inner_nodes[0]),
        Some(AnchorKey::new(INNER_KEY))
    );
    assert!(surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(OUTER_KEY))
        .is_empty());

    // Sibling case: inner claims the first node, outer claims the unanchored second sibling.
    let sib_inner = surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(SIBLING_INNER));
    let sib_outer = surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(SIBLING_OUTER));
    assert_eq!(sib_inner.len(), 1);
    assert_eq!(sib_outer.len(), 1);
    assert_ne!(sib_inner[0], sib_outer[0]);
}
