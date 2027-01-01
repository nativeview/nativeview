//! Geometry of [`super::DockLayout`]: where every group, panel and divider is.
//!
//! Everything is in the coordinates of the dock with `x` counted in reading direction, so that the solver, the hit test
//! and the keyboard know nothing of right-to-left. [`DockRect::mirrored`] is the one step from there to the screen.

use nativeview_abi::num::finite_non_neg_f32;
use nativeview_primitives::{SplitMetrics, SplitPlace};
use nativeview_tables::tables::Side;

use crate::focus::Orientation;

use super::config::DockSizeConstraints;
use super::node::{DockGroup, DockGroupId, DockNode, DockSplit, DockSplitId, DockZone, MAX_SPLIT_RATIO, MIN_SPLIT_RATIO, axis_of, clamp_ratio, hit_test_drop_zone};
use super::state::DockTreeState;

/// How far within the dock a pointer is at its edge, and not at the edge of a group.
const EDGE_INSIDE_PX: f32 = 16.0;
/// How far outside of the dock a pointer still is at its edge.
const EDGE_OUTSIDE_PX: f32 = 24.0;
/// How far outside of the dock its edge begins beside a header, so that a click on a tab that slips stays a click.
const EDGE_BESIDE_HEADER_PX: f32 = 8.0;
/// Least height of the place for a swap in the middle of a panel, if there is enough space.
const SWAP_MIN_PX: f32 = 28.0;

/// Rectangle in logical pixels relative to the [`super::DockLayout`], `x` from where lines of text begin.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DockRect {
    /// Distance from the leading edge.
    pub x: f32,
    /// Distance from the top edge.
    pub y: f32,
    /// Width in logical pixels.
    pub width: f32,
    /// Height in logical pixels.
    pub height: f32,
}

impl DockRect {
    /// Zero-sized rect at the origin.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };

    /// Returns `true` when `(px, py)` lies inside this rectangle (with positive area).
    #[inline]
    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && px >= self.x
            && px <= self.x + self.width
            && py >= self.y
            && py <= self.y + self.height
    }

    /// The same rectangle with `x` counted from the other edge of a dock of `dock_width`.
    #[inline]
    #[must_use]
    pub fn mirrored(self, dock_width: f32) -> Self {
        Self { x: dock_width - self.x - self.width, ..self }
    }

    fn center(self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    fn extent(self, axis: Orientation) -> f32 {
        match axis {
            Orientation::Horizontal => self.width,
            Orientation::Vertical => self.height,
        }
    }

    /// The part along `axis` that begins at `from` and is `extent` long.
    fn slice(self, axis: Orientation, from: f32, extent: f32) -> Self {
        match axis {
            Orientation::Horizontal => Self { x: self.x + from, width: extent, ..self },
            Orientation::Vertical => Self { y: self.y + from, height: extent, ..self },
        }
    }
}

/// The space of a dock and the sizes of what is not a panel, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DockViewport {
    /// Width of the whole dock.
    pub width: f32,
    /// Height of the whole dock.
    pub height: f32,
    /// Thickness of the dividers.
    pub divider: f32,
    /// Height of the header above the panels. 0 without headers.
    pub header: f32,
    /// Thickness of the spine of a folded group.
    pub spine: f32,
}

impl DockViewport {
    fn sanitized(self) -> Self {
        Self {
            width: finite_non_neg_f32(self.width),
            height: finite_non_neg_f32(self.height),
            divider: finite_non_neg_f32(self.divider).max(2.0),
            header: finite_non_neg_f32(self.header),
            spine: finite_non_neg_f32(self.spine).max(24.0),
        }
    }
}

/// Where one [`DockNode::Group`] is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockGroupLayout {
    /// Group identifier.
    pub group_id: DockGroupId,
    /// The whole group, or its spine.
    pub rect: DockRect,
    /// The panel, below the header.
    pub body_rect: DockRect,
    /// Whether the group can be seen: no other one is maximized.
    pub visible: bool,
    /// The axis along which the group is folded, if it is. A spine folded along the horizontal axis is an upright bar,
    /// one folded along the vertical axis a lying one.
    pub spine: Option<Orientation>,
}

