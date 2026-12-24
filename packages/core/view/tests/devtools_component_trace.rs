#![cfg(feature = "devtools")]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::Signal;
use nativeview_tables::tables::TextContent;
use nativeview_view::{component, Node, ReactiveSurface, Show, Text, TextProp, View};

#[component]
fn InnerBadge(label: TextProp) -> impl View {
    Node::new().children(Text(label))
}

#[component]
fn OuterCard(show_badge: Signal<bool>) -> impl View {
    Node::new().children(Show::new(
        move || show_badge.get(),
        || InnerBadge::new("Live"),
    ))
}

#[test]
fn component_trace_tracks_nested_stacks_and_unmounts() {
    let flag_slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let slot = std::rc::Rc::clone(&flag_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        slot.set(Some(show));
        OuterCard::new(show)
    });

    surface.reconcile(FrameId(1));

    let text_node = surface
        .store()
        .live_nodes()
        .find(|&id| {
            surface
                .store()
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == "Live")
        })
        .expect("mounted badge text node");

    let trace = surface.component_trace().expect("trace active");
    assert_eq!(trace.owner_name(text_node), Some("InnerBadge"));
    assert_eq!(trace.component_stack(text_node), vec!["OuterCard", "InnerBadge"]);
    assert_eq!(trace.live_frames().len(), 2);

    // Hide InnerBadge via reactive signal and verify scope disposal + node eviction.
    surface.run_in_runtime(|| flag_slot.get().unwrap().set(false));
    surface.reconcile(FrameId(2));

    let trace = surface.component_trace().expect("trace active");
    assert_eq!(trace.owner_of(text_node), None);
    let live_names: Vec<&'static str> = trace.live_frames().iter().map(|f| f.name).collect();
    assert_eq!(live_names, vec!["OuterCard"]);
}
