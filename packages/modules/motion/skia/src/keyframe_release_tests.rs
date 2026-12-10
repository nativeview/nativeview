//! Releasing a node's only `Animations` content through an in-place resource redefinition (no
//! `nv.motion` row change, no relayout) must restore its authored pose in the compositor scene.

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion::{
    AnimationFillMode, AnimationPlayState, AnimationSpec, Animations, KeyframeStep, Motion,
};
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::{Layout, Visual};

use crate::tests::build_redefine_resource_frame;
use crate::MotionDriver;

const CLEAR: ColorRgba = ColorRgba::rgb(0, 0, 0);

fn card(store: &mut NodeStore, animations: Option<&Animations>) -> (NodeId, ChangeSet) {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Layout>(node).width(Length::points(80.0)).height(Length::points(40.0));
    tx.edit::<Visual>(node).background(Rgba::rgb(240, 200, 40));
    if let Some(a) = animations {
        tx.edit::<Motion>(node).animations_ephemeral(a);
    }
    tx.commit_into(&mut changes);
    (node, changes)
}

fn skia(store: &NodeStore, changes: &ChangeSet) -> SkiaBackend {
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 120.0, height: 60.0, scale_factor: 1.0 });
    skia.commit(store, changes).expect("commit");
    skia
}

fn pixels(skia: &SkiaBackend) -> Vec<u32> {
    let mut buf = PixelBuffer::new(120, 60);
    skia.rasterize(&mut buf, CLEAR);
    buf.pixels().to_vec()
}

#[test]
fn releasing_the_only_animation_resource_restores_the_authored_pose() {
    let faded = Animations::new([AnimationSpec::new(
        "fade",
        400,
        [KeyframeStep::at(0.0).opacity(0.2), KeyframeStep::at(1.0).opacity(0.2)],
    )
    .fill_mode(AnimationFillMode::Both)
    .play_state(AnimationPlayState::Paused)]);
    let mut store = NodeStore::new();
    let (node, changes) = card(&mut store, Some(&faded));
    let mut backend = skia(&store, &changes);
    let held = pixels(&backend);

    let mut plain_store = NodeStore::new();
    let (_, plain_changes) = card(&mut plain_store, None);
    let authored = pixels(&skia(&plain_store, &plain_changes));
    assert_ne!(held, authored, "the paused keyframe pose must be visible first");

    let rid = store.row::<Motion>(node).animations();
    let frame = build_redefine_resource_frame(rid, &Animations::new([]));
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        WireDecoder::default().apply(&mut tx, &frame).expect("redefine");
        tx.commit_into(&mut changes);
    }
    assert!(changes.created.is_empty() && changes.touched.is_empty());
    assert!(changes.table(Motion::slot()).is_none(), "no nv.motion row change");
    backend.commit(&store, &changes).expect("release commit");

    assert_eq!(pixels(&backend), authored, "the released pose must leave the compositor scene");
    assert!(!backend.needs_next_frame());
}
