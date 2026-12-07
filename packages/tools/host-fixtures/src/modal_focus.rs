//! `modal_focus_0..8.nv02` + `modal_focus.ids`: multi-frame top-layer focus contract sequence
//! built on the production `NodeStore` + `WireEncoder` for live host suites (Flutter, etc.):
//! 0. all overlays closed (focus `opener`)
//! 1. `outer_modal` opens -> traps into `outer_btn`
//! 2. `inner_modal` opens (nested modal) -> traps into `inner_btn`
//! 3. `inner_modal` closes -> restores `outer_btn`
//! 4. `popover` opens inside `outer_modal` -> focus moves into `pop_btn`
//! 5. `popover` closes -> restores `outer_btn`
//! 6. `outer_modal` closes -> restores `opener`
//! 7. `outer_modal` reopens -> traps into `outer_btn`
//! 8. `outer_modal` closes while `opener` is removed -> blurs to `0`

use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
};

pub(crate) struct ModalFocus {
    pub opener: NodeId,
    pub outer_modal: NodeId,
    pub outer_btn: NodeId,
    pub inner_modal: NodeId,
    pub inner_btn: NodeId,
    pub popover: NodeId,
    pub pop_btn: NodeId,
}

fn make_box(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let n = tx.create();
    tx.edit::<Layout>(n)
        .width(Length::points(w))
        .height(Length::points(h))
        .flex_shrink(0.0);
    n
}

fn make_btn(tx: &mut Transaction<'_>, w: f32, h: f32) -> NodeId {
    let n = make_box(tx, w, h);
    tx.edit::<Interaction>(n).focusable(true);
    n
}

pub(crate) fn keyframe(tx: &mut Transaction<'_>) -> ModalFocus {
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
    let opener = make_btn(tx, 100.0, 36.0);
    let outer_modal = make_box(tx, 280.0, 200.0);
    tx.edit::<Overlay>(outer_modal)
        .layer(OverlayLayer::Modal)
        .options(OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS);
    let outer_btn = make_btn(tx, 100.0, 36.0);

    let inner_modal = make_box(tx, 180.0, 120.0);
    tx.edit::<Overlay>(inner_modal)
        .layer(OverlayLayer::Modal)
        .options(OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS);
    let inner_btn = make_btn(tx, 100.0, 36.0);

    let popover = make_box(tx, 120.0, 72.0);
    tx.edit::<Overlay>(popover)
        .layer(OverlayLayer::Popover)
        .options(OverlayFlags::LIGHT_DISMISS);
    let pop_btn = make_btn(tx, 90.0, 32.0);

    tx.set_children(inner_modal, &[inner_btn]);
    tx.set_children(popover, &[pop_btn]);
    tx.set_children(outer_modal, &[outer_btn, inner_modal, popover]);
    tx.set_children(NodeId::ROOT, &[opener, outer_modal]);
    ModalFocus { opener, outer_modal, outer_btn, inner_modal, inner_btn, popover, pop_btn }
}

pub(crate) fn set_open(tx: &mut Transaction<'_>, id: NodeId, open: bool, modal: bool) {
    let base = if modal {
        OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS
    } else {
        OverlayFlags::LIGHT_DISMISS
    };
    tx.edit::<Overlay>(id).options(if open { base | OverlayFlags::OPEN } else { base });
}
