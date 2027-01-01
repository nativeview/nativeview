//! `Overlay` sparse table (`nv.overlay`) plus shared anchor geometry enums
//! (`OverlayLayer`, `Side`, `Alignment`, `OverlayPlacement`, `OverlayFlags`).

use nativeview_store::{word_flags, NvTable, Rgba, Str, WordEnum};

/// Default modal backdrop scrim (`rgba(15, 23, 42, 140)`), matching the Web `::backdrop` fallback.
pub const DEFAULT_OVERLAY_BACKDROP: Rgba = Rgba::new(15, 23, 42, 140);

/// Presentation surface mode for an [`Overlay`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverlayPresentation {
    /// Rendered inline inside the host's in-surface top-layer container.
    #[default]
    Inline = 0,
    /// Hosted in a platform-native OS popover window (`NSPopover` on macOS,
    /// `UIPopoverPresentationController` on iOS) when supported by the backend.
    Native = 1,
}

/// Semantic top-layer tier of a floating [`Overlay`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverlayLayer {
    /// Non-modal anchored popover layer.
    #[default]
    Popover = 0,
    /// Modal dialog layer blocking interaction with underlying content.
    Modal = 1,
    /// Hover/focus-triggered hint layer (tooltips, hover cards). Opening a hint never closes an
    /// open popover or menu (`popover="hint"` on Web); it light-dismisses only with
    /// [`OverlayFlags::LIGHT_DISMISS`].
    Hint = 2,
    /// Context or dropdown menu layer.
    Menu = 3,
    /// Interactive toast viewport hoisted above open [`Self::Modal`] overlays so notifications
    /// remain visible and clickable while modal dialogs or sheets are open.
    Toast = 4,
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
    assert!(OverlayLayer::Hint as u8 == nativeview_abi::NvOverlayLayer::HINT.raw());
    assert!(OverlayLayer::Menu as u8 == nativeview_abi::NvOverlayLayer::MENU.raw());
    assert!(OverlayLayer::Toast as u8 == nativeview_abi::NvOverlayLayer::TOAST.raw());
    assert!(OverlayLayer::Toast as u8 == nativeview_abi::NvOverlayLayer::MAX.raw());
};

/// Primary side relative to an anchor rectangle (also used for physical safe-area edges).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, WordEnum)]
pub enum Side {
    /// Above the anchor / top edge.
    Top = 0,
    /// Below the anchor / bottom edge.
    #[default]
    Bottom = 1,
    /// To the left of the anchor / left edge.
    Left = 2,
    /// To the right of the anchor / right edge.
    Right = 3,
}

impl Side {
    /// Clockwise dense index into `[top, right, bottom, left]` arrays
    /// (`Top = 0`, `Right = 1`, `Bottom = 2`, `Left = 3`).
    #[inline]
    pub const fn index(self) -> usize {
        const CLOCKWISE: [usize; 4] = [0, 2, 3, 1];
        CLOCKWISE[self as usize]
    }

    /// Canonical edge name (`"top"`, `"right"`, `"bottom"`, `"left"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        const NAMES: [&str; 4] = ["top", "bottom", "left", "right"];
        NAMES[self as usize]
    }

    /// Parses a lowercase side/edge name (`"top"`, `"right"`, `"bottom"`, `"left"`).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|s| s.as_str() == name)
    }

    /// Returns the opposite side (`Top <-> Bottom`, `Left <-> Right`).
    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    /// Returns `true` for [`Side::Top`] and [`Side::Bottom`].
    #[inline]
    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// Cross-axis alignment relative to an anchor rectangle.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Alignment {
    /// Align with the start edge of the anchor.
    Start = 0,
    /// Center along the anchor's cross axis.
    #[default]
    Center = 1,
    /// Align with the end edge of the anchor.
    End = 2,
}

