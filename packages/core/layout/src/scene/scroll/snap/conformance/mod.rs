//! Conformance cases of item-level scroll snap ([INV:scroll-snap-conformance]). `nv codegen abi`
//! evaluates every case with the reference ([`for_each_snap_item`], [`AxisSnapSolver`]) and emits the
//! scenes plus the computed answers as `.generated.` vectors that the C++, Swift, Java and Dart host
//! suites run against their ports. Only the scenes are written here; every answer is computed.
//!
//! Slot 1 is the root and slot 2 the scroll container, 300 x 100 at (10, 20): boxes are absolute, so
//! a port that forgets the origin of the container fails.
//!
//! [`AxisSnapSolver`]: super::AxisSnapSolver

use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, Display, Layout, Overflow, Overlay, OverlayFlags, Position, Scroll, ScrollAxes,
    ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, Visual, register_core_tables,
};

use super::super::super::style_cascade::{NoResponsivePatches, ResponsivePatches, StyleCascade};
use super::super::engine::ScrollAxis;
use super::{for_each_snap_item, resolve_scene_axis_snap};

/// The scroll container in every case.
pub const CONTAINER: NodeId = NodeId::new(2, 0);

/// Box of the container.
const VIEW: LayoutRect = LayoutRect { x: 10.0, y: 20.0, width: 300.0, height: 100.0 };

/// One node of a case's scene.
#[derive(Debug, Clone, Copy)]
pub struct SnapNode {
    /// The parent (`NodeId::NULL`: none).
    pub parent: NodeId,
    /// Absolute box.
    pub rect: LayoutRect,
    /// CSS `display`.
    pub display: Display,
    /// CSS `position`.
    pub position: Position,
    /// The root of an open overlay, in the top layer.
    pub is_top_layer: bool,
    /// `scroll-snap-align`.
    pub align: ScrollSnapAlign,
    /// `scroll-snap-stop`.
    pub stop: ScrollSnapStop,
    /// Axes of the `Scroll` row, if the node has one.
    pub axes: Option<ScrollAxes>,
    /// CSS `overflow` on both axes.
    pub overflow: Overflow,
}

impl SnapNode {
    /// A plain box under `parent`, `x` and `y` from the origin of the container.
    fn new(parent: NodeId, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            parent,
            rect: LayoutRect { x: VIEW.x + x, y: VIEW.y + y, width, height },
            display: Display::Flex,
            position: Position::Static,
            is_top_layer: false,
            align: ScrollSnapAlign::None,
            stop: ScrollSnapStop::Normal,
            axes: None,
            overflow: Overflow::Visible,
        }
    }

    /// A box as large as the container, `page` pages from its start.
    fn page(parent: NodeId, page: f32) -> Self {
        Self::new(parent, page * VIEW.width, 0.0, VIEW.width, VIEW.height)
    }

    fn align(self, align: ScrollSnapAlign) -> Self {
        Self { align, ..self }
    }

    fn start(self) -> Self {
        self.align(ScrollSnapAlign::Start)
    }

    fn always(self) -> Self {
        Self { stop: ScrollSnapStop::Always, ..self }
    }

    fn display(self, display: Display) -> Self {
        Self { display, ..self }
    }

    fn position(self, position: Position) -> Self {
        Self { position, ..self }
    }

    fn scrolls(self, axes: ScrollAxes) -> Self {
        Self { axes: Some(axes), ..self }
    }

    fn overflow(self, overflow: Overflow) -> Self {
        Self { overflow, ..self }
    }
}

/// A gesture that ends: at `current` along `axis`, and would come to rest at `projected`.
#[derive(Debug, Clone, Copy)]
pub struct SnapFling {
    /// The axis it moves along.
    pub axis: ScrollAxis,
    /// Offset where it ends.
    pub current: f32,
    /// Offset where scrolling would stop without snap items.
    pub projected: f32,
}

