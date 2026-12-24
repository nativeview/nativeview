//! A developer tool in another library asks the app where its nodes come from.

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_app::{ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_engine::devtools::{ask_origins, ask_reactivity_graph, NodeOrigin};
use nativeview_engine::NvApp;
use nativeview_reactive::Signal;
use nativeview_view::{component, Node, ReactiveSurface, Text, View};

#[component]
fn Greeting(name: String) -> impl View {
    let count = Signal::new(0u32);
    Node::new().child(Text(move || format!("{name} {}", count.get())))
}

struct Spec;

impl ReactiveAppSpec for Spec {
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface {
        ReactiveSurface::new(surface_id, || Greeting::new("Ada".to_owned()))
    }
}

#[test]
fn an_app_answers_for_its_own_nodes() {
    let mut app = ReactiveSurfaceApp::<Spec>::create(SurfaceId::ROOT);
    app.render(FrameId(1));
    let nodes: Vec<NodeId> = app.surface().store().live_nodes().collect();
    assert!(nodes.len() > 2);
    for fields in [false, true] {
        let origins = ask_origins(&nodes, fields, |query| app.inspect(query));
        assert_eq!(origins, app.surface().origins_of(&nodes, fields));
        for (node, origin) in nodes.iter().zip(&origins) {
            assert_eq!(*origin, app.surface().origin_of(*node, fields));
            assert_eq!(origin.component().is_some(), *node != NodeId::ROOT);
        }
    }
    let gone = NodeId::from_raw_or_null(0x00ff_fff0);
    assert_eq!(ask_origins(&[gone], true, |query| app.inspect(query)), [NodeOrigin::default()]);

    let graph = ask_reactivity_graph(|query| app.inspect(query));
    assert_eq!(graph, app.surface().reactivity_graph_wire());
    assert!(!graph.signals.is_empty());
}
