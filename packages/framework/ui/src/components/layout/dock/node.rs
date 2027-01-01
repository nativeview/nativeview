//! What the tree of a [`super::DockLayout`] is made of: panels, groups and splits, and the zones where a panel can go.

use nativeview_primitives::SplitSide;

use crate::focus::Orientation;

use super::config::DockSizeConstraints;

/// Minimum allowed split ratio (`10%`).
pub const MIN_SPLIT_RATIO: f32 = 0.1;
/// Maximum allowed split ratio (`90%`).
pub const MAX_SPLIT_RATIO: f32 = 0.9;
/// Maximum nesting depth permitted in a dock tree (also enforced on binary decode).
pub const MAX_DOCK_DEPTH: usize = 32;

/// Stable typed identifier for a tabbed [`DockNode::Group`] pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DockGroupId(pub u32);

/// Stable typed identifier for a [`DockNode::Split`] divider node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DockSplitId(pub u32);

/// Drop target zone relative to an existing [`DockGroupId`].
///
/// [`Self::Left`] is the leading side and [`Self::Right`] the trailing one. Where people read from right to left, the
/// leading side is on the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockZone {
    /// Merge into the target group's tab bar.
    Center,
    /// Split the target group horizontally, placing the docked panel on the left.
    Left,
    /// Split the target group horizontally, placing the docked panel on the right.
    Right,
    /// Split the target group vertically, placing the docked panel on the top.
    Top,
    /// Split the target group vertically, placing the docked panel on the bottom.
    Bottom,
}

impl DockZone {
    /// The side of the group that the zone is at. `None` for the middle.
    #[must_use]
    pub fn edge(self) -> Option<DockEdge> {
        DockEdge::ALL.into_iter().find(|&edge| Self::from(edge) == self)
    }
}

/// One of the four sides of a group or of the whole dock.
///
/// [`Self::Left`] is the leading side and [`Self::Right`] the trailing one, as in [`DockZone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockEdge {
    /// The leading side.
    Left,
    /// The trailing side.
    Right,
    /// The upper side.
    Top,
    /// The lower side.
    Bottom,
}

impl DockEdge {
    const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    /// The side on the other hand, from left to right. The others stay.
    #[inline]
    #[must_use]
    pub const fn mirrored(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            edge => edge,
        }
    }

    pub(super) const fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            edge => edge.mirrored(),
        }
    }

    /// The axis of a split that has a side here.
    pub(super) const fn axis(self) -> Orientation {
        match self {
            Self::Left | Self::Right => Orientation::Horizontal,
            Self::Top | Self::Bottom => Orientation::Vertical,
        }
    }

    /// The side of such a split.
    pub(super) const fn side(self) -> SplitSide {
        match self {
            Self::Left | Self::Top => SplitSide::First,
            Self::Right | Self::Bottom => SplitSide::Second,
        }
    }
}

impl From<DockEdge> for DockZone {
    fn from(edge: DockEdge) -> Self {
        match edge {
            DockEdge::Left => Self::Left,
            DockEdge::Right => Self::Right,
            DockEdge::Top => Self::Top,
            DockEdge::Bottom => Self::Bottom,
        }
    }
}

/// Metadata for a single dockable panel tab.
#[derive(Debug, Clone, PartialEq)]
pub struct DockPanel<K> {
    /// Unique panel identifier passed to the content renderer.
    pub id: K,
    /// Human-readable tab label.
    pub title: String,
    /// Whether the user may close this panel from the tab bar.
    pub closable: bool,
    /// What the panel asks of the group it is in, also when another tab is in front.
    pub constraints: DockSizeConstraints,
}

impl<K> DockPanel<K> {
    /// Creates a closable [`DockPanel`] with `id` and `title`.
    pub fn new(id: K, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            closable: true,
            constraints: DockSizeConstraints::NONE,
        }
    }

    /// Configures whether the panel can be closed via [`DockTreeState::close_panel`].
    #[inline]
    pub const fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Sets the least width in logical pixels of the group that the panel is in.
    #[must_use]
    pub fn min_width_px(mut self, px: f32) -> Self {
        self.constraints = self.constraints.with_min_width_px(px);
        self
    }

    /// Sets the least height in logical pixels of the group that the panel is in.
    #[must_use]
    pub fn min_height_px(mut self, px: f32) -> Self {
        self.constraints = self.constraints.with_min_height_px(px);
        self
    }
}

/// Tab group holding one or more panels.
#[derive(Debug, Clone, PartialEq)]
pub struct DockGroup<K> {
    /// Stable group identifier.
    pub id: DockGroupId,
    /// Ordered tabs in this group (always non-empty inside [`DockTreeState`]).
    pub panels: Vec<DockPanel<K>>,
    /// Index of the currently active tab (`< panels.len()`).
    pub active: usize,
    /// Whether only the spine of the group is there.
    pub collapsed: bool,
    /// Constraints of the group itself, besides those of its panels.
    pub constraints: DockSizeConstraints,
}