impl Alignment {
    /// Flips [`Alignment::Start`] and [`Alignment::End`], leaving [`Alignment::Center`] unchanged.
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
    /// Centered above the anchor.
    Top = 0,
    /// Above the anchor, aligned to its start edge.
    TopStart = 1,
    /// Above the anchor, aligned to its end edge.
    TopEnd = 2,
    /// Centered below the anchor.
    #[default]
    Bottom = 3,
    /// Below the anchor, aligned to its start edge.
    BottomStart = 4,
    /// Below the anchor, aligned to its end edge.
    BottomEnd = 5,
    /// Centered to the left of the anchor.
    Left = 6,
    /// To the left of the anchor, aligned to its start edge.
    LeftStart = 7,
    /// To the left of the anchor, aligned to its end edge.
    LeftEnd = 8,
    /// Centered to the right of the anchor.
    Right = 9,
    /// To the right of the anchor, aligned to its start edge.
    RightStart = 10,
    /// To the right of the anchor, aligned to its end edge.
    RightEnd = 11,
}

impl OverlayPlacement {
    /// Extracts the primary [`Side`] component of this placement.
    #[inline]
    pub const fn side(self) -> Side {
        [Side::Top, Side::Bottom, Side::Left, Side::Right][(self as usize) / 3]
    }

    /// Extracts the cross-axis [`Alignment`] component of this placement.
    #[inline]
    pub const fn alignment(self) -> Alignment {
        [Alignment::Center, Alignment::Start, Alignment::End][(self as usize) % 3]
    }

    /// Combines a primary [`Side`] and cross-axis [`Alignment`] into an [`OverlayPlacement`].
    #[inline]
    pub const fn from_side_align(side: Side, align: Alignment) -> Self {
        const TABLE: [[OverlayPlacement; 3]; 4] = [
            [OverlayPlacement::TopStart, OverlayPlacement::Top, OverlayPlacement::TopEnd],
            [OverlayPlacement::BottomStart, OverlayPlacement::Bottom, OverlayPlacement::BottomEnd],
            [OverlayPlacement::LeftStart, OverlayPlacement::Left, OverlayPlacement::LeftEnd],
            [OverlayPlacement::RightStart, OverlayPlacement::Right, OverlayPlacement::RightEnd],
        ];
        TABLE[side as usize][align as usize]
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
        /// Overlay is currently open and hoisted into the top layer.
        const OPEN = 1 << 0;
        /// Flip to the opposite side when the preferred side overflows the viewport.
        const FLIP = 1 << 1;
        /// Shift along the cross axis to remain inside viewport padding.
        const SHIFT = 1 << 2;
        /// Shrink overlay max dimensions to fit within the available viewport space.
        const AUTO_SIZE = 1 << 3;
        /// Paint a modal backdrop scrim behind the overlay.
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

/// How an anchored element matches its anchor's laid-out dimensions (`anchor-size()` / `anchor-fill`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum AnchorSizeMatch {
    /// Keep the anchored node's own layout dimensions.
    #[default]
    None = 0,
    /// Match the anchor's laid-out width (`width: anchor-size(width)`).
    Width = 1,
    /// Match the anchor's laid-out height (`height: anchor-size(height)`).
    Height = 2,
    /// Match both width and height (`anchor-fill`: `width: anchor-size(width); height: anchor-size(height)`).
    Both = 3,
}

impl AnchorSizeMatch {
    /// Returns `true` when this mode matches the anchor's width (`Width` or `Both`).
    #[inline]
    pub const fn matches_width(self) -> bool {
        matches!(self, Self::Width | Self::Both)
    }

    /// Returns `true` when this mode matches the anchor's height (`Height` or `Both`).
    #[inline]
    pub const fn matches_height(self) -> bool {
        matches!(self, Self::Height | Self::Both)
    }
}

/// Positioning area for an in-tree anchored element (`Responsive::anchor_placement`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum AnchorPlacement {
    /// Align directly over the anchor rectangle (`(anchor.x, anchor.y)` / `position-area: center`),
    /// ideal for `anchor-fill` active-tab pills, hover highlights, and layout-morph targets.
    #[default]
    Inset = 0,
    /// Centered above the anchor.
    Top = 1,
    /// Above the anchor, aligned to its start edge.
    TopStart = 2,
    /// Above the anchor, aligned to its end edge.
    TopEnd = 3,
    /// Centered below the anchor.
    Bottom = 4,
    /// Below the anchor, aligned to its start edge.
    BottomStart = 5,
    /// Below the anchor, aligned to its end edge.
    BottomEnd = 6,
    /// Centered to the left of the anchor.
    Left = 7,
    /// To the left of the anchor, aligned to its start edge.
    LeftStart = 8,
    /// To the left of the anchor, aligned to its end edge.
    LeftEnd = 9,
    /// Centered to the right of the anchor.
    Right = 10,
    /// To the right of the anchor, aligned to its start edge.
    RightStart = 11,
    /// To the right of the anchor, aligned to its end edge.
    RightEnd = 12,
    /// Level with the top of the anchor, `anchor_offset_px` further down, but never above the end of the sibling before it
    /// that has this placement too. The horizontal place stays the one of its own layout. When nothing has the name of the
    /// anchor, the node stands directly below that sibling. For notes beside a text.
    Stack = 13,
}

