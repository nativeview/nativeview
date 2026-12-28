//! Preview and accessory configuration types (`PreviewCommitStyle`, `PreviewSize`, `PreviewConfig`,
//! `AccessoryLocation`, `AccessoryEdge`, `AccessoryAlignment`, `AccessoryTransition`,
//! `MenuAccessory`) for `nv.context_menu`.

use nativeview_abi::{NodeId, NvAbi, ReprEnum};

/// Behavior when the user taps the lifted preview (`UIContextMenuInteractionCommitStyle`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuPreviewCommitStyle",
    c_prefix = "NV_CONTEXT_MENU_PREVIEW_COMMIT_"
)]
pub enum PreviewCommitStyle {
    /// Dismiss the preview and menu (`UIContextMenuInteractionCommitStyleDismiss`).
    #[default]
    Dismiss = 0,
    /// Expand / pop the preview into focus (`UIContextMenuInteractionCommitStylePop`).
    Pop = 1,
}

/// Sizing behavior for a lifted context-menu preview platter.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuPreviewSize",
    c_prefix = "NV_CONTEXT_MENU_PREVIEW_SIZE_"
)]
pub enum PreviewSize {
    /// Inherit preferred dimensions or intrinsic content/target size.
    #[default]
    Inherit = 0,
    /// Stretch the lifted preview across available width.
    Stretch = 1,
}

/// Preview configuration for iOS `UIContextMenuInteraction` / SwiftUI `.contextMenu(preview:)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewConfig {
    /// Optional custom scene node rendered as the lifted preview (`None` = snapshot of target).
    pub custom_node_id: Option<NodeId>,
    /// Optional specific child scene node lifted instead of the full trigger view.
    pub target_node_id: Option<NodeId>,
    /// Preferred preview width in logical px (`<= 0.0` = intrinsic / platform default).
    pub width: f32,
    /// Preferred preview height in logical px (`<= 0.0` = intrinsic / platform default).
    pub height: f32,
    /// Preview corner radius in logical px (`< 0.0` = platform default).
    pub border_radius: f32,
    /// Optional platter background color as a packed engine `Rgba` word
    /// (`r | g << 8 | b << 16 | a << 24`).
    pub background_color: Option<u32>,
    /// Commit animation style when the user taps the preview.
    pub commit_style: PreviewCommitStyle,
    /// Platter sizing mode (`Inherit` or `Stretch`).
    pub size_mode: PreviewSize,
}

impl Default for PreviewConfig {
    #[inline]
    fn default() -> Self {
        Self {
            custom_node_id: None,
            target_node_id: None,
            width: 0.0,
            height: 0.0,
            border_radius: -1.0,
            background_color: None,
            commit_style: PreviewCommitStyle::Dismiss,
            size_mode: PreviewSize::Inherit,
        }
    }
}

impl PreviewConfig {
    /// Creates a preview configuration using a custom scene node ID.
    #[inline]
    #[must_use]
    pub const fn custom(node_id: NodeId) -> Self {
        Self {
            custom_node_id: Some(node_id),
            target_node_id: None,
            width: 0.0,
            height: 0.0,
            border_radius: -1.0,
            background_color: None,
            commit_style: PreviewCommitStyle::Dismiss,
            size_mode: PreviewSize::Inherit,
        }
    }

    /// Sets a specific child scene node to lift instead of the full trigger view.
    #[inline]
    #[must_use]
    pub const fn target_node(mut self, node_id: NodeId) -> Self {
        self.target_node_id = Some(node_id);
        self
    }

    /// Sets preferred preview dimensions in logical px.
    #[inline]
    #[must_use]
    pub const fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Sets preview corner radius in logical px.
    #[inline]
    #[must_use]
    pub const fn border_radius(mut self, radius: f32) -> Self {
        self.border_radius = radius;
        self
    }

    /// Sets the preview platter background color as a packed engine `Rgba` word
    /// (`r | g << 8 | b << 16 | a << 24`).
    #[inline]
    #[must_use]
    pub const fn background_color(mut self, color: u32) -> Self {
        self.background_color = Some(color);
        self
    }

    /// Sets preview commit animation style.
    #[inline]
    #[must_use]
    pub const fn commit_style(mut self, style: PreviewCommitStyle) -> Self {
        self.commit_style = style;
        self
    }

    /// Sets preview platter sizing mode (`Inherit` or `Stretch`).
    #[inline]
    #[must_use]
    pub const fn size_mode(mut self, size_mode: PreviewSize) -> Self {
        self.size_mode = size_mode;
        self
    }
}

/// Anchor target surface for a [`MenuAccessory`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuAccessoryLocation",
    c_prefix = "NV_CONTEXT_MENU_ACCESSORY_LOCATION_"
)]
pub enum AccessoryLocation {
    /// Anchor relative to the lifted preview (falls back to the menu surface when no preview is present).
    #[default]
    Preview = 0,
    /// Anchor relative to the context menu surface.
    Menu = 1,
}

