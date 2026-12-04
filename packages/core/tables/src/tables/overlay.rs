//! `Overlay` sparse table (`nv.overlay`) plus shared anchor geometry enums
//! (`OverlayLayer`, `Side`, `Alignment`, `OverlayPlacement`, `OverlayFlags`).

use nativeview_store::{word_flags, NvTable, Rgba, Str, WordEnum};

/// Default modal backdrop scrim (`rgba(15, 23, 42, 140)`), matching the Web `::backdrop` fallback.
pub const DEFAULT_OVERLAY_BACKDROP: Rgba = Rgba::new(15, 23, 42, 140);

/// Semantic top-layer tier of a floating [`Overlay`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverlayLayer {
    #[default]
    Popover = 0,
    Modal = 1,
    Tooltip = 2,
    Menu = 3,
}

/// Per-node top-layer state resolved once per commit by `nativeview_layout::TopLayerIndex` (dense,
/// `#[repr(u8)]` so the whole column can be published zero-copy as `*const u8`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TopLayerState {
    /// Not an overlay root, or an open overlay laid out inline (`display: contents`, or beneath a
    /// `display: none` / hidden-input / closed-overlay / paragraph ancestor).
    #[default]
    None = 0,
    /// Effectively-open overlay root hoisted into the top layer (laid out against the viewport,
    /// painted above the document in document order).
    Hoisted = 1,
    /// Closed overlay root: its subtree stays alive but hidden.
    Hidden = 2,
}

// The `top_layer_states` scene fact publishes this column as-is: discriminants are the ABI values.
const _: () = {
    assert!(TopLayerState::None as u8 == nativeview_abi::NV_TOP_LAYER_STATE_NONE);
    assert!(TopLayerState::Hoisted as u8 == nativeview_abi::NV_TOP_LAYER_STATE_HOISTED);
    assert!(TopLayerState::Hidden as u8 == nativeview_abi::NV_TOP_LAYER_STATE_HIDDEN);
    assert!(size_of::<TopLayerState>() == 1);
};

impl From<OverlayLayer> for nativeview_abi::NvOverlayLayer {
    #[inline(always)]
    fn from(layer: OverlayLayer) -> Self {
        Self(layer as u8)
    }
}

// The published `NvOverlayLayer` values are exactly this enum's discriminants.
const _: () = {
    assert!(OverlayLayer::Popover as u8 == nativeview_abi::NvOverlayLayer::POPOVER.raw());
    assert!(OverlayLayer::Modal as u8 == nativeview_abi::NvOverlayLayer::MODAL.raw());
    assert!(OverlayLayer::Tooltip as u8 == nativeview_abi::NvOverlayLayer::TOOLTIP.raw());
    assert!(OverlayLayer::Menu as u8 == nativeview_abi::NvOverlayLayer::MENU.raw());
    assert!(OverlayLayer::Menu as u8 == nativeview_abi::NvOverlayLayer::MAX.raw());
};

/// Primary side relative to an anchor rectangle.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Side {
    Top = 0,
    #[default]
    Bottom = 1,
    Left = 2,
    Right = 3,
}

impl Side {
    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    #[inline]
    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// Cross-axis alignment relative to an anchor rectangle.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Alignment {
    Start = 0,
    #[default]
    Center = 1,
    End = 2,
}

impl Alignment {
    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::Center => Self::Center,
            Self::End => Self::Start,
        }
    }
}

/// All 12 anchored overlay placements (4 sides × 3 cross-axis alignments).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverlayPlacement {
    Top = 0,
    TopStart = 1,
    TopEnd = 2,
    #[default]
    Bottom = 3,
    BottomStart = 4,
    BottomEnd = 5,
    Left = 6,
    LeftStart = 7,
    LeftEnd = 8,
    Right = 9,
    RightStart = 10,
    RightEnd = 11,
}

impl OverlayPlacement {
    #[inline]
    pub const fn side(self) -> Side {
        match self {
            Self::Top | Self::TopStart | Self::TopEnd => Side::Top,
            Self::Bottom | Self::BottomStart | Self::BottomEnd => Side::Bottom,
            Self::Left | Self::LeftStart | Self::LeftEnd => Side::Left,
            Self::Right | Self::RightStart | Self::RightEnd => Side::Right,
        }
    }

    #[inline]
    pub const fn alignment(self) -> Alignment {
        match self {
            Self::Top | Self::Bottom | Self::Left | Self::Right => Alignment::Center,
            Self::TopStart | Self::BottomStart | Self::LeftStart | Self::RightStart => {
                Alignment::Start
            }
            Self::TopEnd | Self::BottomEnd | Self::LeftEnd | Self::RightEnd => Alignment::End,
        }
    }