impl AnchorPlacement {
    const OVERLAY_BY_IDX: [OverlayPlacement; 12] = [
        OverlayPlacement::Top,
        OverlayPlacement::TopStart,
        OverlayPlacement::TopEnd,
        OverlayPlacement::Bottom,
        OverlayPlacement::BottomStart,
        OverlayPlacement::BottomEnd,
        OverlayPlacement::Left,
        OverlayPlacement::LeftStart,
        OverlayPlacement::LeftEnd,
        OverlayPlacement::Right,
        OverlayPlacement::RightStart,
        OverlayPlacement::RightEnd,
    ];

    /// Returns the adjacent [`OverlayPlacement`], or `None` for [`Self::Inset`] and [`Self::Stack`].
    #[inline]
    pub const fn adjacent(self) -> Option<OverlayPlacement> {
        let idx = self as usize;
        if idx == 0 || idx > Self::OVERLAY_BY_IDX.len() {
            None
        } else {
            Some(Self::OVERLAY_BY_IDX[idx - 1])
        }
    }
}

const _: () = {
    let mut i = 0usize;
    while i < 12 {
        let ov = AnchorPlacement::OVERLAY_BY_IDX[i];
        assert!(ov as usize == i);
        i += 1;
    }
};

word_flags! {
    /// In-tree anchoring and subtree anchor-scoping flags packed into 8 bits (`Responsive::anchor_flags`).
    pub struct AnchorFlags(u8) {
        /// Scopes all anchor names declared in this subtree (`anchor-scope: all`), preventing
        /// collisions between repeated cards/rows and isolating local anchors from outer subtrees.
        const SCOPE_ALL = 1 << 0;
        /// Flip to the opposite/fallback side when an adjacent anchored placement overflows.
        const FLIP = 1 << 1;
        /// Shift along the cross axis to stay inside the viewport bounds.
        const SHIFT = 1 << 2;
    }
}

/// Which collision-flip fallback tactic won when resolving an anchored element's position
/// (`@container anchored(fallback: ...)`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AnchorFallbackKind {
    /// Preferred placement won without flipping (`fallback: none`).
    #[default]
    None = 0,
    /// Flipped along the block (vertical) axis (`fallback: flip-block`).
    FlipBlock = 1,
    /// Flipped along the inline (horizontal) axis (`fallback: flip-inline`).
    FlipInline = 2,
    /// Flipped along both block and inline axes (`fallback: flip-block flip-inline`).
    FlipBoth = 3,
}

impl AnchorFallbackKind {
    /// Classifies how `resolved` differs from `requested` along block (vertical) and inline
    /// (horizontal) axes.
    #[inline]
    pub const fn classify(requested: OverlayPlacement, resolved: OverlayPlacement) -> Self {
        let req_side = requested.side();
        let res_side = resolved.side();
        let req_align = requested.alignment();
        let res_align = resolved.alignment();
        if req_side as u8 == res_side as u8 && req_align as u8 == res_align as u8 {
            return Self::None;
        }
        let req_v = req_side.is_vertical();
        if req_v != res_side.is_vertical() {
            // Cross-axis fallback (e.g. vertical -> horizontal): both axes changed.
            return Self::FlipBoth;
        }
        let side_flipped = req_side.opposite() as u8 == res_side as u8;
        let align_flipped = req_align as u8 != res_align as u8;
        let block_flipped = if req_v { side_flipped } else { align_flipped };
        let inline_flipped = if req_v { align_flipped } else { side_flipped };
        if block_flipped && inline_flipped {
            Self::FlipBoth
        } else if block_flipped {
            Self::FlipBlock
        } else if inline_flipped {
            Self::FlipInline
        } else {
            Self::None
        }
    }
}

