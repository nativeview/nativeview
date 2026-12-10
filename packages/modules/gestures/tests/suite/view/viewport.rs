//! Custom recognizers see the surface's viewport in both placements: the scene's in Stage 2, the
//! size the host reported to the surface's root trait store in Stage 3. An `EdgeSwipeRecognizer`
//! on the right edge needs the width.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_engine::Viewport;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_gestures::{EdgeSwipeRecognizer, ScreenEdge};
use nativeview_interop::traits::{ReactiveTraitStore, TraitStore, provide_root_trait_store};
use nativeview_reactive::current_scope_id;
use nativeview_view::Node;

use super::fixture::{BOTH, Down, Log, Stage, Up, ViewFx, id_slot, log, place, push, take};

/// Edge strips along the left and right edges of an 800 × 600 surface.
fn scene(stage: Stage, report_viewport: bool) -> (ViewFx, Log) {
    let log = log();
    let l = log.clone();
    let f = ViewFx::new(stage, move || {
        if report_viewport {
            let traits = ReactiveTraitStore::new_in_scope(TraitStore::new(), current_scope_id());
            let _ = traits.update_viewport(800.0, 600.0);
            provide_root_trait_store(traits);
        }
        let strip = |edge: ScreenEdge, x: f32, name: &'static str, l: Log| {
            Node::new().with(place(&id_slot(), x, 0.0, 40.0, 600.0)).gesture(
                Gesture::custom(EdgeSwipeRecognizer::KIND)
                    .config(|_| EdgeSwipeRecognizer::config(edge, 24.0, 0.0))
                    .on_end(move |e| push(&l, format!("{name} {:.0}", e.payload.f32(1)))),
            )
        };
        Node::new()
            .child(strip(ScreenEdge::LEFT, 0.0, "left", l.clone()))
            .child(strip(ScreenEdge::RIGHT, 760.0, "right", l))
    });
    (f, log)
}

fn swipe(f: &mut ViewFx, from: [f32; 2], dx: f32) {
    f.touch(Down, 1, 0, from[0], from[1]);
    let end = f.drag(1, 0, from, [from[0] + dx, from[1]], 6);
    f.touch(Up, 1, end + 16, from[0] + dx, from[1]);
}

#[test]
fn edge_swipes_recognize_on_both_edges_in_both_stages() {
    for stage in BOTH {
        let (mut f, log) = scene(stage, true);
        swipe(&mut f, [4.0, 300.0], 60.0);
        swipe(&mut f, [796.0, 300.0], -60.0);
        assert_eq!(take(&log), ["left 60", "right 60"], "{stage:?}");
    }
}

#[test]
fn stage3_without_a_reported_viewport_has_no_edge() {
    let (mut f, log) = scene(Stage::Three, false);
    swipe(&mut f, [4.0, 300.0], 60.0);
    assert!(take(&log).is_empty());
}

/// One right-edge recognizer across an 800 × 600 node; the surface reports `width × 600` (and
/// keeps its trait store in the returned cell).
fn right_edge(stage: Stage, width: f32) -> (ViewFx, Log, Rc<RefCell<Option<ReactiveTraitStore>>>) {
    let log = log();
    let cell = Rc::new(RefCell::new(None));
    let (l, c) = (log.clone(), Rc::clone(&cell));
    let mut f = ViewFx::new(stage, move || {
        let traits = ReactiveTraitStore::new_in_scope(TraitStore::new(), current_scope_id());
        let _ = traits.update_viewport(width, 600.0);
        provide_root_trait_store(traits.clone());
        *c.borrow_mut() = Some(traits);
        Node::new().child(Node::new().with(place(&id_slot(), 0.0, 0.0, 800.0, 600.0)).gesture(
            Gesture::custom(EdgeSwipeRecognizer::KIND)
                .config(|_| EdgeSwipeRecognizer::config(ScreenEdge::RIGHT, 24.0, 0.0))
                .on_end(move |e| push(&l, format!("right {:.0}", e.payload.f32(1)))),
        ))
    });
    resize(&mut f, &cell, width);
    (f, log, cell)
}

/// The host reports `width × 600`: to the scene (Stage 2) and the surface's trait store
/// (Stage 3), as `SurfaceRuntime::set_viewport` and its root `Layout` event do.
fn resize(f: &mut ViewFx, traits: &Rc<RefCell<Option<ReactiveTraitStore>>>, width: f32) {
    f.scene.set_viewport(Viewport { width, height: 600.0, scale_factor: 1.0 });
    let traits = traits.borrow().clone().expect("mounted");
    let _ = f.surface.run_in_runtime(|| traits.update_viewport(width, 600.0));
    f.reconcile();
}

#[test]
fn a_resize_moves_the_edge_in_both_stages() {
    for stage in BOTH {
        let (mut f, log, traits) = right_edge(stage, 800.0);
        swipe(&mut f, [396.0, 300.0], -60.0);
        swipe(&mut f, [796.0, 300.0], -60.0);
        assert_eq!(take(&log), ["right 60"], "{stage:?}: 800 wide");
        resize(&mut f, &traits, 400.0);
        swipe(&mut f, [796.0, 300.0], -60.0);
        swipe(&mut f, [396.0, 300.0], -60.0);
        assert_eq!(take(&log), ["right 60"], "{stage:?}: 400 wide");
    }
}

#[test]
fn each_stage3_surface_sees_its_own_viewport() {
    let (mut wide, wide_log, _) = right_edge(Stage::Three, 800.0);
    let (mut narrow, narrow_log, _) = right_edge(Stage::Three, 400.0);
    for f in [&mut wide, &mut narrow] {
        swipe(f, [396.0, 300.0], -60.0);
    }
    assert!(take(&wide_log).is_empty());
    assert_eq!(take(&narrow_log), ["right 60"]);
}
