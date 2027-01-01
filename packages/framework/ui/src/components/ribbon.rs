//! [`Ribbon`]: an area between two blocks that stand in two scrolling surfaces, from the edge of one to the edge of the other.
//!
//! It knows rectangles only. What the blocks are, and whether two surfaces should be connected, is for the caller to say.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_style::TypedStyle;
use nativeview_svg::{Paint, SvgPicture, SvgValue, VectorPathCmd, VectorShape};
use nativeview_view::{AriaProps, Node, OptTextProp, Prop, View, component, table_value, use_node_rect, use_node_ref};

/// One end of a ribbon: a block, and the part of its surface that people see. Both are in the coordinates of whatever the ribbon
/// is drawn in, and the scroll offset is taken off the block, which may lie outside of `area`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonEnd {
    /// The visible part of the surface.
    pub area: LayoutRect,
    /// The block.
    pub block: LayoutRect,
}

impl RibbonEnd {
    /// The same end in the coordinates of a box at `frame`.
    #[must_use]
    pub fn seen_from(self, frame: LayoutRect) -> Self {
        let moved = |r: LayoutRect| LayoutRect { x: r.x - frame.x, y: r.y - frame.y, ..r };
        Self { area: moved(self.area), block: moved(self.block) }
    }

    fn is_visible(self) -> bool {
        self.block.y < self.area.y + self.area.height && self.block.y + self.block.height > self.area.y
    }

    /// Top and bottom of this end. They stay inside of the area, at least `least` apart. A block out of view leaves a stub at
    /// the edge behind which it lies. While the surface scrolls by one pixel, neither of them moves by more than that.
    fn span(self, least: f32) -> (f32, f32) {
        let room = self.area.height.max(0.0);
        let least = least.max(0.0).min(room);
        let spare = (least - self.block.height).max(0.0) / 2.0;
        let top = self.block.y - self.area.y - spare;
        let bottom = top + self.block.height + 2.0 * spare;
        (self.area.y + top.clamp(0.0, room - least), self.area.y + bottom.clamp(least, room))
    }

    fn is_finite(self) -> bool {
        [self.area, self.block].iter().all(|r| r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite())
    }
}

/// An area between two blocks, from the edge of one to the edge of the other.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    /// Where it begins: `x`, top and bottom.
    start: (f32, f32, f32),
    /// Where it ends.
    end: (f32, f32, f32),
}

/// The ribbon between two blocks, at least `least` high at both ends.
///
/// It runs from the right edge of the left block to the left edge of the right one, over whatever lies between them, and is
/// `None` while both blocks are out of view or when a number is not finite. Whether two surfaces should be connected at all
/// (far apart, one above the other, another one in between) is for the caller to say.
fn ribbon(start: RibbonEnd, end: RibbonEnd, least: f32) -> Option<Span> {
    if !start.is_finite() || !end.is_finite() || !(start.is_visible() || end.is_visible()) {
        return None;
    }
    let rightwards = start.area.x + start.area.width / 2.0 <= end.area.x + end.area.width / 2.0;
    let edge = |side: RibbonEnd, is_left_one: bool| {
        let x = if is_left_one { side.block.x + side.block.width } else { side.block.x };
        x.max(side.area.x).min(side.area.x + side.area.width.max(0.0))
    };
    let (mut from, mut to) = (edge(start, rightwards), edge(end, !rightwards));
    if (to < from) == rightwards && to != from {
        // Attached past each other, the ends meet in the middle instead of crossing.
        from = f32::midpoint(from, to);
        to = from;
    }
    let ((top, bottom), (end_top, end_bottom)) = (start.span(least), end.span(least));
    Some(Span { start: (from, top, bottom), end: (to, end_top, end_bottom) })
}

