//! Size constraints, header display modes, and localizable UI/ARIA labels for
//! [`super::DockLayout`].

use std::borrow::Cow;

use nativeview_abi::num::finite_non_neg_f32;
use nativeview_tables::tables::Side;

use crate::focus::Orientation;
use crate::theme::Theme;

use super::drag::DockDropTarget;
use super::node::{DockGroupId, DockZone};

/// Deterministic logical pixel height of a dock group's header bar for `mode` and `theme`,
/// for the header and the panel below it, at every `TextScale`.
#[inline]
#[must_use]
pub(crate) fn dock_header_height_px(mode: DockHeaderMode, theme: &Theme) -> f32 {
    match mode {
        DockHeaderMode::Hidden => 0.0,
        DockHeaderMode::Tabs | DockHeaderMode::SingleTitle => {
            (theme.typography.label.size * 1.4 + theme.spacing.xs * 2.0 + 8.0)
                .ceil()
                .max(32.0)
        }
    }
}

/// Pixel minimum constraints and optional auto-collapse threshold for a dock group or panel.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DockSizeConstraints {
    /// Minimum group width in logical pixels (`0.0` falls back to ratio clamp).
    pub min_width_px: f32,
    /// Minimum group height in logical pixels (`0.0` falls back to ratio clamp).
    pub min_height_px: f32,
    /// Dragging a split divider below this extent along the split axis collapses the group into a
    /// spine (`0.0` disables drag-to-collapse).
    pub collapse_threshold_px: f32,
}

impl DockSizeConstraints {
    /// Unconstrained default (zero pixel minimums, no auto-collapse threshold).
    pub const NONE: Self = Self {
        min_width_px: 0.0,
        min_height_px: 0.0,
        collapse_threshold_px: 0.0,
    };

    /// Creates sanitized constraints from explicit pixel minimums.
    #[inline]
    #[must_use]
    pub fn min_size(min_width_px: f32, min_height_px: f32) -> Self {
        Self {
            min_width_px: finite_non_neg_f32(min_width_px),
            min_height_px: finite_non_neg_f32(min_height_px),
            collapse_threshold_px: 0.0,
        }
    }

    /// Sets the minimum width in logical pixels.
    #[inline]
    #[must_use]
    pub fn with_min_width_px(mut self, px: f32) -> Self {
        self.min_width_px = finite_non_neg_f32(px);
        self
    }

    /// Sets the minimum height in logical pixels.
    #[inline]
    #[must_use]
    pub fn with_min_height_px(mut self, px: f32) -> Self {
        self.min_height_px = finite_non_neg_f32(px);
        self
    }

    /// Sets the drag collapse threshold in logical pixels.
    #[inline]
    #[must_use]
    pub fn with_collapse_threshold_px(mut self, px: f32) -> Self {
        self.collapse_threshold_px = finite_non_neg_f32(px);
        self
    }

    /// Returns the element-wise maximum of `self` and `other`.
    #[inline]
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self {
            min_width_px: finite_non_neg_f32(self.min_width_px)
                .max(finite_non_neg_f32(other.min_width_px)),
            min_height_px: finite_non_neg_f32(self.min_height_px)
                .max(finite_non_neg_f32(other.min_height_px)),
            collapse_threshold_px: finite_non_neg_f32(self.collapse_threshold_px)
                .max(finite_non_neg_f32(other.collapse_threshold_px)),
        }
    }
}

/// Header chrome mode rendered above a [`super::DockNode::Group`]'s panel body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DockHeaderMode {
    /// Standard multi-tab strip (`role="tablist"`) with tabs, close buttons, and group controls.
    #[default]
    Tabs,
    /// Single compact title header showing the active panel title and group controls without tabs.
    SingleTitle,
    /// No header bar rendered; the active panel body fills 100% of the group rect.
    Hidden,
}

/// What a drop in the middle of another panel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DockCenterDrop {
    /// The panel becomes a tab of that group.
    Tab,
    /// The middle is for a tab, and a place below it swaps the panel with the one in front. People have both choices with a
    /// mouse, a finger and the keyboard. A header and a spine take a tab.
    #[default]
    TabAndSwap,
    /// The panel changes places with the one in front, also over a header or a spine.
    ///
    /// For a dock where every group has one panel: nothing that people do gives a group another tab. A group that has
    /// several already, from a saved layout or from the app, keeps them until people take them to other places.
    Swap,
}

