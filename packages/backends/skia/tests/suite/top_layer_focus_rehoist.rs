//! A `:focus` pseudo-state `display: none` on a top-layer root's ancestor re-hoists outside a
//! commit (`InteractionChange::relayout`): the Skia focus path must resync its retained scene, so
//! the hidden modal stops painting immediately and paints again on blur (R3 review P1-B).

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{FocusModality, InteractionState, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Responsive, Visual,
    register_core_tables,
};

const RED: (u8, u8, u8) = (220, 38, 38);

#[test]
fn focus_state_rule_hiding_a_modal_ancestor_resyncs_the_retained_scene() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (wrap, modal) = {
        let mut tx = store.tx();
        let wrap = tx.create();
        tx.edit::<Interaction>(wrap).focusable(true);
        let mut hide = RowPatch::new();
        hide.set(Layout::DISPLAY, Display::None);
        tx.set_resource(
            wrap,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::state(InteractionState::FOCUS, hide)])),
        );
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(modal)
            .background(Rgba::rgb(RED.0, RED.1, RED.2));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.set_children(wrap, &[modal]);
        tx.set_children(NodeId::ROOT, &[wrap]);
        tx.commit_into(&mut changes);
        (wrap, modal)
    };
    let mut skia = SkiaBackend::new();
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 100.0,
            height: 100.0,
            scale_factor: 1.0,
        },
    );
    skia.commit(&store, &changes).unwrap();
    let mut px = PixelBuffer::new(100, 100);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(px.get_rgb(50, 50), Some(RED), "the centered modal paints");

    // Focusing `wrap` hides it (`:focus { display: none }`): no commit follows, so only the
    // focus path's relayout outcome can drop the modal from the retained scene.
    skia.set_focused_node_with_modality(&store, Some(wrap), FocusModality::Keyboard);
    assert!(skia.layout_tree().scene().top_layer().hoisted().is_empty());
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_ne!(
        px.get_rgb(50, 50),
        Some(RED),
        "the retained scene must stop painting the modal hidden by `:focus`"
    );
    assert_eq!(skia.layout_tree().scene().topmost_modal(), None);

    skia.set_focused_node_with_modality(&store, None, FocusModality::Keyboard);
    assert_eq!(skia.layout_tree().scene().top_layer().hoisted(), &[modal]);
    skia.rasterize(&mut px, ColorRgba::BLACK);
    assert_eq!(
        px.get_rgb(50, 50),
        Some(RED),
        "blur re-hoists and repaints the modal"
    );
}
