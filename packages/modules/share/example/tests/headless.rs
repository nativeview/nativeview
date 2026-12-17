//! Headless showcase verification exercising `ShareShowcaseApp` against `MemoryShare`.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId, SurfaceToken};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::{RuntimeApp as _, StoreBackend, Viewport};
use nativeview_share::{box_share_host_ops, MemoryShare, ShareOutcome, ShareResult};
use nativeview_share_showcase::create_share_surface;
use nativeview_share_showcase::desktop::pump_direct_state;
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::{subtree_text, TextScope};

#[test]
fn headless_share_showcase_exercises_completed_validation_and_dismissed() {
    let mem = Arc::new(MemoryShare::new());
    let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(box_share_host_ops(Arc::clone(&mem)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

    let mut app = ReactiveRuntimeApp::new(create_share_surface());
    app.bind_direct_host(Some(direct.direct_env()));

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 760.0,
            height: 540.0,
            scale_factor: 1.0,
        },
    );
    app.surface_mut().commit_to(FrameId(1), &mut backend).expect("frame 1");

    let cap_id = app
        .surface()
        .store()
        .get_by_test_id("badge-can-share")
        .expect("can-share badge");
    assert_eq!(subtree_text(app.surface().store(), cap_id, TextScope::All), "Can Share: Yes");

    press_test_id(app.surface_mut(), "action-share").expect("press action-share");
    pump_direct_state(&mut app, &direct);
    app.surface_mut().commit_to(FrameId(2), &mut backend).expect("frame 2");
    let readout_id = app
        .surface()
        .store()
        .get_by_test_id("share-outcome-readout")
        .expect("outcome readout");
    assert_eq!(
        subtree_text(app.surface().store(), readout_id, TextScope::All),
        "Outcome: Completed (activity: memory.share)"
    );

    press_test_id(app.surface_mut(), "preset-invalid-url").expect("select invalid preset");
    press_test_id(app.surface_mut(), "action-share").expect("press share on invalid preset");
    pump_direct_state(&mut app, &direct);
    app.surface_mut().commit_to(FrameId(3), &mut backend).expect("frame 3");
    assert_eq!(
        subtree_text(app.surface().store(), readout_id, TextScope::All),
        "Outcome: ValidationError"
    );

    mem.set_next_result(Ok(ShareResult {
        outcome: ShareOutcome::Dismissed,
        activity_type: None,
    }));
    press_test_id(app.surface_mut(), "preset-text-only").expect("select text preset");
    press_test_id(app.surface_mut(), "action-share").expect("press share on text preset");
    pump_direct_state(&mut app, &direct);
    app.surface_mut().commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert_eq!(
        subtree_text(app.surface().store(), readout_id, TextScope::All),
        "Outcome: Dismissed"
    );
}
