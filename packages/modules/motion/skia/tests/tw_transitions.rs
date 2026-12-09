//! End-to-end Skia `MotionDriver` integration test for `tw!` transitions.

use nativeview_abi::{EventBatchBuf, InteractionEvent, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_motion_skia::MotionDriver;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, ThemeValues};
use nativeview_tables::tables::{register_core_tables, Interaction};

#[test]
fn tw_hover_transition_drives_skia_motion_driver() {
    register_core_tables();
    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });

    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let style = tw!("w-[120px] h-[44px] bg-[#0f172a] hover:bg-[#3b82f6] transition-colors duration-200 ease-linear")
        .resolve(&theme, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.set_children(NodeId::ROOT, &[btn]);
        style.apply_to_tx(&mut tx, btn);
        tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
        tx.commit_into(&mut changes);
        btn
    };

    skia.commit(&store, &changes).expect("commit");
    assert!(
        skia.resolve_mouse(&store, InteractionEvent::PointerMove, 40.0, 20.0, &mut EventBatchBuf::new())
            .changed
    );
    assert!(skia.needs_next_frame(), "tw! transition-colors must trigger Skia MotionDriver");
    assert!(skia.advance_animations(&store, 0.1));
    let mid = skia.animated_style(&store, btn).expect("live");
    assert!(
        mid.background.b > 42 && mid.background.b < 246,
        "expected mid-flight blue channel between 42 and 246, got {}",
        mid.background.b
    );
}
