//! Zero-copy top-layer [`NvOverlayItem`] record published on [`super::NvSceneView::overlays`],
//! with its typed [`NvOverlayFlags`] / [`NvOverlayLayer`] fields.

use nativeview_abi_macros::NvAbi;

use crate::id::NodeId;

use super::{
    NV_OVERLAY_FLAG_BACKDROP_SCRIM, NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE,
    NV_OVERLAY_FLAG_LIGHT_DISMISS, NV_OVERLAY_FLAG_MASK, NV_OVERLAY_FLAG_MODAL,
    NV_OVERLAY_FLAG_NATIVE, NV_OVERLAY_LAYER_HINT, NV_OVERLAY_LAYER_MAX, NV_OVERLAY_LAYER_MENU,
    NV_OVERLAY_LAYER_MODAL, NV_OVERLAY_LAYER_POPOVER, NV_OVERLAY_LAYER_TOAST,
};

crate::define_bitflags! {
    /// `NV_OVERLAY_FLAG_*` bitflags of one [`NvOverlayItem`] (C: `typedef uint16_t NvOverlayFlags`).
    #[derive(Default, NvAbi)]
    #[nativeview_abi(name = "NvOverlayFlags")]
    pub struct NvOverlayFlags(u16) {
        /// Blocks background pointer, scroll, focus, and a11y; owns close requests beneath it.
        const MODAL = NV_OVERLAY_FLAG_MODAL;
        /// Paint a viewport backdrop scrim of [`NvOverlayItem::backdrop_color`] behind the overlay.
        const BACKDROP_SCRIM = NV_OVERLAY_FLAG_BACKDROP_SCRIM;
        /// Outside/backdrop press emits `Custom { name: "close" }`.
        const LIGHT_DISMISS = NV_OVERLAY_FLAG_LIGHT_DISMISS;
        /// Target of an unconsumed close request (`Escape` / `GoBack` key down).
        const CLOSE_ON_ESCAPE = NV_OVERLAY_FLAG_CLOSE_ON_ESCAPE;
        /// Present in a platform-native OS popover window when supported by the host.
        const NATIVE = NV_OVERLAY_FLAG_NATIVE;
    }
}

const _: () = assert!(NvOverlayFlags::ALL.bits() == NV_OVERLAY_FLAG_MASK);

/// Semantic top-layer tier of one [`NvOverlayItem`] (C: `typedef uint8_t NvOverlayLayer`),
/// `0..=NV_OVERLAY_LAYER_MAX`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, NvAbi)]
#[nativeview_abi(name = "NvOverlayLayer")]
pub struct NvOverlayLayer(pub u8);

impl NvOverlayLayer {
    /// Anchored or manual popover layer ([`NV_OVERLAY_LAYER_POPOVER`]).
    pub const POPOVER: Self = Self(NV_OVERLAY_LAYER_POPOVER);
    /// Modal dialog/sheet layer ([`NV_OVERLAY_LAYER_MODAL`]).
    pub const MODAL: Self = Self(NV_OVERLAY_LAYER_MODAL);
    /// Hover/focus-triggered hint layer: tooltips and hover cards ([`NV_OVERLAY_LAYER_HINT`]).
    pub const HINT: Self = Self(NV_OVERLAY_LAYER_HINT);
    /// Context or dropdown menu layer ([`NV_OVERLAY_LAYER_MENU`]).
    pub const MENU: Self = Self(NV_OVERLAY_LAYER_MENU);
    /// Interactive notification toast layer hoisted above modals ([`NV_OVERLAY_LAYER_TOAST`]).
    pub const TOAST: Self = Self(NV_OVERLAY_LAYER_TOAST);
    /// Largest valid layer discriminant ([`NV_OVERLAY_LAYER_MAX`]).
    pub const MAX: Self = Self(NV_OVERLAY_LAYER_MAX);

    /// Returns the raw `u8` overlay layer discriminant.
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// `true` for a layer `0..=NV_OVERLAY_LAYER_MAX` (readers reject anything else).
    #[inline(always)]
    pub const fn is_valid(self) -> bool {
        self.0 <= NV_OVERLAY_LAYER_MAX
    }
}

/// Resolved viewport-space geometry, layer, flags, and backdrop color of one open top-layer
/// `Overlay` (32 bytes, `align = 4`, identical across 32-bit and 64-bit ABIs, zero padding).
///
/// Entries in `NvSceneView::overlays` are ordered back-to-front in deterministic document
/// paint order matching `LaidOutScene::open_overlays()`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 32)]
pub struct NvOverlayItem {
    /// Live `NodeId` (`generation << 24 | index`) of the open top-layer overlay root.
    #[nativeview_abi(offset = 0)]
    pub node_id: NodeId,
    /// Resolved viewport-space top-layer origin X (logical points).
    #[nativeview_abi(offset = 4)]
    pub x: f32,
    /// Resolved viewport-space top-layer origin Y (logical points).
    #[nativeview_abi(offset = 8)]
    pub y: f32,
    /// Resolved viewport-space top-layer width (logical points).
    #[nativeview_abi(offset = 12)]
    pub width: f32,
    /// Resolved viewport-space top-layer height (logical points).
    #[nativeview_abi(offset = 16)]
    pub height: f32,
    /// `NV_OVERLAY_FLAG_*` bitflags; bits outside `NV_OVERLAY_FLAG_MASK` are invalid.
    #[nativeview_abi(offset = 20)]
    pub flags: NvOverlayFlags,
    /// `NV_OVERLAY_LAYER_*` tier; values above `NV_OVERLAY_LAYER_MAX` are invalid.
    #[nativeview_abi(offset = 22)]
    pub layer: NvOverlayLayer,
    /// Resolved `OverlayPlacement` discriminant (`0..=NV_OVERLAY_PLACEMENT_MAX`) after collision flipping.
    #[nativeview_abi(offset = 23)]
    pub placement: u8,
    /// Backdrop scrim color, RGBA8888 (`r | g << 8 | b << 16 | a << 24`, like
    /// `NvTextRun::color`); meaningful only with `NV_OVERLAY_FLAG_BACKDROP_SCRIM`.
    #[nativeview_abi(offset = 24)]
    pub backdrop_color: u32,
    /// Live `NodeId` of the overlay's resolved anchor (`Overlay::anchor_id`), or `0` when
    /// unanchored. A press on the anchor never light-dismisses the overlay.
    #[nativeview_abi(offset = 28)]
    pub anchor_node_id: NodeId,
}