/// Edge of the target surface to which a [`MenuAccessory`] attaches.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuAccessoryEdge",
    c_prefix = "NV_CONTEXT_MENU_ACCESSORY_EDGE_"
)]
pub enum AccessoryEdge {
    /// Above the target surface.
    #[default]
    Top = 0,
    /// Below the target surface.
    Bottom = 1,
    /// Leading edge (left in LTR, right in RTL).
    Leading = 2,
    /// Trailing edge (right in LTR, left in RTL).
    Trailing = 3,
    /// Automatically flips between `Top` and `Bottom` based on available viewport space.
    Auto = 4,
}

/// Cross-axis alignment of a [`MenuAccessory`] along its [`AccessoryEdge`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuAccessoryAlignment",
    c_prefix = "NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_"
)]
pub enum AccessoryAlignment {
    /// Align to the start of the edge (leading for horizontal edges, top for vertical edges).
    Start = 0,
    /// Center along the edge.
    #[default]
    Center = 1,
    /// Align to the end of the edge (trailing for horizontal edges, bottom for vertical edges).
    End = 2,
    /// Stretch along the cross-axis to match the anchor target's span.
    StretchTarget = 3,
    /// Stretch along the cross-axis across the viewport safe area minus margins.
    StretchScreen = 4,
}

/// Entrance/exit transition style for a [`MenuAccessory`] overlay.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, ReprEnum, NvAbi)]
#[nativeview_abi(
    name = "NvContextMenuAccessoryTransition",
    c_prefix = "NV_CONTEXT_MENU_ACCESSORY_TRANSITION_"
)]
pub enum AccessoryTransition {
    /// Fade with subtle spring scale (default).
    #[default]
    FadeScale = 0,
    /// Appear immediately with no transition.
    None = 1,
    /// Opacity cross-fade only.
    Fade = 2,
    /// Slide into place from the attachment edge.
    Slide = 3,
}

/// Typed entrance transition delay in milliseconds (`0..=1000`) for [`MenuAccessory`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccessoryDelayMs(pub u16);

impl AccessoryDelayMs {
    /// Zero delay (`0 ms`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u16` delay in milliseconds.
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns the raw `u16` delay in milliseconds.
    #[inline(always)]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl From<u16> for AccessoryDelayMs {
    #[inline(always)]
    fn from(v: u16) -> Self {
        Self(v)
    }
}

/// Companion overlay view anchored to a context menu's lifted preview or menu surface
/// (for example a quick-reaction pill bar, action strip, or metadata badge).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuAccessory {
    /// Live scene node ID rendered inside this accessory overlay.
    pub node_id: NodeId,
    /// Anchor target surface ([`AccessoryLocation::Preview`] or [`AccessoryLocation::Menu`]).
    pub location: AccessoryLocation,
    /// Edge of the anchor surface where this accessory attaches.
    pub edge: AccessoryEdge,
    /// Cross-axis alignment along [`Self::edge`].
    pub alignment: AccessoryAlignment,
    /// Additional horizontal offset in logical px.
    pub offset_x: f32,
    /// Additional vertical offset in logical px.
    pub offset_y: f32,
    /// Whether this accessory accepts pointer and keyboard interaction (default `true`).
    pub interactive: bool,
    /// Entrance/exit transition animation style (default [`AccessoryTransition::FadeScale`]).
    pub transition: AccessoryTransition,
    /// Delay before starting the entrance transition in milliseconds (`0..=1000`).
    pub transition_delay_ms: AccessoryDelayMs,
}

impl MenuAccessory {
    /// Creates an interactive accessory anchored to the top-center of the preview.
    #[inline]
    #[must_use]
    pub const fn new(node_id: NodeId) -> Self {
        Self {
            node_id,
            location: AccessoryLocation::Preview,
            edge: AccessoryEdge::Top,
            alignment: AccessoryAlignment::Center,
            offset_x: 0.0,
            offset_y: 0.0,
            interactive: true,
            transition: AccessoryTransition::FadeScale,
            transition_delay_ms: AccessoryDelayMs::ZERO,
        }
    }

    /// Sets the anchor target surface ([`AccessoryLocation`]).
    #[inline]
    #[must_use]
    pub const fn location(mut self, location: AccessoryLocation) -> Self {
        self.location = location;
        self
    }

    /// Sets the attachment edge ([`AccessoryEdge`]).
    #[inline]
    #[must_use]
    pub const fn edge(mut self, edge: AccessoryEdge) -> Self {
        self.edge = edge;
        self
    }

    /// Sets cross-axis alignment along the attachment edge ([`AccessoryAlignment`]).
    #[inline]
    #[must_use]
    pub const fn alignment(mut self, alignment: AccessoryAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets horizontal and vertical offsets in logical px.
    #[inline]
    #[must_use]
    pub const fn offset(mut self, x: f32, y: f32) -> Self {
        self.offset_x = x;
        self.offset_y = y;
        self
    }

    /// Sets whether this accessory accepts user interaction.
    #[inline]
    #[must_use]
    pub const fn interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// Sets the entrance/exit transition animation style ([`AccessoryTransition`]).
    #[inline]
    #[must_use]
    pub const fn transition(mut self, transition: AccessoryTransition) -> Self {
        self.transition = transition;
        self
    }

    /// Sets the entrance transition delay in milliseconds (`0..=1000`).
    #[inline]
    #[must_use]
    pub const fn transition_delay_ms(mut self, delay_ms: u16) -> Self {
        self.transition_delay_ms = AccessoryDelayMs(delay_ms);
        self
    }
}
