//! Zero-copy top-layer [`NveOverlayItem`] record published on [`super::NveSceneView::overlays`],
//! with its typed [`NveOverlayFlags`] / [`NveOverlayLayer`] fields.

use nve_abi_macros::NveAbi;

use crate::id::NodeId;

use super::{
    NVE_OVERLAY_FLAG_BACKDROP_SCRIM, NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE,
    NVE_OVERLAY_FLAG_LIGHT_DISMISS, NVE_OVERLAY_FLAG_MASK, NVE_OVERLAY_FLAG_MODAL,
    NVE_OVERLAY_LAYER_MAX, NVE_OVERLAY_LAYER_MENU, NVE_OVERLAY_LAYER_MODAL,
    NVE_OVERLAY_LAYER_POPOVER, NVE_OVERLAY_LAYER_TOOLTIP,
};

crate::define_bitflags! {
    /// `NVE_OVERLAY_FLAG_*` bitflags of one [`NveOverlayItem`] (C: `typedef uint16_t NveOverlayFlags`).
    #[derive(Default, NveAbi)]
    #[nve_abi(name = "NveOverlayFlags")]
    pub struct NveOverlayFlags(u16) {
        /// Blocks background pointer, scroll, focus, and a11y; owns close requests beneath it.
        const MODAL = NVE_OVERLAY_FLAG_MODAL;
        /// Paint a viewport backdrop scrim of [`NveOverlayItem::backdrop_color`] behind the overlay.
        const BACKDROP_SCRIM = NVE_OVERLAY_FLAG_BACKDROP_SCRIM;
        /// Outside/backdrop press emits `Custom { name: "close" }`.
        const LIGHT_DISMISS = NVE_OVERLAY_FLAG_LIGHT_DISMISS;
        /// Target of an unconsumed close request (`Escape` / `GoBack` key down).
        const CLOSE_ON_ESCAPE = NVE_OVERLAY_FLAG_CLOSE_ON_ESCAPE;
    }
}

const _: () = assert!(NveOverlayFlags::ALL.bits() == NVE_OVERLAY_FLAG_MASK);

/// Semantic top-layer tier of one [`NveOverlayItem`] (C: `typedef uint8_t NveOverlayLayer`),
/// `0..=NVE_OVERLAY_LAYER_MAX`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, NveAbi)]
#[nve_abi(name = "NveOverlayLayer")]
pub struct NveOverlayLayer(pub u8);

impl NveOverlayLayer {
    pub const POPOVER: Self = Self(NVE_OVERLAY_LAYER_POPOVER);
    pub const MODAL: Self = Self(NVE_OVERLAY_LAYER_MODAL);
    pub const TOOLTIP: Self = Self(NVE_OVERLAY_LAYER_TOOLTIP);
    pub const MENU: Self = Self(NVE_OVERLAY_LAYER_MENU);
    pub const MAX: Self = Self(NVE_OVERLAY_LAYER_MAX);

    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// `true` for a layer `0..=NVE_OVERLAY_LAYER_MAX` (readers reject anything else).
    #[inline(always)]
    pub const fn is_valid(self) -> bool {
        self.0 <= NVE_OVERLAY_LAYER_MAX
    }
}

/// Resolved viewport-space geometry, layer, flags, and backdrop color of one open top-layer
/// `Overlay` (32 bytes, `align = 4`, identical across 32-bit and 64-bit ABIs, zero padding).
///
/// Entries in `NveSceneView::overlays` are ordered back-to-front in deterministic document
/// paint order matching `LaidOutScene::open_overlays()`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NveAbi)]
#[nve_abi(size = 32)]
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
    /// `NVE_OVERLAY_FLAG_*` bitflags; bits outside `NVE_OVERLAY_FLAG_MASK` are invalid.
    #[nve_abi(offset = 20)]
    pub flags: NveOverlayFlags,
    /// `NVE_OVERLAY_LAYER_*` tier; values above `NVE_OVERLAY_LAYER_MAX` are invalid.
    #[nve_abi(offset = 22)]
    pub layer: NveOverlayLayer,
    /// Explicit zero padding (`0`).
    #[nve_abi(offset = 23)]
    pub _pad: u8,
    /// Backdrop scrim color, RGBA8888 (`r | g << 8 | b << 16 | a << 24`, like
    /// `NveTextRun::color`); meaningful only with `NVE_OVERLAY_FLAG_BACKDROP_SCRIM`.
    #[nve_abi(offset = 24)]
    pub backdrop_color: u32,
    /// Live `NodeId` of the overlay's resolved anchor (`Overlay::anchor_id`), or `0` when
    /// unanchored. A press on the anchor never light-dismisses the overlay.
    #[nve_abi(offset = 28)]
    pub anchor_node_id: NodeId,
}
