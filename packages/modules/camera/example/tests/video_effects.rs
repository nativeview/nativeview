//! End-to-end tests for OS Video Effects & Reactions (`VideoEffectsCard`) in `nativeview-example-camera-demo`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_camera::{
    box_camera_backend_host_ops, CameraBackend, CameraPermissionState, CameraReactionKind,
    MemoryCameraBackend, NvModCameraHostOps,
};
use nativeview_engine::{NvApp, WakeBridge};
use nv_runtime::direct::{
    next_global_reload_gen, nv_runtime_direct_event_sink, DirectDrainScratch, DirectSurfaceBinding,
};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

use nativeview_camera_demo::{create_camera_demo_app, CameraDemoNvApp};

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct RegisteredCamera(nativeview_abi::OwnedHostOps<NvModCameraHostOps>);

impl RegisteredCamera {
    fn new(backend: Arc<MemoryCameraBackend>) -> Self {
        let ops = box_camera_backend_host_ops(backend as _);
        assert!(ops.register_global().is_ok());
        Self(ops)
    }
}

impl Drop for RegisteredCamera {
    fn drop(&mut self) {
        self.0.unregister_global();
    }
}

fn drain_and_render(
    app: &mut CameraDemoNvApp,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
    frame: &mut u64,
) {
    let _ = binding.queue().drain_with(
        scratch,
        app,
        |a, req_id, status, payload| a.dispatch_direct_completion(req_id, status, payload),
        |a, svc_id, ev_id, flags, payload| a.dispatch_direct_event(svc_id, ev_id, flags, payload),
    );
    *frame += 1;
    let _ = app.render(FrameId(*frame));
}

fn press_button(
    app: &mut CameraDemoNvApp,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
    frame: &mut u64,
    test_id: &str,
) {
    let node_id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("expected node with test_id");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, node_id, TimestampUs(*frame * 16_000), 4.0, 4.0);
    assert!(
        app.dispatch_events(batch.as_validated()),
        "expected press on '{test_id}' to be handled"
    );
    drain_and_render(app, binding, scratch, frame);
}

fn text_of(app: &CameraDemoNvApp, test_id: &str) -> String {
    let store = app.surface().store();
    let node = store.get_by_test_id(test_id).expect("expected test_id");
    let mut out = String::new();
    let mut stack = vec![node];
    while let Some(cur) = stack.pop() {
        if let Some(row) = store.try_row::<TextContent>(cur) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(row.text());
        }
        for &child in store.children(cur).iter().rev() {
            stack.push(child);
        }
    }
    out
}

#[test]
fn video_effects_card_controls_toggles_intensities_presets_reactions_and_system_ui() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sink = nv_runtime_direct_event_sink();
    let backend = Arc::new(MemoryCameraBackend::new());
    backend.set_event_sink(Some(sink));
    backend.set_permission(CameraPermissionState::Granted, CameraPermissionState::Granted);
    let _ops = RegisteredCamera::new(Arc::clone(&backend));

    let surface_token = SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen());
    let (binding, _) = DirectSurfaceBinding::new(surface_token, Arc::new(WakeBridge::new()));
    let mut scratch = DirectDrainScratch::default();
    let mut frame = 1u64;

    let mut app = create_camera_demo_app(SurfaceId::ROOT);
    app.bind_direct_host(Some(binding.env()));
    let _ = app.render(FrameId(frame));

    // Center Stage, Portrait, Studio Light, and Background start OFF cleanly.
    assert_eq!(text_of(&app, "cam-btn-effect-center-stage"), "Center Stage: Off");
    assert_eq!(text_of(&app, "cam-btn-effect-portrait"), "Portrait: Off");
    assert_eq!(text_of(&app, "cam-btn-effect-studio-light"), "Studio Light: Off");
    assert_eq!(text_of(&app, "cam-btn-effect-bg-replace"), "Background: Off");
    assert_eq!(text_of(&app, "cam-btn-effect-reactions"), "Reactions: On");
    assert_eq!(text_of(&app, "cam-btn-effect-gestures"), "Gestures: Off");

    // Start live session so active flags and reaction triggers come online.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-start");

    // Toggle Center Stage, Portrait, Studio Light, Background, and Gestures ON.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-effect-center-stage");
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-effect-portrait");
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-effect-studio-light");
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-effect-bg-replace");
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-effect-gestures");

    assert_eq!(text_of(&app, "cam-btn-effect-center-stage"), "Center Stage: On");
    assert_eq!(text_of(&app, "cam-btn-effect-portrait"), "Portrait: On");
    assert_eq!(text_of(&app, "cam-btn-effect-studio-light"), "Studio Light: On");
    assert_eq!(text_of(&app, "cam-btn-effect-bg-replace"), "Background: On");
    assert_eq!(text_of(&app, "cam-btn-effect-gestures"), "Gestures: On");

    let fx = backend.get_video_effects(1).expect("get_video_effects");
    assert!(fx.center_stage_enabled && fx.center_stage_active);
    assert!(fx.portrait_enabled && fx.portrait_active);
    assert!(fx.studio_light_enabled && fx.studio_light_active);
    assert!(fx.background_replacement_enabled && fx.background_replacement_active);
    assert!(fx.reaction_gestures_enabled);

    // Cycle Portrait blur aperture (f/3.0 -> f/4.0), Studio Light intensity (50% -> 75%), and BG preset.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-portrait-aperture");
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-studio-intensity");
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-bg-preset");
    assert_eq!(text_of(&app, "cam-btn-portrait-aperture"), "Portrait Blur: f/4.0");
    assert_eq!(text_of(&app, "cam-btn-studio-intensity"), "Studio Intensity: 75%");
    assert_eq!(text_of(&app, "cam-btn-bg-preset"), "BG Preset: Dark Studio");

    // Trigger a live reaction and open the native System Video Effects UI.
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-react-confetti");
    assert_eq!(backend.last_reaction(), Some(CameraReactionKind::Confetti));
    press_button(&mut app, &binding, &mut scratch, &mut frame, "cam-btn-system-effects-ui");
    assert_eq!(backend.system_effects_ui_opens(), 1);

    app.bind_direct_host(None);
}
