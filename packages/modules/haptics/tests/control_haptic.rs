//! `opt_press_haptic_modifier`: the optional, reactive `haptic` prop of controls. A static `None`
//! mounts nothing, a reactive prop writes or clears its lane, and a caller modifier applied after
//! it on the same node always has the last word on `nv.haptic`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_haptics::{
    node_haptic_for, node_haptic_packed, opt_press_haptic_modifier, Haptic, HapticTrigger,
    ImpactStyle, PressHaptic,
};
use nativeview_reactive::LocalSignal;
use nativeview_view::{table_effect, Node, Prop, ReactiveSurface};

type StyleSignal = Rc<Cell<Option<LocalSignal<Option<PressHaptic>>>>>;

fn first_child(surface: &ReactiveSurface) -> NodeId {
    surface.store().children(NodeId::ROOT)[0]
}

#[test]
fn static_none_mounts_nothing_and_static_some_writes_its_default_lane() {
    assert!(opt_press_haptic_modifier(Prop::Static(None::<PressHaptic>)).is_none());

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let m = opt_press_haptic_modifier(Prop::Static(Some(PressHaptic::LongPress)))
            .expect("static Some mounts a modifier");
        Node::new().with(m)
    });
    let _ = surface.reconcile(FrameId(1));
    let node = first_child(&surface);
    assert_eq!(
        node_haptic_for(surface.store(), node, HapticTrigger::LongPress),
        Some(PressHaptic::LongPress)
    );
    assert_eq!(node_haptic_for(surface.store(), node, HapticTrigger::PressActivate), None);
}

#[test]
fn reactive_style_moves_lanes_and_detaches_the_row_while_none() {
    let sig_out: StyleSignal = Rc::new(Cell::new(None));
    let capture = Rc::clone(&sig_out);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let style = LocalSignal::new(Some(PressHaptic::Impact(ImpactStyle::Light)));
        capture.set(Some(style));
        let m = opt_press_haptic_modifier(move || style.get()).expect("reactive prop mounts");
        Node::new().with(m)
    });
    let _ = surface.reconcile(FrameId(1));
    let node = first_child(&surface);
    let style = sig_out.get().expect("signal captured");
    assert_eq!(
        node_haptic_for(surface.store(), node, HapticTrigger::PressActivate),
        Some(PressHaptic::Impact(ImpactStyle::Light))
    );

    // `None` clears the lane; with no other lane set the row is detached.
    surface.runtime().run(|| style.set(None));
    let _ = surface.reconcile(FrameId(2));
    assert!(!surface.store().has::<Haptic>(node));
    assert_eq!(node_haptic_packed(surface.store(), node), 0);

    // A style with another default trigger writes that lane only.
    surface.runtime().run(|| style.set(Some(PressHaptic::LongPress)));
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(
        node_haptic_for(surface.store(), node, HapticTrigger::LongPress),
        Some(PressHaptic::LongPress)
    );
    assert_eq!(node_haptic_for(surface.store(), node, HapticTrigger::PressActivate), None);

    // Moving back clears the long-press lane it wrote before.
    surface.runtime().run(|| style.set(Some(PressHaptic::Selection)));
    let _ = surface.reconcile(FrameId(4));
    assert_eq!(
        node_haptic_for(surface.store(), node, HapticTrigger::PressActivate),
        Some(PressHaptic::Selection)
    );
    assert_eq!(node_haptic_for(surface.store(), node, HapticTrigger::LongPress), None);
}

/// A control's built-in toggle haptic follows its `checked` state; the app mutes haptics with its
/// own `with:` effect on the same row. Both effects re-run on every toggle; the caller's, created
/// later at the same depth, must win every time.
#[test]
fn a_caller_modifier_after_it_overrides_the_built_in_haptic_on_every_change() {
    let sig_out: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let capture = Rc::clone(&sig_out);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let checked = LocalSignal::new(false);
        capture.set(Some(checked));
        let built_in = opt_press_haptic_modifier(move || {
            Some(if checked.get() {
                PressHaptic::ToggleOff
            } else {
                PressHaptic::ToggleOn
            })
        })
        .expect("reactive prop mounts");
        let muted_by_caller = table_effect(
            move || checked.get(),
            |tx, node, _: &bool| {
                if tx.store().has::<Haptic>(node) {
                    tx.detach::<Haptic>(node);
                }
            },
        );
        Node::new().with(built_in).with(muted_by_caller)
    });
    let _ = surface.reconcile(FrameId(1));
    let node = first_child(&surface);
    let checked = sig_out.get().expect("signal captured");
    assert!(!surface.store().has::<Haptic>(node), "the caller mutes the first frame");

    for (frame, value) in [(2, true), (3, false), (4, true)] {
        surface.runtime().run(|| checked.set(value));
        let _ = surface.reconcile(FrameId(frame));
        assert!(
            !surface.store().has::<Haptic>(node),
            "the caller stays muted after toggling to {value}"
        );
    }
}
