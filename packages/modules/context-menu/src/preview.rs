//! Preview configuration types (`PreviewCommitStyle`, `PreviewConfig`) for iOS
//! `UIContextMenuInteraction` and SwiftUI `.contextMenu(preview:)`.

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

/// Preview configuration for iOS `UIContextMenuInteraction` / SwiftUI `.contextMenu(preview:)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewConfig {
    /// Optional custom scene node rendered as the lifted preview (`None` = snapshot of target).
    pub custom_node_id: Option<NodeId>,
    /// Preferred preview width in logical px (`<= 0.0` = intrinsic / platform default).
    pub width: f32,
    /// Preferred preview height in logical px (`<= 0.0` = intrinsic / platform default).
    pub height: f32,
    /// Preview corner radius in logical px (`< 0.0` = platform default).
    pub border_radius: f32,
    /// Commit animation style when the user taps the preview.
    pub commit_style: PreviewCommitStyle,
}

impl Default for PreviewConfig {
    #[inline]
    fn default() -> Self {
        Self {
            custom_node_id: None,
            width: 0.0,
            height: 0.0,
            border_radius: -1.0,
            commit_style: PreviewCommitStyle::Dismiss,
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
            width: 0.0,
            height: 0.0,
            border_radius: -1.0,
            commit_style: PreviewCommitStyle::Dismiss,
        }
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

    /// Sets preview commit animation style.
    #[inline]
    #[must_use]
    pub const fn commit_style(mut self, style: PreviewCommitStyle) -> Self {
        self.commit_style = style;
        self
    }
}
