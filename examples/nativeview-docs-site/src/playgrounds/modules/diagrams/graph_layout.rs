//! `module-graph-layout`: which services call each other.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_canvas::{CanvasPaintSize, CanvasPainter, DirectCanvasRegistry, write_canvas};
use nativeview_graph_layout::{Adjacency, EdgeKind, FocusLayout, FocusParams, Graph, NodeIndex, focus};
use nativeview_reactive::{LocalSignal, Memo, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::modifier::table_effect;
use nativeview_view::{AnyView, View, component, view};

const SERVICES: [&str; 10] = [
    "Website", "App", "Gateway", "Accounts", "Orders", "Catalog", "Payments", "Shipping", "Email", "Search",
];
/// Who calls whom, as positions in `SERVICES`.
const CALLS: [(usize, usize); 10] =
    [(0, 2), (1, 2), (2, 3), (2, 4), (2, 5), (3, 8), (4, 6), (4, 7), (4, 8), (5, 9)];

const MAP: (f32, f32) = (300.0, 200.0);
const SERVICE: (f32, f32) = (84.0, 32.0);

/// The chosen service in the middle, its callers on the left, and what it calls on the right.
fn neighbors(service: usize) -> FocusLayout {
    let mut graph = Graph::new();
    let nodes: Vec<NodeIndex> = SERVICES.iter().map(|_| graph.add_node(None)).collect();
    for (from, to) in CALLS {
        graph.add_edge(nodes[from], nodes[to], EdgeKind::DEFAULT);
    }
    let params = FocusParams {
        node_radius: SERVICE.1 / 2.0,
        layer_gap: 108.0,
        node_gap: 56.0,
        ..FocusParams::default()
    };
    let mut layout = focus(&Adjacency::new(&graph), nodes[service], &params, |_, _| true);
    // The layout starts anywhere: move its middle to the middle of the map.
    let middle = |of: fn(&nativeview_graph_layout::Pt) -> f32| {
        let (low, high) = layout.pos.iter().map(of).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
        (low + high) / 2.0
    };
    let (x, y) = (MAP.0 / 2.0 - middle(|p| p.x), MAP.1 / 2.0 - middle(|p| p.y));
    let points = layout.edges.iter_mut().flat_map(|edge| &mut edge.points);
    for point in layout.pos.iter_mut().chain(points) {
        point.x += x;
        point.y += y;
    }
    layout
}

#[component]
pub fn ServiceMap() -> impl View {
    let chosen = LocalSignal::new(2usize);
    let layout = Memo::new(move || neighbors(chosen.get()));
    let direct = try_use_context::<DirectCanvasRegistry>();

    let lines = table_effect(
        move || (layout.get(), use_theme().border.strong),
        move |tx, node, (layout, color)| {
            let (edges, color) = (layout.edges.clone(), *color);
            write_canvas(tx, node, direct.as_ref(), CanvasPaintSize::new(MAP.0, MAP.1), move |p, _| {
                for edge in &edges {
                    let line: Vec<(f32, f32)> = edge.points.iter().map(|point| (point.x, point.y)).collect();
                    p.stroke_polyline(&line, 1.5, color);
                }
            });
        },
    );

    let services: Vec<AnyView> = SERVICES
        .iter()
        .enumerate()
        .map(|(index, &name)| {
            let place = move || {
                let layout = layout.get();
                let at = layout.nodes.iter().position(|node| node.index() == index);
                match at.map(|i| layout.pos[i]) {
                    Some(center) => TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(center.x - SERVICE.0 / 2.0)
                        .inset_top_px(center.y - SERVICE.1 / 2.0)
                        .width_px(SERVICE.0)
                        .height_px(SERVICE.1)
                        .padding_xy(0.0, 0.0),
                    None => TypedStyle::new().display(Display::None),
                }
            };
            AnyView::new(view! {
                Button(
                    label: name,
                    test_id: format!("service-{}", name.to_lowercase()),
                    size: ButtonSize::Sm,
                    variant: move || if chosen.get() == index { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| chosen.set(index),
                    nv_style: place,
                )
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::new().position_relative().width_px(MAP.0).height_px(MAP.1)) {
            Node(
                test_id: "service-lines",
                with: lines,
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(0.0)
                    .inset_top_px(0.0)
                    .width_px(MAP.0)
                    .height_px(MAP.1),
            ) {}
            {services}
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("graph_layout.rs"), "demo")
}

#[component]
pub fn ModuleGraphLayoutDemo() -> impl View {
    DemoPanel::new("pg-mod-graph-layout-root").demo(ServiceMap::new()).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callers_are_left_callees_right_and_nothing_overlaps_or_leaves_the_map() {
        for service in 0..SERVICES.len() {
            let layout = neighbors(service);
            let at = |index: usize| {
                let i = layout.nodes.iter().position(|node| node.index() == index).expect("a neighbor");
                layout.pos[i]
            };
            for (from, to) in CALLS {
                if from == service || to == service {
                    assert!(at(from).x + SERVICE.0 < at(to).x, "{} calls {}", SERVICES[from], SERVICES[to]);
                }
            }
            for (i, a) in layout.pos.iter().enumerate() {
                assert!(a.x >= SERVICE.0 / 2.0 && a.x <= MAP.0 - SERVICE.0 / 2.0, "{}: {a:?}", SERVICES[service]);
                assert!(a.y >= SERVICE.1 / 2.0 && a.y <= MAP.1 - SERVICE.1 / 2.0, "{}: {a:?}", SERVICES[service]);
                for b in &layout.pos[i + 1..] {
                    assert!((a.x - b.x).abs() >= SERVICE.0 || (a.y - b.y).abs() >= SERVICE.1, "{a:?} {b:?}");
                }
            }
        }
    }
}