/// Localizable UI and ARIA strings used across [`super::DockLayout`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockLabels {
    /// Prefix for a group tablist's `aria-label` (default `"Dock group"`).
    pub group_label_prefix: Cow<'static, str>,
    /// Suffix for a group tablist's `aria-label` (default `"panels"`).
    pub group_label_suffix: Cow<'static, str>,
    /// Prefix for tab close buttons' `aria-label` (default `"Close"`).
    pub close_panel_prefix: Cow<'static, str>,
    /// `aria-label` for maximizing a group (default `"Maximize dock group"`).
    pub maximize_aria_label: Cow<'static, str>,
    /// `aria-label` for restoring a maximized group (default `"Restore dock group"`).
    pub restore_aria_label: Cow<'static, str>,
    /// `aria-label` for collapsing a group into a spine (default `"Collapse dock group"`).
    pub collapse_aria_label: Cow<'static, str>,
    /// `aria-label` for expanding a collapsed spine (default `"Expand dock group"`).
    pub expand_aria_label: Cow<'static, str>,
    /// What a divider says instead of its percentage while a side is folded, before the titles (default `"Collapsed"`).
    pub collapsed_value_prefix: Cow<'static, str>,
    /// `aria-label` for horizontal split dividers (default `"Resize horizontal dock split"`).
    pub resize_horizontal_label: Cow<'static, str>,
    /// `aria-label` for vertical split dividers (default `"Resize vertical dock split"`).
    pub resize_vertical_label: Cow<'static, str>,
    /// Shown and read for a drop into the left split zone.
    pub drop_left_label: Cow<'static, str>,
    /// Shown and read for a drop into the right split zone.
    pub drop_right_label: Cow<'static, str>,
    /// Shown and read for a drop into the top split zone.
    pub drop_top_label: Cow<'static, str>,
    /// Shown and read for a drop into the bottom split zone.
    pub drop_bottom_label: Cow<'static, str>,
    /// Shown and read for a drop into the center tab-merge zone.
    pub drop_center_label: Cow<'static, str>,
    /// Shown and read for a drop that swaps two panels.
    pub drop_swap_label: Cow<'static, str>,
    /// Shown and read for a drop that gives the panel the whole left side of the dock.
    pub drop_left_edge_label: Cow<'static, str>,
    /// Shown and read for a drop that gives the panel the whole right side of the dock.
    pub drop_right_edge_label: Cow<'static, str>,
    /// Shown and read for a drop that gives the panel the whole upper side of the dock.
    pub drop_top_edge_label: Cow<'static, str>,
    /// Shown and read for a drop that gives the panel the whole lower side of the dock.
    pub drop_bottom_edge_label: Cow<'static, str>,
}

impl Default for DockLabels {
    fn default() -> Self {
        Self {
            group_label_prefix: Cow::Borrowed("Dock group"),
            group_label_suffix: Cow::Borrowed("panels"),
            close_panel_prefix: Cow::Borrowed("Close"),
            maximize_aria_label: Cow::Borrowed("Maximize dock group"),
            restore_aria_label: Cow::Borrowed("Restore dock group"),
            collapse_aria_label: Cow::Borrowed("Collapse dock group"),
            expand_aria_label: Cow::Borrowed("Expand dock group"),
            collapsed_value_prefix: Cow::Borrowed("Collapsed"),
            resize_horizontal_label: Cow::Borrowed("Resize horizontal dock split"),
            resize_vertical_label: Cow::Borrowed("Resize vertical dock split"),
            drop_left_label: Cow::Borrowed("Dock left"),
            drop_right_label: Cow::Borrowed("Dock right"),
            drop_top_label: Cow::Borrowed("Dock top"),
            drop_bottom_label: Cow::Borrowed("Dock bottom"),
            drop_center_label: Cow::Borrowed("Dock as tab"),
            drop_swap_label: Cow::Borrowed("Swap"),
            drop_left_edge_label: Cow::Borrowed("Dock left, full height"),
            drop_right_edge_label: Cow::Borrowed("Dock right, full height"),
            drop_top_edge_label: Cow::Borrowed("Dock top, full width"),
            drop_bottom_edge_label: Cow::Borrowed("Dock bottom, full width"),
        }
    }
}

impl DockLabels {
    /// Formats the accessible label for `group_id`'s tablist.
    #[must_use]
    pub fn tablist_label(&self, group_id: DockGroupId) -> String {
        if self.group_label_suffix.is_empty() {
            format!("{} {}", self.group_label_prefix, group_id.0)
        } else {
            format!(
                "{} {} {}",
                self.group_label_prefix, group_id.0, self.group_label_suffix
            )
        }
    }

    /// Formats the accessible label for closing a panel titled `title`.
    #[must_use]
    pub fn close_label(&self, title: &str) -> String {
        format!("{} {title}", self.close_panel_prefix)
    }

    /// Formats the accessible label for opening the spine of `titles`.
    #[must_use]
    pub fn expand_label(&self, titles: &str) -> String {
        format!("{}: {titles}", self.expand_aria_label)
    }

    /// Formats the value of a divider beside the folded panels `titles`.
    #[must_use]
    pub fn collapsed_value(&self, titles: &str) -> String {
        format!("{}: {titles}", self.collapsed_value_prefix)
    }

    /// Returns the accessible label for a split divider of `orientation`.
    #[inline]
    #[must_use]
    pub fn resize_label(&self, orientation: Orientation) -> &str {
        match orientation {
            Orientation::Horizontal => &self.resize_horizontal_label,
            Orientation::Vertical => &self.resize_vertical_label,
        }
    }

    /// Returns the label of the drop preview for `target`, as it is on the screen.
    #[must_use]
    pub fn drop_label(&self, target: DockDropTarget) -> &str {
        match target {
            DockDropTarget::Swap { .. } => &self.drop_swap_label,
            DockDropTarget::Edge(Side::Left) => &self.drop_left_edge_label,
            DockDropTarget::Edge(Side::Right) => &self.drop_right_edge_label,
            DockDropTarget::Edge(Side::Top) => &self.drop_top_edge_label,
            DockDropTarget::Edge(Side::Bottom) => &self.drop_bottom_edge_label,
            DockDropTarget::Zone { zone, .. } => match zone {
                DockZone::Beside(Side::Left) => &self.drop_left_label,
                DockZone::Beside(Side::Right) => &self.drop_right_label,
                DockZone::Beside(Side::Top) => &self.drop_top_label,
                DockZone::Beside(Side::Bottom) => &self.drop_bottom_label,
                DockZone::Center => &self.drop_center_label,
            },
        }
    }
}