/// One scene, and the gestures that end in it.
#[derive(Debug, Clone)]
pub struct SnapCase {
    /// Human-readable conformance case name.
    pub name: &'static str,
    /// `scroll-snap-type` axis of the container.
    pub axis: ScrollSnapAxis,
    /// `scroll-snap-type` strictness of the container.
    pub strictness: ScrollSnapStrictness,
    /// `[top, right, bottom, left]` `scroll-padding` of the container.
    pub padding: [u16; 4],
    /// Whether the container is right to left: its offsets go from `-max` to `0`.
    pub is_rtl: bool,
    /// Size of what scrolls.
    pub content: (f32, f32),
    /// Nodes of slots `1..`, each after its parent. Children are in document order.
    pub nodes: Vec<SnapNode>,
    /// Gestures to resolve.
    pub flings: Vec<SnapFling>,
}

/// The reference answers of one [`SnapCase`].
#[derive(Debug, Clone, PartialEq)]
pub struct SnapVerdict {
    /// The snap items in document order.
    pub items: Vec<NodeId>,
    /// Offset where each gesture comes to rest, and the index of the item there.
    pub rests: Vec<(f32, Option<u32>)>,
}

impl SnapCase {
    /// `Mandatory` along `axis` with one page of content per item in `pages`.
    fn new(name: &'static str, axis: ScrollSnapAxis, pages: f32) -> Self {
        let (is_x, is_y) = axis.axes();
        let content = |snaps: bool, view: f32| if snaps { view * pages } else { view };
        let axes = match (is_x, is_y) {
            (true, true) => ScrollAxes::Both,
            (true, false) => ScrollAxes::Horizontal,
            _ => ScrollAxes::Vertical,
        };
        let root = SnapNode { rect: LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }, ..SnapNode::page(NodeId::NULL, 0.0) };
        Self {
            name,
            axis,
            strictness: ScrollSnapStrictness::Mandatory,
            padding: [0; 4],
            is_rtl: false,
            content: (content(is_x, VIEW.width), content(is_y, VIEW.height)),
            nodes: vec![root, SnapNode::page(NodeId::ROOT, 0.0).scrolls(axes)],
            flings: Vec::new(),
        }
    }

    /// Adds a node and returns its id.
    fn add(&mut self, node: SnapNode) -> NodeId {
        self.nodes.push(node);
        NodeId::new(self.nodes.len() as u32, 0)
    }

    /// Adds `depth` boxes in each other below `parent`, all like `node`, and returns the innermost.
    fn nest(&mut self, parent: NodeId, depth: usize, node: SnapNode) -> NodeId {
        (0..depth).fold(parent, |parent, _| self.add(SnapNode { parent, ..node }))
    }

    /// Adds gestures along `axis` as `(current, projected)`.
    fn flings(mut self, axis: ScrollAxis, flings: &[(f32, f32)]) -> Self {
        self.flings.extend(flings.iter().map(|&(current, projected)| SnapFling { axis, current, projected }));
        self
    }

    /// Runs the reference over this case.
    pub fn evaluate(&self) -> SnapVerdict {
        let store = self.store();
        let cascade = StyleCascade::<dyn ResponsivePatches> { responsive: &NoResponsivePatches, interaction: None, inert: None };
        let mut items = Vec::new();
        for_each_snap_item(&store, cascade, CONTAINER, &mut |id, _, _| items.push(id));
        let layout_of = |id: NodeId| self.nodes.get(id.index().checked_sub(1)?).map(|node| node.rect);
        let rests = self.flings.iter().map(|fling| {
            let max = match fling.axis {
                ScrollAxis::X => self.content.0 - VIEW.width,
                ScrollAxis::Y => self.content.1 - VIEW.height,
            };
            let is_rtl = self.is_rtl && fling.axis == ScrollAxis::X;
            let target = resolve_scene_axis_snap(
                &store, layout_of, cascade, self.is_rtl, CONTAINER, fling.axis, fling.current,
                fling.projected, fling.projected - fling.current, max,
            );
            let free = if is_rtl { fling.projected.clamp(-max, 0.0) } else { fling.projected.clamp(0.0, max) };
            target.map_or((free, None), |target| (target.offset, Some(target.item_index.raw())))
        });
        SnapVerdict { rests: rests.collect(), items }
    }

    fn store(&self) -> NodeStore {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let ids: Vec<NodeId> = (0..self.nodes.len()).map(|at| if at == 0 { NodeId::ROOT } else { tx.create() }).collect();
        for (at, (&id, node)) in ids.iter().zip(&self.nodes).enumerate() {
            assert_eq!(id, NodeId::new(at as u32 + 1, 0), "{}: ids follow the order of the nodes", self.name);
            tx.edit::<Layout>(id)
                .display(node.display)
                .position(node.position)
                .scroll_snap_align(node.align)
                .scroll_snap_stop(node.stop);
            tx.edit::<Visual>(id).overflow_x(node.overflow).overflow_y(node.overflow);
            if let Some(axes) = node.axes {
                tx.edit::<Scroll>(id).axes(axes);
            }
            if node.is_top_layer {
                tx.edit::<Overlay>(id).options(OverlayFlags::OPEN);
            }
            let children = ids.iter().zip(&self.nodes).filter(|(_, child)| child.parent == id);
            tx.set_children(id, &children.map(|(&child, _)| child).collect::<Vec<_>>());
        }
        let [top, right, bottom, left] = self.padding;
        tx.edit::<Layout>(CONTAINER).direction(if self.is_rtl { Direction::Rtl } else { Direction::Ltr });
        tx.edit::<Scroll>(CONTAINER)
            .scroll_snap_axis(self.axis)
            .scroll_snap_strictness(self.strictness)
            .scroll_padding_top(top)
            .scroll_padding_right(right)
            .scroll_padding_bottom(bottom)
            .scroll_padding_left(left);
        tx.commit_into(&mut ChangeSet::default());
        store
    }
}