/// The outline of a ribbon.
///
/// With evenly bent edges a steep ribbon is a thread in the middle. Its two edges move apart there: the upper one bends later
/// on the way down, and earlier on the way up.
fn outline(ribbon: Span) -> Vec<VectorPathCmd> {
    let ((x1, top, bottom), (x2, end_top, end_bottom)) = (ribbon.start, ribbon.end);
    let (a, b) = ((top, bottom), (end_top, end_bottom));
    let rise = f32::midpoint(b.0, b.1) - f32::midpoint(a.0, a.1);
    let steep = ((rise.abs() - (a.1 - a.0).min(b.1 - b.0)) / 80.0).clamp(0.0, 1.0);
    let apart = ((x2 - x1) / 5.0).clamp(-6.0, 6.0) * steep * rise.signum();
    let middle = f32::midpoint(x1, x2);
    let (upper, lower) = (middle + apart, middle - apart);
    vec![
        VectorPathCmd::MoveTo(x1, a.0),
        VectorPathCmd::CubicTo(upper, a.0, upper, b.0, x2, b.0),
        VectorPathCmd::LineTo(x2, b.1),
        VectorPathCmd::CubicTo(lower, b.1, lower, a.1, x1, a.1),
        VectorPathCmd::Close,
    ]
}

/// The outline of a ribbon between two blocks, at least `least` high at both ends. `None` while both are out of view.
///
/// For a drawing of your own. [`Ribbon`] draws one.
#[must_use]
pub fn ribbon_path(start: RibbonEnd, end: RibbonEnd, least: f32) -> Option<Vec<VectorPathCmd>> {
    ribbon(start, end, least).map(outline)
}