    #[inline]
    pub const fn from_side_align(side: Side, align: Alignment) -> Self {
        match (side, align) {
            (Side::Top, Alignment::Center) => Self::Top,
            (Side::Top, Alignment::Start) => Self::TopStart,
            (Side::Top, Alignment::End) => Self::TopEnd,
            (Side::Bottom, Alignment::Center) => Self::Bottom,
            (Side::Bottom, Alignment::Start) => Self::BottomStart,
            (Side::Bottom, Alignment::End) => Self::BottomEnd,
            (Side::Left, Alignment::Center) => Self::Left,
            (Side::Left, Alignment::Start) => Self::LeftStart,
            (Side::Left, Alignment::End) => Self::LeftEnd,
            (Side::Right, Alignment::Center) => Self::Right,
            (Side::Right, Alignment::Start) => Self::RightStart,
            (Side::Right, Alignment::End) => Self::RightEnd,
        }
    }

    /// Flips the primary side (`Bottom -> Top`, `RightStart -> LeftStart`) while keeping alignment.
    #[inline]
    pub const fn opposite(self) -> Self {
        Self::from_side_align(self.side().opposite(), self.alignment())
    }

    /// Flips cross-axis alignment (`Start <-> End`) while keeping the primary side.
    #[inline]
    pub const fn flip_alignment(self) -> Self {
        Self::from_side_align(self.side(), self.alignment().opposite())
    }
}

impl core::fmt::Display for OverlayPlacement {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let s = match self {
            Self::Top => "top",
            Self::TopStart => "top-start",
            Self::TopEnd => "top-end",
            Self::Bottom => "bottom",
            Self::BottomStart => "bottom-start",
            Self::BottomEnd => "bottom-end",
            Self::Left => "left",
            Self::LeftStart => "left-start",
            Self::LeftEnd => "left-end",
            Self::Right => "right",
            Self::RightStart => "right-start",
            Self::RightEnd => "right-end",
        };
        f.write_str(s)
    }
}

word_flags! {
    /// Floating overlay behavioral flags packed into 8 bits.
    pub struct OverlayFlags(u8) {
        const OPEN = 1 << 0;
        const FLIP = 1 << 1;
        const SHIFT = 1 << 2;
        const AUTO_SIZE = 1 << 3;
        const BACKDROP_SCRIM = 1 << 4;
        /// Non-modal, non-light-dismiss top-layer region (`popover="manual"` on Web; e.g. `ToastViewport`).
        const MANUAL = 1 << 5;
        /// Outside/backdrop press emits `Custom { name: "close" }` (independent of `BACKDROP_SCRIM`).
        const LIGHT_DISMISS = 1 << 6;
        /// An unconsumed close request (`Escape` / `GoBack` key down) closes this overlay. A modal
        /// without it still owns the request, so nothing beneath it closes (`closedby="none"`).
        const CLOSE_ON_ESCAPE = 1 << 7;
    }
}

impl OverlayFlags {
    /// Whether an outside press closes an overlay on `layer` with these flags: `LIGHT_DISMISS`, or
    /// implied by the `Popover` / `Menu` layers, never for `MANUAL`. The one resolution every
    /// host (layout scene, Web manual-popover light dismiss) reads.
    #[inline]
    pub const fn light_dismiss_on(self, layer: OverlayLayer) -> bool {
        !self.contains(Self::MANUAL)
            && (self.contains(Self::LIGHT_DISMISS)
                || matches!(layer, OverlayLayer::Popover | OverlayLayer::Menu))
    }

    /// Whether an unconsumed close request closes this overlay (never for `MANUAL`).
    #[inline]
    pub const fn closes_on_escape(self) -> bool {
        self.contains(Self::CLOSE_ON_ESCAPE) && !self.contains(Self::MANUAL)
    }
}

/// Cross-platform floating overlay table (`nv.overlay`) driving top-layer promotion,
/// anchor-relative positioning, collision flipping/shifting, and modal backdrop scrims.
#[derive(NvTable)]
#[nv_table(name = "nv.overlay", storage = "sparse", flags = "publish")]
pub struct Overlay {
    #[effect(realize, layout, paint)]
    pub layer: OverlayLayer,
    /// Anchor node `DebugId::id` (`""` = unanchored / viewport-centered modal).
    #[effect(layout, paint)]
    pub anchor_id: Str,
    #[effect(layout, paint)]
    pub placement: OverlayPlacement,
    #[effect(layout, paint)]
    #[default(8.0)]
    pub offset_px: f32,
    #[effect(layout, paint)]
    #[default(8.0)]
    pub viewport_padding_px: f32,
    #[effect(realize, layout, paint)]
    pub options: OverlayFlags,
    /// Backdrop scrim color painted behind the overlay when it has a scrim (theme `scrim` token).
    #[effect(paint)]
    #[default(DEFAULT_OVERLAY_BACKDROP)]
    pub backdrop_color: Rgba,
}

const _: () = assert!(Overlay::DESC.words() == 7);