/// Every conformance case.
pub fn snap_cases() -> Vec<SnapCase> {
    vec![
        board("items below the nodes of a virtual list", false),
        board("items below the nodes of a virtual list, right to left", true),
        deep(),
        recycled(),
        left_out(),
        contents(),
        scroll_boxes(),
        padded(),
        both_axes(),
        without_items(),
    ]
}

/// The board of a collection on a phone: canvas, slot and remount node of a list are between the
/// container and its stages, and every stage has a list of its own.
fn board(name: &'static str, is_rtl: bool) -> SnapCase {
    let mut case = SnapCase { is_rtl, ..SnapCase::new(name, ScrollSnapAxis::X, 4.0) };
    let sign = if is_rtl { -1.0 } else { 1.0 };
    let canvas = SnapNode::new(CONTAINER, if is_rtl { -900.0 } else { 0.0 }, 0.0, 1200.0, 100.0);
    let canvas = case.add(canvas.position(Position::Relative));
    for page in 0..4_u8 {
        let page = sign * f32::from(page);
        let slot = case.add(SnapNode::page(canvas, page).position(Position::Absolute));
        let remount = case.add(SnapNode::page(slot, page).display(Display::Contents));
        let stage = case.add(SnapNode::page(remount, page).start().always());
        let list = case.add(SnapNode::page(stage, page).scrolls(ScrollAxes::Vertical));
        case.add(SnapNode::page(list, page).start());
    }
    case.flings(ScrollAxis::X, &[
        // At rest, a slow drag to each side of the middle, and flings that would pass one and three stages.
        (0.0, 0.0), (sign * 140.0, sign * 140.0), (sign * 160.0, sign * 160.0),
        (sign * 40.0, sign * 640.0), (sign * 40.0, sign * 5_000.0),
        // Back again, from the last stage and from between two stages.
        (sign * 880.0, sign * -5_000.0), (sign * 560.0, sign * 20.0), (sign * 310.0, sign * 290.0),
    ])
}