impl<K> DockGroup<K> {
    /// An open group without constraints that shows the first of `panels`.
    pub(super) const fn new(id: DockGroupId, panels: Vec<DockPanel<K>>) -> Self {
        Self {
            id,
            panels,
            active: 0,
            collapsed: false,
            constraints: DockSizeConstraints::NONE,
        }
    }

    /// The constraints of the group and of all its panels, so that a switch of tabs moves no divider.
    #[must_use]
    pub fn effective_constraints(&self) -> DockSizeConstraints {
        self.panels.iter().fold(self.constraints, |all, panel| all.merge(panel.constraints))
    }
}

/// Two-way split dividing space along `orientation` by `ratio`.
#[derive(Debug, Clone, PartialEq)]
pub struct DockSplit<K> {
    /// Stable split divider identifier.
    pub id: DockSplitId,
    /// Split axis (`Horizontal` = side-by-side; `Vertical` = stacked top/bottom).
    pub orientation: Orientation,
    /// Fraction (`MIN_SPLIT_RATIO..=MAX_SPLIT_RATIO`) allocated to `first`.
    pub ratio: f32,
    /// The ratio that a reset of the divider brings back.
    pub default_ratio: f32,
    /// Leading child (first in reading direction, or top).
    pub first: Box<DockNode<K>>,
    /// Trailing child (last in reading direction, or bottom).
    pub second: Box<DockNode<K>>,
}

/// Binary dock layout tree node: either a tabbed [`Self::Group`] or a two-way [`Self::Split`].
#[derive(Debug, Clone, PartialEq)]
pub enum DockNode<K> {
    /// Leaf tab group.
    Group(DockGroup<K>),
    /// Internal binary split.
    Split(DockSplit<K>),
}

/// Action emitted by [`super::DockLayout`] when the user mutates dock state.
#[derive(Debug, Clone, PartialEq)]
pub enum DockAction<K> {
    /// Active tab switched in `group` to `panel`.
    Activated {
        /// Group whose active tab changed.
        group: DockGroupId,
        /// Newly active panel id.
        panel: K,
    },
    /// Closable `panel` was removed.
    Closed {
        /// Closed panel id.
        panel: K,
    },
    /// `panel` was moved/docked into `target_group` at `zone`.
    Moved {
        /// Moved panel id.
        panel: K,
        /// Target group id.
        target_group: DockGroupId,
        /// Drop zone applied.
        zone: DockZone,
    },
    /// `panel` got the place of `with` in another group, and `with` the place that `panel` had.
    Swapped {
        /// The panel that people took there.
        panel: K,
        /// The panel that was there.
        with: K,
    },
    /// `panel` got a whole side of the dock.
    MovedToEdge {
        /// Moved panel id.
        panel: K,
        /// That side.
        edge: DockEdge,
    },
    /// Tab within `group` was reordered from `from` to `to`.
    Reordered {
        /// Group whose tabs were reordered.
        group: DockGroupId,
        /// Original tab index.
        from: usize,
        /// New tab index.
        to: usize,
    },
    /// Split divider `split` was resized to `ratio`.
    Resized {
        /// Resized split id.
        split: DockSplitId,
        /// Clamped split ratio.
        ratio: f32,
    },
    /// Maximized group toggled (`Some(id)` when maximized, `None` when restored).
    Maximized {
        /// Currently maximized group, if any.
        group: Option<DockGroupId>,
    },
    /// `group` was folded to its spine, or opened again.
    Collapsed {
        /// Folded or opened group.
        group: DockGroupId,
        /// Whether it is folded now.
        collapsed: bool,
    },
}

/// Classifies local pointer coordinates `(local_x, local_y)` inside a group rectangle
/// `(width, height)` into a [`DockZone`] with zero heap allocations.
#[inline]
pub fn hit_test_drop_zone(local_x: f32, local_y: f32, width: f32, height: f32) -> DockZone {
    if !local_x.is_finite()
        || !local_y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return DockZone::Center;
    }
    let nx = (local_x / width).clamp(0.0, 1.0);
    let ny = (local_y / height).clamp(0.0, 1.0);
    const EDGE: f32 = 0.25;
    let d_left = nx;
    let d_right = 1.0 - nx;
    let d_top = ny;
    let d_bottom = 1.0 - ny;
    let min_edge = d_left.min(d_right).min(d_top).min(d_bottom);
    if min_edge >= EDGE {
        return DockZone::Center;
    }
    if (min_edge - d_left).abs() <= f32::EPSILON {
        DockZone::Left
    } else if (min_edge - d_right).abs() <= f32::EPSILON {
        DockZone::Right
    } else if (min_edge - d_top).abs() <= f32::EPSILON {
        DockZone::Top
    } else {
        DockZone::Bottom
    }
}

#[inline]
pub(super) fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
    } else {
        0.5
    }
}

impl<K> DockSplit<K> {
    /// The child on `side`.
    #[must_use]
    pub const fn side(&self, side: SplitSide) -> &DockNode<K> {
        match side {
            SplitSide::First => &self.first,
            SplitSide::Second => &self.second,
        }
    }
}