impl DockGroupLayout {
    /// The header above the panel.
    #[must_use]
    pub fn header_rect(&self) -> DockRect {
        DockRect { height: self.body_rect.y - self.rect.y, ..self.rect }
    }

    /// The two places in the middle of the panel with [`DockCenterDrop::TabAndSwap`](super::DockCenterDrop::TabAndSwap):
    /// the one for a tab, and below it the one for a swap. Together they are [`DockZone::Center`].
    #[must_use]
    pub fn center_rects(&self) -> [DockRect; 2] {
        let DockRect { x, y, width, height } = self.body_rect;
        let swap = (height / 6.0).max(SWAP_MIN_PX).min(height / 4.0);
        let middle = DockRect { x: x + width / 4.0, width: width / 2.0, y: y + height / 4.0, height: height / 2.0 - swap };
        [middle, DockRect { y: middle.y + middle.height, height: swap, ..middle }]
    }
}

/// Where one [`DockNode::Split`] and its divider are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockSplitLayout {
    /// Split identifier.
    pub split_id: DockSplitId,
    /// Split axis.
    pub orientation: Orientation,
    /// The draggable bar.
    pub divider_rect: DockRect,
    /// The part of the space without the divider that `first` has.
    pub effective_ratio: f32,
    /// Least ratio that the pixel minimums allow while both sides are open.
    pub min_ratio: f32,
    /// Greatest ratio that the pixel minimums allow while both sides are open.
    pub max_ratio: f32,
    /// Extent of `first` along the axis.
    pub first_px: f32,
    /// Extent of `second` along the axis.
    pub second_px: f32,
    /// Space of both sides together.
    pub usable_px: f32,
    /// Extent below which a drag folds `first`, and above which it opens it. 0 when a drag never folds it.
    pub first_collapse_px: f32,
    /// The same for `second`.
    pub second_collapse_px: f32,
    /// Whether the divider can be seen: no group is maximized.
    pub visible: bool,
    /// Whether people can move the divider. Between the spines of a side that is folded as a whole, there is nothing to
    /// move.
    pub resizable: bool,
}

/// Where every group and split of a [`DockTreeState`] is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DockLayoutGeometry {
    /// The space it was made for.
    pub viewport: DockViewport,
    /// Groups from the leading to the trailing one.
    pub groups: Vec<DockGroupLayout>,
    /// Splits, an outer one before those inside it.
    pub splits: Vec<DockSplitLayout>,
}

impl DockLayoutGeometry {
    /// The geometry of `state` in `viewport`.
    #[must_use]
    pub fn of<K>(state: &DockTreeState<K>, viewport: DockViewport) -> Self
    where
        K: Clone + Eq + 'static,
    {
        let mut geometry = Self { viewport: viewport.sanitized(), ..Self::default() };
        geometry.solve(state);
        geometry
    }

    /// Takes another space. [`Self::solve`] has to follow.
    pub(super) fn resize(&mut self, viewport: DockViewport) {
        self.viewport = viewport.sanitized();
    }

