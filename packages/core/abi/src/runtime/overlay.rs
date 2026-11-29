//! Zero-copy top-layer [`NveOverlayItem`] record published on [`super::NveSceneView::overlays`].

use core::mem::{align_of, offset_of, size_of};

use nve_abi_macros::NveAbi;

use crate::id::NodeId;

/// Resolved viewport-space geometry and layer flags for one open top-layer `Overlay`
/// (24 bytes, `align = 4`, identical across 32-bit and 64-bit ABIs, zero padding).
///
/// Entries in `NveSceneView::overlays` are ordered back-to-front in deterministic document
/// paint order matching `LaidOutScene::open_overlays()`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NveAbi)]
#[nve_abi(size = 24)]
pub struct NveOverlayItem {
    /// Live `NodeId` (`generation << 24 | index`) of the open top-layer overlay root.
    #[nve_abi(offset = 0)]
    pub node_id: NodeId,
    /// Resolved viewport-space top-layer origin X (logical points).
    #[nve_abi(offset = 4)]
    pub x: f32,
    /// Resolved viewport-space top-layer origin Y (logical points).
    #[nve_abi(offset = 8)]
    pub y: f32,
    /// Resolved viewport-space top-layer width (logical points).
    #[nve_abi(offset = 12)]
    pub width: f32,
    /// Resolved viewport-space top-layer height (logical points).
    #[nve_abi(offset = 16)]
    pub height: f32,
    /// `NVE_OVERLAY_FLAG_*` bitflags (`MODAL`, `BACKDROP_SCRIM`, `LIGHT_DISMISS`).
    #[nve_abi(offset = 20)]
    pub flags: u16,
    /// `OverlayLayer` discriminant (`0 = Popover`, `1 = Modal`, `2 = Tooltip`, `3 = Menu`).
    #[nve_abi(offset = 22)]
    pub layer: u8,
    /// Explicit zero padding (`0`).
    #[nve_abi(offset = 23)]
    pub _pad: u8,
}

const _: () = {
    assert!(size_of::<NveOverlayItem>() == 24);
    assert!(align_of::<NveOverlayItem>() == 4);
    assert!(offset_of!(NveOverlayItem, node_id) == 0);
    assert!(offset_of!(NveOverlayItem, x) == 4);
    assert!(offset_of!(NveOverlayItem, y) == 8);
    assert!(offset_of!(NveOverlayItem, width) == 12);
    assert!(offset_of!(NveOverlayItem, height) == 16);
    assert!(offset_of!(NveOverlayItem, flags) == 20);
    assert!(offset_of!(NveOverlayItem, layer) == 22);
    assert!(offset_of!(NveOverlayItem, _pad) == 23);
};