/// Draws one ribbon between two blocks over the whole of its parent, for surfaces that have no gutter between them.
///
/// `ends` are in window coordinates, for example from [`crate::components::passage_links::PassageLinks::ribbon_end`]. The
/// application says with `None` when there is nothing to draw: surfaces too far apart or one above the other, another one or a
/// folded one in between. This decides only about blocks out of view.
///
/// Put it before the surfaces in their common parent, which has to be positioned, and give the background to the parent: the
/// ribbon then lies above the background and below the text. It takes no pointer events and is hidden from assistive technology.
///
/// A browser scrolls before it tells the page, so there the ribbon is about one frame behind its blocks while somebody scrolls.
/// A host that draws everything itself, like the desktop one, moves both in the same frame.
#[component]
pub fn Ribbon(
    ends: Prop<Option<[RibbonEnd; 2]>>,
    color: Prop<ColorRgba>,
    /// Smallest height of an end in logical pixels.
    #[prop(default = 7.0)] min_height_px: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let node = use_node_ref();
    let rect = use_node_rect(node);
    let picture = move || {
        let frame = rect.get().filter(|rect| rect.width > 0.0 && rect.height > 0.0)?;
        let [start, end] = ends.get()?.map(|end| end.seen_from(frame));
        let shape = VectorShape::filled(ribbon_path(start, end, min_height_px.get())?, Paint::Color(color.get()));
        Some(SvgPicture::new((0.0, 0.0, frame.width, frame.height), vec![shape]))
    };
    let lines = Node::new()
        .with(table_value::<SvgValue, _>(move || SvgValue { picture: picture(), tint: None, mirror_directional: false }))
        .style(TypedStyle::new().width_pct(100.0).height_pct(100.0));
    Node::new()
        .node_ref(node)
        .test_id(test_id)
        .aria(AriaProps::new().hidden(true))
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_left_px(0.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .pointer_events_none(),
        )
        .child(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
        LayoutRect { x, y, width, height }
    }

    /// Two areas that touch, 600 high from 100 down, with 20 of padding around their blocks.
    fn two(top: f32, height: f32, other: f32) -> (RibbonEnd, RibbonEnd) {
        (
            RibbonEnd { area: rect(0.0, 100.0, 400.0, 600.0), block: rect(20.0, top, 360.0, height) },
            RibbonEnd { area: rect(400.0, 100.0, 300.0, 600.0), block: rect(420.0, other, 260.0, 50.0) },
        )
    }

    #[test]
    fn a_ribbon_runs_over_the_padding_of_two_areas_that_touch() {
        let (a, b) = two(400.0, 40.0, 300.0);
        assert_eq!(ribbon(a, b, 7.0), Some(Span { start: (380.0, 400.0, 440.0), end: (420.0, 300.0, 350.0) }));
        assert_eq!(ribbon(b, a, 7.0), Some(Span { start: (420.0, 300.0, 350.0), end: (380.0, 400.0, 440.0) }), "to the left");
    }

    #[test]
    fn a_block_out_of_view_leaves_a_stub_and_two_leave_nothing() {
        let start = |top, height| {
            let (a, b) = two(top, height, 300.0);
            ribbon(a, b, 7.0).map(|ribbon| (ribbon.start.1, ribbon.start.2))
        };
        assert_eq!(start(80.0, 40.0), Some((100.0, 120.0)), "cut off above");
        assert_eq!(start(-300.0, 40.0), Some((100.0, 107.0)), "above");
        assert_eq!(start(2_000.0, 40.0), Some((693.0, 700.0)), "below");
        assert_eq!(start(400.0, 3.0), Some((398.0, 405.0)), "around the middle of a low one");
        assert_eq!(start(-100.0, 5_000.0), Some((100.0, 700.0)));
        let (a, b) = two(-300.0, 40.0, 900.0);
        assert_eq!(ribbon(a, b, 7.0), None);
    }

    #[test]
    fn a_ribbon_never_jumps_and_never_gets_thinner_than_it_may() {
        for height in [0.0, 4.0, 31.0, 400.0, 2_000.0] {
            let at = |top: i32| {
                let (a, b) = two(top as f32, height, 300.0);
                ribbon(a, b, 7.0).expect("the other one is in view").start
            };
            let mut before = at(-2_200);
            for top in -2_199..900 {
                let now = at(top);
                assert!((now.1 - before.1).abs() <= 1.0 && (now.2 - before.2).abs() <= 1.0, "{height} {top}");
                assert!(now.2 - now.1 >= 7.0 && now.1 >= 100.0 && now.2 <= 700.0, "{height} {top} {now:?}");
                before = now;
            }
        }
    }

    #[test]
    fn blocks_wider_than_their_areas_and_strange_numbers_are_no_problem() {
        let (mut a, b) = two(400.0, 40.0, 300.0);
        a.block.width = 2_000.0;
        assert_eq!(ribbon(a, b, 7.0).map(|ribbon| ribbon.start.0), Some(400.0), "never past its own area");
        let crossing = RibbonEnd { area: rect(390.0, 100.0, 300.0, 600.0), block: rect(390.0, 300.0, 260.0, 50.0) };
        let met = ribbon(a, crossing, 7.0).expect("a ribbon");
        assert_eq!((met.start.0, met.end.0), (395.0, 395.0));
        a.area.height = 0.0;
        assert_eq!(ribbon(a, b, 7.0).map(|ribbon| (ribbon.start.1, ribbon.start.2)), Some((100.0, 100.0)));
        a.block.y = f32::NAN;
        assert_eq!(ribbon(a, b, 7.0), None);
    }

    /// The control points of the upper and of the lower edge.
    fn bends(path: &[VectorPathCmd]) -> (f32, f32) {
        let [_, VectorPathCmd::CubicTo(upper, ..), _, VectorPathCmd::CubicTo(lower, ..), VectorPathCmd::Close] = path else {
            panic!("{path:?}")
        };
        (*upper, *lower)
    }

    #[test]
    fn a_flat_ribbon_bends_evenly_and_a_steep_one_opens() {
        let ribbon = |top: f32| bends(&outline(Span { start: (0.0, 100.0, 146.0), end: (100.0, top, top + 46.0) }));
        assert_eq!(ribbon(100.0), (50.0, 50.0));
        assert_eq!(ribbon(140.0), (50.0, 50.0), "not steeper than it is high");
        assert_eq!(ribbon(600.0), (56.0, 44.0), "on the way down the upper edge bends later");
        assert_eq!(ribbon(-400.0), (44.0, 56.0));
    }

    #[test]
    fn a_ribbon_from_right_to_left_is_the_mirror_image() {
        for (a, b, c, d) in [(100.0, 140.0, 300.0, 320.0), (500.0, 540.0, 20.0, 60.0)] {
            let path = |from: f32, to: f32| outline(Span { start: (from, a, b), end: (to, c, d) });
            let (right, left) = (path(10.0, 90.0), path(90.0, 10.0));
            let mirrored: Vec<_> = right
                .iter()
                .map(|cmd| match *cmd {
                    VectorPathCmd::MoveTo(x, y) => VectorPathCmd::MoveTo(100.0 - x, y),
                    VectorPathCmd::LineTo(x, y) => VectorPathCmd::LineTo(100.0 - x, y),
                    VectorPathCmd::CubicTo(a, b, c, d, x, y) => VectorPathCmd::CubicTo(100.0 - a, b, 100.0 - c, d, 100.0 - x, y),
                    other => other,
                })
                .collect();
            assert_eq!(left, mirrored);
        }
    }
}