    /// Computes everything again for `state`, in the memory it has.
    pub fn solve<K: Clone + Eq + 'static>(&mut self, state: &DockTreeState<K>) {
        self.groups.clear();
        self.splits.clear();
        let Some(root) = state.root() else {
            return;
        };
        let DockViewport { width, height, .. } = self.viewport;
        let rect = DockRect { width, height, ..DockRect::ZERO };
        if let Some(maximized) = state.maximized_group() {
            self.place_maximized(root, maximized, rect);
        } else {
            self.place(root, rect, None);
        }
    }

    /// Looks up the computed layout for `group_id`.
    #[inline]
    #[must_use]
    pub fn group(&self, group_id: DockGroupId) -> Option<&DockGroupLayout> {
        self.groups.iter().find(|g| g.group_id == group_id)
    }

    /// Looks up the computed layout for `split_id`.
    #[inline]
    #[must_use]
    pub fn split(&self, split_id: DockSplitId) -> Option<&DockSplitLayout> {
        self.splits.iter().find(|s| s.split_id == split_id)
    }

    /// The group and zone at `(x, y)`. A header or a spine takes a new tab, the edges of a panel split it.
    #[must_use]
    pub fn hit_test(&self, x: f32, y: f32) -> Option<(DockGroupId, DockZone)> {
        let group = self.groups.iter().find(|g| g.visible && g.rect.contains(x, y))?;
        let body = group.body_rect;
        if group.spine.is_some() || y < body.y {
            return Some((group.group_id, DockZone::Center));
        }
        let zone = hit_test_drop_zone(x - body.x, y - body.y, body.width, body.height);
        Some((group.group_id, zone))
    }

    /// The edge of the dock at `(x, y)`. It reaches a little further in and out. Over a header there is none, and beside
    /// one it begins outside of the dock.
    #[must_use]
    pub fn edge_at(&self, x: f32, y: f32) -> Option<Side> {
        let DockViewport { width, height, .. } = self.viewport;
        let (near_x, near_y) = (x.max(0.0).min(width), y.max(0.0).min(height));
        let is_header = |group: &DockGroupLayout| {
            group.visible && group.spine.is_none() && near_y < group.body_rect.y && group.rect.contains(near_x, near_y)
        };
        let at_header = self.groups.iter().any(is_header);
        let inside = |extent: f32| if at_header { -EDGE_BESIDE_HEADER_PX } else { EDGE_INSIDE_PX.min(extent / 8.0) };
        let edges = [
            (Side::Left, x, inside(width)),
            (Side::Right, width - x, inside(width)),
            (Side::Top, y, inside(height)),
            (Side::Bottom, height - y, inside(height)),
        ];
        if !edges.iter().all(|&(_, away, _)| away >= -EDGE_OUTSIDE_PX) {
            return None;
        }
        let near = edges.into_iter().filter(|&(_, away, reach)| away < reach);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(edge, ..)| edge)
    }

    /// The group in the middle of the edge of the dock at `edge`.
    pub(super) fn group_at_edge(&self, edge: Side) -> Option<DockGroupId> {
        let DockViewport { width, height, .. } = self.viewport;
        let away = |rect: DockRect| match edge {
            Side::Left => rect.x,
            Side::Right => width - rect.x - rect.width,
            Side::Top => rect.y,
            Side::Bottom => height - rect.y - rect.height,
        };
        let off_middle = |rect: DockRect| match axis_of(edge) {
            Orientation::Horizontal => (rect.center().1 - height * 0.5).abs(),
            Orientation::Vertical => (rect.center().0 - width * 0.5).abs(),
        };
        let at_edge = self.groups.iter().filter(|group| group.visible && away(group.rect) < 0.5);
        at_edge.min_by(|a, b| off_middle(a.rect).total_cmp(&off_middle(b.rect))).map(|group| group.group_id)
    }

    /// The nearest group in the direction of `edge`, seen from `from`.
    pub(super) fn neighbour(&self, from: DockGroupId, edge: Side) -> Option<DockGroupId> {
        let from = self.group(from)?;
        let (x, y) = from.rect.center();
        let away = |to: &DockGroupLayout| {
            let (to_x, to_y) = to.rect.center();
            let (along, across) = match edge {
                Side::Left => (x - to_x, to_y - y),
                Side::Right => (to_x - x, to_y - y),
                Side::Top => (y - to_y, to_x - x),
                Side::Bottom => (to_y - y, to_x - x),
            };
            // Beside is nearer than behind: a group straight ahead wins over one at a slant.
            (along > 0.5).then_some(along + across.abs() * 2.0)
        };
        let others = self.groups.iter().filter(|to| to.visible && to.group_id != from.group_id);
        let ranked = others.filter_map(|to| Some((to.group_id, away(to)?)));
        ranked.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
    }

    fn group_at<K>(&self, group: &DockGroup<K>, rect: DockRect) -> DockGroupLayout {
        let header = self.viewport.header.min(rect.height);
        DockGroupLayout {
            group_id: group.id,
            rect,
            body_rect: DockRect { y: rect.y + header, height: rect.height - header, ..rect },
            visible: true,
            spine: None,
        }
    }

    fn place_maximized<K>(&mut self, node: &DockNode<K>, maximized: DockGroupId, rect: DockRect) {
        node.each_group(&mut |group| {
            let is_it = group.id == maximized;
            let layout = self.group_at(group, if is_it { rect } else { DockRect::ZERO });
            self.groups.push(DockGroupLayout { visible: is_it, ..layout });
        });
        node.each_split(&mut |split| {
            self.splits.push(DockSplitLayout {
                split_id: split.id,
                orientation: split.orientation,
                divider_rect: DockRect::ZERO,
                effective_ratio: split.ratio,
                min_ratio: MIN_SPLIT_RATIO,
                max_ratio: MAX_SPLIT_RATIO,
                first_px: 0.0,
                second_px: 0.0,
                usable_px: 0.0,
                first_collapse_px: 0.0,
                second_collapse_px: 0.0,
                visible: false,
                resizable: false,
            });
        });
    }

    /// Places `node` in `rect`. `folded` is the axis along which it is folded as a part of a side that is folded as a
    /// whole: `rect` is as thick as its spines then.
    fn place<K>(&mut self, node: &DockNode<K>, rect: DockRect, folded: Option<Orientation>) {
        match node {
            DockNode::Group(group) if group.collapsed => {
                // A group that is all there is folds to the leading edge.
                let axis = folded.unwrap_or(Orientation::Horizontal);
                let extent = self.viewport.spine.min(rect.extent(axis));
                self.groups.push(DockGroupLayout {
                    group_id: group.id,
                    rect: rect.slice(axis, 0.0, extent),
                    body_rect: DockRect::ZERO,
                    visible: true,
                    spine: Some(axis),
                });
            }
            DockNode::Group(group) => {
                let layout = self.group_at(group, rect);
                self.groups.push(layout);
            }
            DockNode::Split(split) => self.place_split(split, rect, folded),
        }
    }

    fn place_split<K>(&mut self, split: &DockSplit<K>, rect: DockRect, folded: Option<Orientation>) {
        let axis = split.orientation;
        let divider = self.viewport.divider.min(rect.extent(axis));
        let usable = rect.extent(axis) - divider;
        let first = Needs::of(&split.first, &self.viewport);
        let second = Needs::of(&split.second, &self.viewport);
        // Bars of one side that lie one behind the other share its length like the panels did.
        let is_shared = folded.is_some_and(|folded| folded != axis);
        let extents = if is_shared {
            Extents::shared(split.ratio, usable)
        } else {
            Extents::of(split.ratio, usable, &first, &second, axis)
        };
        let Extents { first_px, second_px, min_ratio, max_ratio } = extents;
        self.splits.push(DockSplitLayout {
            split_id: split.id,
            orientation: axis,
            divider_rect: rect.slice(axis, first_px, divider),
            effective_ratio: if usable > 0.0 { first_px / usable } else { split.ratio },
            min_ratio,
            max_ratio,
            first_px,
            second_px,
            usable_px: usable,
            first_collapse_px: first.collapse_px(axis),
            second_collapse_px: second.collapse_px(axis),
            visible: true,
            resizable: folded.is_none(),
        });
        let fold = |needs: &Needs| folded.or(needs.collapsed.then_some(axis));
        self.place(&split.first, rect.slice(axis, 0.0, first_px), fold(&first));
        self.place(&split.second, rect.slice(axis, first_px + divider, second_px), fold(&second));
    }
}