/// Resolved collision-fallback state published by an anchored element to its descendants for
/// `@container anchored(fallback: ...)` evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ResolvedAnchorFallback {
    /// Winning collision-flip tactic (`None`, `FlipBlock`, `FlipInline`, `FlipBoth`).
    pub kind: AnchorFallbackKind,
    /// Final resolved [`Side`] of the anchored element relative to its anchor (`None` for
    /// [`AnchorPlacement::Inset`], which has no adjacent placement side).
    pub side: Option<Side>,
}

impl ResolvedAnchorFallback {
    /// Creates a [`ResolvedAnchorFallback`] from explicit `kind` and optional `side`.
    #[inline]
    pub const fn new(kind: AnchorFallbackKind, side: Option<Side>) -> Self {
        Self { kind, side }
    }

    /// Creates a [`ResolvedAnchorFallback`] for an unflipped `AnchorPlacement::Inset` node
    /// (`kind: None`, `side: None`).
    #[inline]
    pub const fn inset() -> Self {
        Self {
            kind: AnchorFallbackKind::None,
            side: None,
        }
    }

    /// Derives [`ResolvedAnchorFallback`] from `requested` and `resolved` placements.
    #[inline]
    pub const fn from_placements(requested: OverlayPlacement, resolved: OverlayPlacement) -> Self {
        Self {
            kind: AnchorFallbackKind::classify(requested, resolved),
            side: Some(resolved.side()),
        }
    }
}

/// Cross-platform floating overlay table (`nv.overlay`) driving top-layer promotion,
/// anchor-relative positioning, collision flipping/shifting, and modal backdrop scrims.
#[derive(NvTable)]
#[nv_table(name = "nv.overlay", storage = "sparse", flags = "publish | out_of_flow")]
pub struct Overlay {
    /// Semantic top-layer tier (`Popover`, `Modal`, `Hint`, `Menu`, or `Toast`).
    #[effect(realize, layout, paint)]
    pub layer: OverlayLayer,
    /// Anchor node `DebugId::id` or scoped `Responsive::anchor_name` (`""` = unanchored / viewport-centered modal).
    #[effect(layout, paint)]
    pub anchor_id: Str,
    /// Preferred side and cross-axis alignment relative to the anchor rectangle.
    #[effect(layout, paint)]
    pub placement: OverlayPlacement,
    /// Distance in logical pixels between the anchor and overlay along the primary axis.
    #[effect(layout, paint)]
    #[default(8.0)]
    pub offset_px: f32,
    /// Minimum inset margin in logical pixels kept between the overlay and viewport edges.
    #[effect(layout, paint)]
    #[default(8.0)]
    pub viewport_padding_px: f32,
    /// Behavioral bitflags controlling open state, collision avoidance, scrim, and dismiss rules.
    #[effect(realize, layout, paint)]
    pub options: OverlayFlags,
    /// Optional anchor size matching (`anchor-size(width/height)` / `anchor-fill`). Packs into
    /// the existing flags/enums word (0 extra words).
    #[effect(layout, paint)]
    pub size_match: AnchorSizeMatch,
    /// Surface presentation mode (`Inline` in-surface top layer vs `Native` OS popover portal).
    /// Packs into the existing flags/enums word (0 extra words).
    #[effect(realize, layout, paint)]
    pub presentation: OverlayPresentation,
    /// Backdrop scrim color painted behind the overlay when it has a scrim (theme `scrim` token).
    #[effect(paint)]
    #[default(DEFAULT_OVERLAY_BACKDROP)]
    pub backdrop_color: Rgba,
    /// Optional explicit return-focus target (`DebugId::id` or `DebugId::test_id`, `""` = auto).
    /// Consumed by shared runtime focus-unmount recovery (`[INV:focus-unmount-recovery]`) across
    /// every host when this overlay closes or unmounts.
    #[effect(semantics)]
    pub return_focus_id: Str,
}

const _: () = assert!(Overlay::DESC.words() == 9);
