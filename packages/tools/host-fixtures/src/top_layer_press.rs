//! `top_layer_press.nv02` + `top_layer_press.ids`: the top-layer press host contract on a real
//! scene. An open light-dismiss popover anchored to `anchor`; a focusable `button` outside it; an
//! open MANUAL toast with `pointer-events: none` painted over the button. A primary press on the
//! button's center must hit the button (the runtime's `hit_test_painted` skips the toast), so the
//! popover light-dismisses and the button takes focus; a hit test that ignores `pointer-events`
//! lands inside the toast instead (an open overlay: nothing closes).

use nativeview_store::{Length, NodeId, Rgba, Transaction};
use nativeview_tables::tables::{
    DebugId, FlexDirection, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    OverlayPlacement, PointerEvents, Position, Visual,
};

pub(crate) struct TopLayerPress {
    pub anchor: NodeId,
    pub popover: NodeId,
    pub button: NodeId,
    pub toast: NodeId,
}

pub(crate) fn keyframe(tx: &mut Transaction<'_>) -> TopLayerPress {
    tx.edit::<Layout>(NodeId::ROOT)
        .flex_direction(FlexDirection::Column);
    let anchor = tx.create();
    tx.edit::<Layout>(anchor)
        .width(Length::points(120.0))
        .height(Length::points(36.0))
        .flex_shrink(0.0);
    tx.edit::<DebugId>(anchor).id("tlp-anchor");

    let popover = tx.create();
    tx.edit::<Layout>(popover)
        .width(Length::points(180.0))
        .height(Length::points(80.0));
    tx.edit::<Visual>(popover)
        .background(Rgba::new(255, 255, 255, 255));
    tx.edit::<Overlay>(popover)
        .layer(OverlayLayer::Popover)
        .anchor_id("tlp-anchor")
        .placement(OverlayPlacement::BottomStart)
        .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS);

    let spacer = tx.create();
    tx.edit::<Layout>(spacer)
        .height(Length::points(240.0))
        .flex_shrink(0.0);

    let button = tx.create();
    tx.edit::<Layout>(button)
        .width(Length::points(200.0))
        .height(Length::points(48.0))
        .flex_shrink(0.0);
    tx.edit::<Visual>(button)
        .background(Rgba::new(37, 99, 235, 255));
    tx.edit::<Interaction>(button).focusable(true);
    tx.edit::<DebugId>(button).id("tlp-button");

    let toast = tx.create();
    tx.edit::<Layout>(toast)
        .position(Position::Fixed)
        .inset_top(Length::points(200.0))
        .inset_left(Length::points(0.0))
        .width(Length::points(390.0))
        .height(Length::points(200.0));
    tx.edit::<Visual>(toast)
        .background(Rgba::new(15, 23, 42, 128));
    tx.edit::<Interaction>(toast)
        .pointer_events(Some(PointerEvents::None));
    tx.edit::<Overlay>(toast)
        .layer(OverlayLayer::Popover)
        .options(OverlayFlags::OPEN | OverlayFlags::MANUAL);

    tx.set_children(NodeId::ROOT, &[anchor, popover, spacer, button, toast]);
    TopLayerPress {
        anchor,
        popover,
        button,
        toast,
    }
}