/// What a side of a split needs along the horizontal and the vertical axis.
struct Needs {
    /// Least size.
    min: [f32; 2],
    /// Least size once the side is open, if it is folded as a whole.
    open_min: [f32; 2],
    /// Size below which a drag folds the side.
    collapse: [f32; 2],
    /// Whether only spines are left of it.
    collapsed: bool,
}

const fn at(axis: Orientation) -> usize {
    match axis {
        Orientation::Horizontal => 0,
        Orientation::Vertical => 1,
    }
}

impl Needs {
    fn of<K>(node: &DockNode<K>, viewport: &DockViewport) -> Self {
        let split = match node {
            DockNode::Group(group) => {
                let DockSizeConstraints { min_width_px, min_height_px, collapse_threshold_px } =
                    group.effective_constraints();
                let open_min = [min_width_px, min_height_px];
                let min = if group.collapsed { [viewport.spine; 2] } else { open_min };
                return Self { min, open_min, collapse: [collapse_threshold_px; 2], collapsed: group.collapsed };
            }
            DockNode::Split(split) => split,
        };
        let (first, second) = (Self::of(&split.first, viewport), Self::of(&split.second, viewport));
        let along = at(split.orientation);
        let both = |a: [f32; 2], b: [f32; 2]| {
            let mut min = [a[0].max(b[0]), a[1].max(b[1])];
            min[along] = a[along] + viewport.divider + b[along];
            min
        };
        let (min, collapsed) = (both(first.min, second.min), first.collapsed && second.collapsed);
        let open_min = if collapsed { both(first.open_min, second.open_min) } else { min };
        let mut all = Self { min, open_min, collapse: [0.0; 2], collapsed };
        for axis in 0..2 {
            let (a, b) = (first.collapse[axis], second.collapse[axis]);
            // A drag folds a side as a whole, or not at all.
            if a > 0.0 && b > 0.0 {
                all.collapse[axis] = if axis == along { a + viewport.divider + b } else { a.max(b) };
            }
        }
        all
    }

