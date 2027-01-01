//! The space between two surfaces, with a line or a ribbon from every passage to its counterpart.

use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_svg::{Paint, StrokeCap, StrokeDash, SvgPicture, SvgValue, VectorPathCmd, VectorShape};
use nativeview_view::{component, table_value, AriaProps, use_node_rect, use_node_ref, Node, OptProp, OptTextProp, Prop, View};

use crate::components::ribbon::ribbon_path;
use crate::components::passage_links::{Attachment, LinkSide, PassageLinks};

/// The shape between a passage and its counterpart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorShape {
    /// A short tick that marks that the passage has a counterpart: with every line drawn in full, none can be followed.
    Tick,
    /// A line across the gutter.
    Line,
    /// An area as high as the two passages, from the edge of one to the edge of the other. A passage out of view leaves a
    /// stub at the edge of its surface; with both out of view there is no ribbon.
    Ribbon,
}

/// How the connector of one passage is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConnectorStyle {
    /// Line colour.
    pub color: ColorRgba,
    /// Width of a line, and the smallest height of a ribbon, in logical pixels.
    pub width: f32,
    /// A dashed line or tick, for a counterpart that is still missing.
    pub dashed: bool,
    /// What is drawn.
    pub shape: ConnectorShape,
}

/// Length of a tick, as a share of the gutter.
const TICK: f32 = 0.3;

/// A line or a tick, from the start side at `x.0` to the end side at `x.1`. They stand the other way round from right to left.
fn stroke(start: Attachment, end: Option<Attachment>, style: ConnectorStyle, origin: f32, x: (f32, f32)) -> Option<VectorShape> {
    let from = start.y - origin;
    let path = if style.shape == ConnectorShape::Tick {
        if !start.visible {
            return None;
        }
        vec![VectorPathCmd::MoveTo(x.0, from), VectorPathCmd::LineTo(x.0 + (x.1 - x.0) * TICK, from)]
    } else {
        let to = end?.y - origin;
        let middle = f32::midpoint(x.0, x.1);
        vec![VectorPathCmd::MoveTo(x.0, from), VectorPathCmd::CubicTo(middle, from, middle, to, x.1, to)]
    };
    let shape = VectorShape::stroked(path, Paint::Color(style.color), style.width).with_stroke_cap(StrokeCap::Butt);
    Some(if style.dashed { shape.with_stroke_dash(StrokeDash::new([(5.0, 5.0)], 0.0)) } else { shape })
}

/// Draws the connectors of `keys` between the two surfaces of `links`. Put it between them; it
/// takes its size from `nv_style` or from the row or grid it stands in, never from the lines it
/// draws, and is decoration only (hidden from assistive technology): the
/// link itself has to be told by the passages, for example by which one is selected.
#[component]
pub fn PassageGutter(
    links: PassageLinks,
    keys: Prop<Vec<Rc<str>>>,
    style_of: Rc<dyn Fn(&str) -> ConnectorStyle>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let node = use_node_ref();
    let rect = use_node_rect(node);
    let drawn = move || {
        let rect = rect.get()?;
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let (near, far) = if links.runs_rightwards() { (0.0, rect.width) } else { (rect.width, 0.0) };
        // A ribbon reaches past the gutter, over the padding of both surfaces.
        let (mut left, mut right) = (0.0f32, rect.width);
        let mut shapes = Vec::new();
        // Ribbons below, lines on top, so that ticks never cut through them.
        for shape in [ConnectorShape::Ribbon, ConnectorShape::Tick, ConnectorShape::Line] {
            for key in keys.get() {
                let style = style_of(&key);
                if style.shape != shape {
                    continue;
                }
                if shape == ConnectorShape::Ribbon {
                    let sides = (links.ribbon_end(LinkSide::Start, &key), links.ribbon_end(LinkSide::End, &key));
                    let (Some(start), Some(end)) = sides else { continue };
                    let (start, end) = (start.seen_from(rect), end.seen_from(rect));
                    let Some(path) = ribbon_path(start, end, style.width) else { continue };
                    for end in [start, end] {
                        left = left.min(end.area.x);
                        right = right.max(end.area.x + end.area.width);
                    }
                    shapes.push(VectorShape::filled(path, Paint::Color(style.color)));
                } else if let Some(start) = links.attachment(LinkSide::Start, &key) {
                    shapes.extend(stroke(start, links.attachment(LinkSide::End, &key), style, rect.y, (near, far)));
                }
            }
        }
        Some((left, right - left, SvgPicture::new((left, 0.0, right - left, rect.height), shapes)))
    };
    let picture = Memo::new(drawn);
    let nv_style = nv_style.into_copy();
    let lines = Node::new()
        .with(table_value::<SvgValue, _>(move || SvgValue { picture: picture.with(|p| p.as_ref().map(|(.., picture)| picture.clone())), tint: None, mirror_directional: false }))
        .style(move || {
            let (left, width) = picture.with(|p| p.as_ref().map_or((0.0, 0.0), |(left, width, _)| (*left, *width)));
            TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(left).width_px(width).height_pct(100.0).pointer_events_none()
        });
    // The picture is as large as the measured frame. Drawn by the frame itself it would be measured
    // in turn, and grow with every pass where nothing else gives the frame a size.
    Node::new()
        .node_ref(node)
        .test_id(test_id)
        .aria(AriaProps::new().hidden(true))
        .style(move || TypedStyle::new().position_relative().merge_opt(nv_style.get().as_ref()))
        .child(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLE: ConnectorStyle = ConnectorStyle { color: ColorRgba::rgb(1, 2, 3), width: 2.0, dashed: false, shape: ConnectorShape::Line };
    const ACROSS: (f32, f32) = (0.0, 46.0);

    fn at(y: f32, visible: bool) -> Attachment {
        Attachment { y, visible }
    }

    #[test]
    fn a_line_runs_from_edge_to_edge_in_both_reading_directions() {
        for (x, middle) in [(ACROSS, 23.0), ((46.0, 0.0), 23.0)] {
            let shape = stroke(at(150.0, true), Some(at(320.0, true)), STYLE, 100.0, x).expect("a line");
            assert_eq!(&shape.path[..], [VectorPathCmd::MoveTo(x.0, 50.0), VectorPathCmd::CubicTo(middle, 50.0, middle, 220.0, x.1, 220.0)]);
            assert!(shape.stroke_dash.is_none());
        }
        let dashed = ConnectorStyle { dashed: true, ..STYLE };
        assert!(stroke(at(150.0, true), Some(at(320.0, true)), dashed, 100.0, ACROSS).expect("a line").stroke_dash.is_some());
    }

    #[test]
    fn a_line_stays_while_one_end_is_out_of_view_and_needs_both_ends() {
        assert!(stroke(at(100.0, false), Some(at(320.0, true)), STYLE, 100.0, ACROSS).is_some());
        assert!(stroke(at(150.0, true), None, STYLE, 100.0, ACROSS).is_none());
    }

    #[test]
    fn a_tick_shows_only_beside_a_passage_in_view() {
        let tick = ConnectorStyle { shape: ConnectorShape::Tick, ..STYLE };
        assert!(stroke(at(150.0, true), None, tick, 100.0, ACROSS).is_some());
        assert!(stroke(at(100.0, false), None, tick, 100.0, ACROSS).is_none());
    }
}