/// Twice as many boxes between the container and its items as the old walks could go down.
fn deep() -> SnapCase {
    let mut case = SnapCase::new("items 40 boxes down", ScrollSnapAxis::X, 3.0);
    for page in 0..3_u8 {
        let page = f32::from(page);
        let inner = case.nest(CONTAINER, 39, SnapNode::page(NodeId::NULL, page));
        case.add(SnapNode::page(inner, page).start());
    }
    let inner = case.nest(CONTAINER, 39, SnapNode::page(NodeId::NULL, 0.0).display(Display::Contents));
    case.add(SnapNode::new(inner, 450.0, 0.0, 100.0, 100.0).start());
    case.flings(ScrollAxis::X, &[(0.0, 320.0), (0.0, 440.0), (0.0, 900.0)])
}

/// A list uses its slots again, so what is first in the document can be last on the screen.
fn recycled() -> SnapCase {
    let mut case = SnapCase::new("document order is not visual order", ScrollSnapAxis::X, 3.0);
    let canvas = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 900.0, 100.0));
    for page in [2.0, 0.0, 1.0] {
        let slot = case.add(SnapNode::page(canvas, page).position(Position::Absolute));
        case.add(SnapNode::page(slot, page).start().always());
    }
    case.flings(ScrollAxis::X, &[(0.0, 0.0), (10.0, 900.0), (310.0, 900.0), (590.0, 0.0)])
}

/// Each of these would be the nearest item at 100 if a walk found it.
fn left_out() -> SnapCase {
    let mut case = SnapCase::new("hidden, fixed and top-layer nodes, and items in items", ScrollSnapAxis::X, 3.0);
    let decoy = |parent| SnapNode::new(parent, 100.0, 0.0, 50.0, 50.0).start().always();
    let wrapper = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 900.0, 100.0));
    case.add(decoy(wrapper).display(Display::None));
    let hidden = case.add(SnapNode::page(wrapper, 0.0).display(Display::None));
    case.add(decoy(hidden));
    case.add(decoy(wrapper).position(Position::Fixed));
    let fixed = case.add(SnapNode::page(wrapper, 0.0).position(Position::Fixed));
    case.add(decoy(fixed));
    case.add(SnapNode { is_top_layer: true, ..decoy(wrapper) });
    let dialog = case.add(SnapNode { is_top_layer: true, ..SnapNode::page(wrapper, 0.0) });
    case.add(decoy(dialog));
    for page in 0..3_u8 {
        let item = case.add(SnapNode::page(wrapper, f32::from(page)).start());
        let inner = case.add(SnapNode::page(item, f32::from(page)));
        case.add(decoy(inner));
    }
    case.flings(ScrollAxis::X, &[(0.0, 100.0), (0.0, 500.0), (600.0, 100.0)])
}

/// A box-less node has no box to snap to or to scroll or to fix, but what is in it is there.
fn contents() -> SnapCase {
    let mut case = SnapCase::new("display: contents on the way", ScrollSnapAxis::X, 3.0);
    let outer = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 0.0, 0.0).display(Display::Contents));
    let inner = SnapNode::new(outer, 100.0, 0.0, 0.0, 0.0).display(Display::Contents);
    let inner = case.add(inner.start().scrolls(ScrollAxes::Both).position(Position::Fixed));
    case.add(SnapNode::page(inner, 0.0).start());
    let wrapper = case.add(SnapNode::page(outer, 1.0));
    let last = case.add(SnapNode::page(wrapper, 1.0).display(Display::Contents));
    case.add(SnapNode::page(last, 1.0).start());
    case.add(SnapNode::page(CONTAINER, 2.0).start());
    case.flings(ScrollAxis::X, &[(0.0, 100.0), (0.0, 200.0), (0.0, 500.0)])
}