    const fn min_px(&self, axis: Orientation) -> f32 {
        self.min[at(axis)]
    }

    /// A folded side also opens without a threshold, once it is clearly dragged away from the edge.
    fn collapse_px(&self, axis: Orientation) -> f32 {
        let threshold = self.collapse[at(axis)];
        if self.collapsed { threshold.max(self.min_px(axis) * 1.5) } else { threshold }
    }
}

struct Extents {
    first_px: f32,
    second_px: f32,
    min_ratio: f32,
    max_ratio: f32,
}

impl Extents {
    fn shared(ratio: f32, usable: f32) -> Self {
        let first_px = usable * clamp_ratio(ratio);
        Self {
            first_px,
            second_px: usable - first_px,
            min_ratio: MIN_SPLIT_RATIO,
            max_ratio: MAX_SPLIT_RATIO,
        }
    }

    fn of(ratio: f32, usable: f32, first: &Needs, second: &Needs, axis: Orientation) -> Self {
        let (first_min, second_min) = (first.open_min[at(axis)], second.open_min[at(axis)]);
        let floor = usable * MIN_SPLIT_RATIO;
        let (mut from, mut to) = (first_min.max(floor), usable - second_min.max(floor));
        if from > to {
            // The minimums in pixels count for more than the tenth that every side has.
            (from, to) = (first_min, usable - second_min);
        }
        if from > to {
            // Not enough space for both: each gives up the same part.
            from = usable * clamp_ratio(first_min / (first_min + second_min));
            to = from;
        }
        let (first_spine, second_spine) = (first.min_px(axis).min(usable), second.min_px(axis).min(usable));
        let (first_px, second_px) = match (first.collapsed, second.collapsed) {
            // What is left over stays empty: a spine is never wider than a spine.
            (true, true) => (first_spine, second_spine.min(usable - first_spine)),
            (true, false) => (first_spine, usable - first_spine),
            (false, true) => (usable - second_spine, second_spine),
            (false, false) => {
                let first_px = (usable * clamp_ratio(ratio)).clamp(from, to);
                (first_px, usable - first_px)
            }
        };
        let (min_ratio, max_ratio) =
            if usable > 0.0 { (from / usable, to / usable) } else { (MIN_SPLIT_RATIO, MAX_SPLIT_RATIO) };
        Self { first_px, second_px, min_ratio, max_ratio }
    }
}

impl DockSplitLayout {
    /// What the divider of `split` needs to know.
    pub(super) fn metrics<K>(&self, split: &DockSplit<K>) -> SplitMetrics {
        SplitMetrics {
            place: SplitPlace { ratio: split.ratio, folded: [split.first.is_collapsed(), split.second.is_collapsed()] },
            default_ratio: split.default_ratio,
            min_ratio: self.min_ratio,
            max_ratio: self.max_ratio,
            usable_px: self.usable_px,
            side_px: [self.first_px, self.second_px],
            foldable: [true; 2],
            fold_below_px: [self.first_collapse_px, self.second_collapse_px],
        }
    }
}
