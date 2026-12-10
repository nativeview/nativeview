//! `NodeMotionExt` modifiers: static and reactive `nv.motion` field writes from `view!`, field
//! independence, and cleanup.

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_motion::{
    AnimationPlayState, AnimationSpec, Animations, Motion, MotionPose, NodeMotionExt,
    ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource, SpringSpec, StartingPose, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_reactive::Signal;
use nativeview_store::NodeStore;
use nativeview_view::{view, Node, ReactiveSurface};

fn motion_row(store: &NodeStore, node: NodeId) -> (Option<Transitions>, Option<Animations>, Option<MotionPose>, bool) {
    let row = store.try_row::<Motion>(node).expect("nv.motion attached");
    let transitions = store
        .resource::<Transitions>(row.transitions())
        .map(|v| Transitions::new(v.iter().collect::<Vec<_>>()));
    let animations = store
        .resource::<Animations>(row.animations())
        .map(|v| Animations::new(v.iter().map(|s| s.to_spec()).collect::<Vec<_>>()));
    let pose = store.resource::<StartingPose>(row.starting_pose()).map(|v| v.pose());
    (transitions, animations, pose, !row.scroll_animations().is_none())
}

#[test]
fn view_macro_named_args_write_every_motion_field() {
    let store = ReactiveSurface::render_to_store(|| {
        view! {
            Node(
                spring_transition: SpringSpec::snappy(),
                animate: [AnimationSpec::spin(), AnimationSpec::pulse()],
                starting_pose: MotionPose::new().opacity(0.0),
                scroll_animation: ScrollAnimationSpec::from_to(ScrollDrivenProperty::Opacity, ScrollTimelineSource::nearest_scroll(false), 0.0, 1.0),
            ) {}
        }
    });
    let node = store.children(NodeId::ROOT)[0];
    let (t, a, p, scroll) = motion_row(&store, node);
    assert_eq!(t, Some(Transitions::new([TransitionSpec::spring(TransitionProperty::All, SpringSpec::snappy())])));
    assert_eq!(a, Some(Animations::new([AnimationSpec::spin(), AnimationSpec::pulse()])));
    assert_eq!(p, Some(MotionPose::new().opacity(0.0)));
    assert!(scroll);
}

#[test]
fn reactive_animation_updates_in_place_and_keeps_other_fields() {
    let playing = std::rc::Rc::new(std::cell::Cell::new(None::<Signal<bool>>));
    let capture = std::rc::Rc::clone(&playing);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let on = Signal::new(true);
        capture.set(Some(on));
        let spin = move || {
            let state = if on.get() { AnimationPlayState::Running } else { AnimationPlayState::Paused };
            Animations::from(AnimationSpec::spin().play_state(state))
        };
        Node::new().transition(TransitionSpec::all(120)).animate(spin)
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let first = motion_row(surface.store(), node).1.expect("animations");
    assert_eq!(first.0[0].play_state, AnimationPlayState::Running);

    surface.in_root_scope(|| playing.get().expect("signal").set(false));
    let _ = surface.reconcile(FrameId(2));
    let (t, a, _, _) = motion_row(surface.store(), node);
    assert_eq!(a.expect("animations").0[0].play_state, AnimationPlayState::Paused);
    assert_eq!(t, Some(Transitions::new([TransitionSpec::all(120)])), "transitions untouched");
}

#[nativeview_view::component]
fn Tabs(group: &'static str) -> Node {
    nativeview_motion::projection::LayoutGroup::provide(group);
    Node::new().layout().layout_id("pill").layout_spring(SpringSpec::bouncy())
}

#[nativeview_view::component]
fn Hero() -> Node {
    let clip = nativeview_motion::SharedElementConfig::new().content(nativeview_motion::SharedContentMode::ClipMorph);
    Node::new().layout_id_with("hero", clip)
}

#[nativeview_view::component]
fn Avatar() -> Node {
    Node::new().layout_preserve_aspect()
}

#[test]
fn layout_modifiers_compose_one_projection_and_layout_groups_namespace_ids() {
    use nativeview_motion::projection::read_layout_projection;
    use nativeview_motion::{Key64, LayoutAnimMode, SharedContentMode};

    let store = ReactiveSurface::render_to_store(|| {
        view! { Node() { Tabs(group: "tabs-a") Tabs(group: "tabs-b") Hero() Avatar() } }
    });
    let outer = store.children(NodeId::ROOT)[0];
    let kids = store.children(outer).to_vec();
    let spec = |i: usize| read_layout_projection(&store, kids[i]).expect("projection");
    let (a, b) = (spec(0), spec(1));
    assert_eq!(a.mode, LayoutAnimMode::Bounds);
    assert_eq!(a.spring, Some(SpringSpec::bouncy()), "mode, id, and spring parts combine");
    assert_eq!(a.layout_id, Key64::of("tabs-a").combine(Key64::of("pill")));
    assert_eq!(b.layout_id, Key64::of("tabs-b").combine(Key64::of("pill")));
    assert_ne!(a.layout_id, b.layout_id, "groups isolate identical local ids");
    assert_eq!(spec(2).layout_id, Key64::of("hero"), "no group: the plain id");
    assert_eq!(spec(2).shared.content, SharedContentMode::ClipMorph);
    assert_eq!(spec(3).mode, LayoutAnimMode::PreserveAspect);
}