/// Which boxes keep the items in them, as `scroll`, `auto` and `hidden` do in CSS, and which do not.
fn scroll_boxes() -> SnapCase {
    let mut case = SnapCase::new("nested scroll containers", ScrollSnapAxis::X, 4.0);
    let decoy = |parent, x| SnapNode::new(parent, x, 0.0, 50.0, 50.0).start().always();
    let wrapper = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 1200.0, 100.0));
    for node in [
        SnapNode::page(wrapper, 0.0).scrolls(ScrollAxes::Vertical),
        SnapNode::page(wrapper, 0.0).scrolls(ScrollAxes::Horizontal),
        SnapNode::page(wrapper, 0.0).overflow(Overflow::Scroll),
        SnapNode::page(wrapper, 0.0).overflow(Overflow::Auto),
        SnapNode::page(wrapper, 0.0).overflow(Overflow::Hidden),
    ] {
        let scroller = case.add(node);
        case.add(decoy(scroller, 100.0));
    }
    // A nested scroller can be an item itself.
    let scroller = case.add(SnapNode::page(wrapper, 0.0).scrolls(ScrollAxes::Horizontal).start());
    case.add(decoy(scroller, 100.0));
    let clip = case.add(SnapNode::page(wrapper, 1.0).overflow(Overflow::Clip));
    case.add(SnapNode::page(clip, 1.0).start());
    let still = case.add(SnapNode::page(wrapper, 2.0).scrolls(ScrollAxes::None));
    case.add(SnapNode::page(still, 2.0).start());
    case.flings(ScrollAxis::X, &[(0.0, 100.0), (0.0, 280.0), (0.0, 620.0), (0.0, 900.0)])
}

/// Vertical, with padding and other alignments, and only near an item.
fn padded() -> SnapCase {
    let mut case = SnapCase {
        strictness: ScrollSnapStrictness::Proximity,
        padding: [10, 0, 20, 0],
        ..SnapCase::new("nested items of every alignment near the padded port", ScrollSnapAxis::Y, 5.0)
    };
    let list = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 300.0, 500.0));
    for (y, align) in [
        (100.0, ScrollSnapAlign::Start), (220.0, ScrollSnapAlign::Center), (330.0, ScrollSnapAlign::End),
    ] {
        let row = case.add(SnapNode::new(list, 0.0, y, 300.0, 60.0));
        case.add(SnapNode::new(row, 0.0, y, 300.0, 40.0).align(align));
    }
    case.flings(ScrollAxis::Y, &[(0.0, 95.0), (0.0, 120.0), (200.0, 185.0), (300.0, 284.0), (300.0, 380.0)])
}

/// A plane that snaps in both directions.
fn both_axes() -> SnapCase {
    let mut case = SnapCase::new("both axes", ScrollSnapAxis::Both, 2.0);
    let plane = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 600.0, 200.0));
    for (x, y) in [(0.0, 0.0), (300.0, 0.0), (0.0, 100.0), (300.0, 100.0)] {
        let cell = case.add(SnapNode::new(plane, x, y, 300.0, 100.0));
        case.add(SnapNode::new(cell, x, y, 300.0, 100.0).start());
    }
    case.flings(ScrollAxis::X, &[(10.0, 200.0), (290.0, 40.0)]).flings(ScrollAxis::Y, &[(10.0, 80.0)])
}

/// Nothing to snap to: scrolling ends where it would.
fn without_items() -> SnapCase {
    let mut case = SnapCase::new("no items", ScrollSnapAxis::X, 3.0);
    let wrapper = case.add(SnapNode::new(CONTAINER, 0.0, 0.0, 900.0, 100.0));
    case.add(SnapNode::page(wrapper, 1.0));
    case.flings(ScrollAxis::X, &[(0.0, 130.0), (0.0, 5_000.0)])
}

#[cfg(test)]
mod tests;
