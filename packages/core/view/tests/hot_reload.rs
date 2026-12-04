use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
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

    surface.reconcile(1);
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
    surface.reconcile(2);
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "after-hot-patch"
    );

    // Unmount anchored subtree via `Show`: reverse index evicts node in O(1).
    surface.run_in_runtime(|| show_h.borrow().expect("show").set(false));
    surface.reconcile(3);
    assert_eq!(surface.hot_patch_index().bound_node_count(), 0);
    assert!(surface
        .hot_patch_index()
        .nodes_for(AnchorKey::new(ANCHOR_KEY))
        .is_empty());
}
