//! The space between two surfaces, with a line from every passage to its counterpart.

use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_svg::{Paint, StrokeCap, StrokeDash, SvgPicture, SvgValue, VectorPathCmd, VectorShape};
use nativeview_view::{component, table_value, AriaProps, use_node_rect, use_node_ref, Node, OptProp, OptTextProp, Prop, View};

use crate::components::passage_links::{Attachment, LinkSide, PassageLinks};

/// How the connector of one passage is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConnectorStyle {
    /// Line colour.
    pub color: ColorRgba,
    /// Line width in logical pixels.
    pub width: f32,
    /// A dashed line, for a counterpart that is still missing.
    pub dashed: bool,
    /// Drawn all the way across. Otherwise a short tick marks that the passage has a counterpart:
    /// with every line drawn in full, none can be followed.
    pub across: bool,
}

/// Length of a tick, as a share of the gutter.
const TICK: f32 = 0.3;

fn connector(start: Attachment, end: Option<Attachment>, style: ConnectorStyle, origin: f32, width: f32) -> Option<VectorShape> {
    let from = start.y - origin;
    let path = if style.across {
        let to = end?.y - origin;
        let middle = width / 2.0;
        vec![VectorPathCmd::MoveTo(0.0, from), VectorPathCmd::CubicTo(middle, from, middle, to, width, to)]
    } else {
        if !start.visible {
            return None;
        }
        vec![VectorPathCmd::MoveTo(0.0, from), VectorPathCmd::LineTo(width * TICK, from)]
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
    let picture = move || {
        let rect = rect.get()?;
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let mut shapes = Vec::new();
        // Lines across come last, so that ticks never cut through them.
        for across in [false, true] {
            for key in keys.get() {
                let style = style_of(&key);
                if style.across != across {
                    continue;
                }
                if let Some(start) = links.attachment(LinkSide::Start, &key) {
                    shapes.extend(connector(start, links.attachment(LinkSide::End, &key), style, rect.y, rect.width));
                }
            }
        }
        Some(SvgPicture::new((0.0, 0.0, rect.width, rect.height), shapes))
    };
    let nv_style = nv_style.into_copy();
    let lines = Node::new()
        .with(table_value::<SvgValue, _>(move || SvgValue { picture: picture(), tint: None, mirror_directional: false }))
        .style(TypedStyle::new().position_absolute().inset_top_px(0.0).inset_left_px(0.0).width_pct(100.0).height_pct(100.0));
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

    const STYLE: ConnectorStyle = ConnectorStyle { color: ColorRgba::rgb(1, 2, 3), width: 2.0, dashed: false, across: true };

    fn at(y: f32, visible: bool) -> Attachment {
        Attachment { y, visible }
    }

    #[test]
    fn a_line_runs_from_edge_to_edge() {
        let shape = connector(at(150.0, true), Some(at(320.0, true)), STYLE, 100.0, 46.0).expect("a line");
        assert_eq!(&shape.path[..], [VectorPathCmd::MoveTo(0.0, 50.0), VectorPathCmd::CubicTo(23.0, 50.0, 23.0, 220.0, 46.0, 220.0)]);
        assert!(shape.stroke_dash.is_none());
        assert!(connector(at(150.0, true), Some(at(320.0, true)), ConnectorStyle { dashed: true, ..STYLE }, 100.0, 46.0).expect("a line").stroke_dash.is_some());
    }

    #[test]
    fn a_line_stays_while_one_end_is_out_of_view_and_needs_both_ends() {
        assert!(connector(at(100.0, false), Some(at(320.0, true)), STYLE, 100.0, 46.0).is_some());
        assert!(connector(at(150.0, true), None, STYLE, 100.0, 46.0).is_none());
    }

    #[test]
    fn a_tick_shows_only_beside_a_passage_in_view() {
        let tick = ConnectorStyle { across: false, ..STYLE };
        assert!(connector(at(150.0, true), None, tick, 100.0, 46.0).is_some());
        assert!(connector(at(100.0, false), None, tick, 100.0, 46.0).is_none());
    }
}
