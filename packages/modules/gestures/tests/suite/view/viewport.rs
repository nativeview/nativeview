//! Custom recognizers see the surface's viewport in both placements: the scene's in Stage 2, the
//! size the host reported to the surface's root trait store in Stage 3. An `EdgeSwipeRecognizer`
//! on the right edge needs the width.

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
