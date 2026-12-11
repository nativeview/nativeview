//! The `module-camera` stage against a real `nativeview-camera` host: `MemoryCameraBackend` behind
//! the Direct-FFI env (`DirectHostPump`), driven through the same presses a reader makes —
//! demo viewfinder → requesting → live (zoom, switch, shutter) → stopped → denied → retry, and
//! session release on unmount. Async completions only land on `settle()`, so every transitional
//! state is observable.

use std::sync::{Arc, Mutex};
use std::task::Waker;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, NvModStatus, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_camera::{CameraPermissionState, CameraPreviewTable, MemoryCameraBackend, box_camera_host_ops};
use nativeview_docs_site::playgrounds::camera_stage::CameraStage;
use nativeview_docs_site::register_web_systems;
use nativeview_reactive::SharedSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_view::Show;
use nv_runtime::direct::DirectHostPump;

/// The camera ops table is process-global.
static CAMERA_HOST: Mutex<()> = Mutex::new(());

struct Stage {
    app: ReactiveRuntimeApp,
    backend: WebBackend,
    pump: Option<DirectHostPump>,
    frame: u64,
    visible: SharedSignal<bool>,
}

impl Stage {
    fn mount(bind_host: bool) -> Self {
        let visible = SharedSignal::new(true);
        let shown = visible.clone();
        let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let shown = shown.subscribe();
            Show::new(move || shown.get(), CameraStage::new)
        });
        let pump = bind_host.then(DirectHostPump::new);
        if let Some(pump) = &pump {
            let _ = app.bind_direct_host_sync(Some(pump.env()));
        }
        let mut backend = WebBackend::new();
        register_web_systems(backend.table_registry_mut());
        let mut stage = Self { app, backend, pump, frame: 0, visible };
        stage.commit();
        stage
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.app.commit_to(FrameId(self.frame), &mut self.backend).expect("commit");
    }

    /// Delivers every queued host completion (each may start the next request) and the
    /// shared-signal changes they make, then commits. Press animations keep tasks ready while
    /// they run, so only host progress decides when the chain is done.
    fn settle(&mut self) {
        for _ in 0..32 {
            let direct = self.pump.as_mut().is_some_and(|p| p.drain(&mut self.app));
            let _ = self.app.poll_work(Waker::noop());
            if !direct {
                break;
            }
        }
        self.commit();
    }

    /// Delivers only the host answers queued so far (the next ones stay in flight).
    fn step(&mut self) {
        if let Some(pump) = self.pump.as_mut() {
            let _ = pump.drain_round(&mut self.app);
        }
        let _ = self.app.poll_work(Waker::noop());
        self.commit();
    }

    fn find(&self, id: &str) -> Option<NodeId> {
        self.app.surface().store().find_by_test_id(id)
    }

    fn text(&self, id: &str) -> String {
        fn walk(store: &nativeview_store::NodeStore, id: NodeId, out: &mut String) {
            if let Some(tc) = store.try_row::<TextContent>(id) {
                out.push_str(tc.text());
            }
            for &child in store.children(id) {
                walk(store, child, out);
            }
        }
        let mut out = String::new();
        walk(self.app.surface().store(), self.find(id).unwrap_or_else(|| panic!("no {id}")), &mut out);
        out
    }

    /// A press as the reader makes it; reactive writes land on the next `settle()`.
    fn press(&mut self, id: &str) {
        assert!(self.try_press(id), "{id} handled the press");
    }

    /// `false` when the control ignores the press (disabled).
    fn try_press(&mut self, id: &str) -> bool {
        let node = self.find(id).unwrap_or_else(|| panic!("no {id} to press"));
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, node, TimestampUs(self.frame * 1000), 4.0, 4.0);
        let handled = self.app.surface_mut().dispatch_events(batch.as_validated());
        let _ = self.app.poll_work(Waker::noop());
        self.commit();
        handled
    }

    fn preview_session(&self) -> Option<u32> {
        let node = self.find("camera-stage-preview")?;
        self.app.surface().store().try_row::<CameraPreviewTable>(node).map(|r| r.session_id())
    }
}

#[test]
fn stage_walks_fallback_requesting_live_stopped_denied_and_releases_on_unmount() {
    let _host = CAMERA_HOST.lock().unwrap_or_else(|e| e.into_inner());
    let camera = Arc::new(MemoryCameraBackend::new());
    let ops = box_camera_host_ops(Arc::clone(&camera));
    assert_eq!(ops.register_global(), NvModStatus::Ok);
    let mut s = Stage::mount(true);

    // Fallback: demo viewfinder, nothing requested, no preview layer, shutter idle.
    assert_eq!(s.text("camera-stage-status"), "Demo preview");
    assert!(s.text("camera-stage-enable").contains("Enable camera"));
    assert_eq!(s.preview_session(), None);
    assert_eq!(camera.session_count(), 0);
    assert_eq!(s.text("camera-stage-photo-meta"), "No photo yet");

    // Requesting: the permission call is in flight until the host answers.
    s.press("camera-stage-enable");
    assert_eq!(s.text("camera-stage-status"), "Connecting…");
    assert!(s.find("camera-stage-waiting").is_some());
    assert!(s.find("camera-stage-stop").is_some(), "a pending request can be abandoned");

    // Live on the user-facing camera, streaming into the preview layer.
    s.settle();
    let devices = camera.list_devices().expect("devices");
    let front = devices.iter().find(|d| d.name.contains("Front")).expect("memory front camera");
    assert_eq!(s.text("camera-stage-status"), format!("Live · {}", front.name));
    let session = s.preview_session().expect("preview bound");
    assert_ne!(session, 0);
    assert_eq!(camera.session_count(), 1);
    assert_eq!(s.find("camera-stage-torch").is_some(), front.has_torch, "torch only when supported");

    // Zoom stops come from the device's range; pressing one applies it on the host.
    let max = format!("camera-stage-zoom-{}×", front.max_zoom);
    s.press(&max);
    s.settle();
    assert_eq!(camera.session(session).expect("live").zoom, front.max_zoom);

    // Switching reconfigures the same session onto the next camera.
    s.press("camera-stage-switch");
    s.settle();
    let status = s.text("camera-stage-status");
    assert!(status.starts_with("Live · ") && !status.ends_with(&front.name), "{status}");
    assert_eq!(s.preview_session(), Some(session), "the preview stays bound across the switch");

    // Shutter: a real still with its dimensions.
    s.press("camera-stage-shutter");
    assert_eq!(s.text("camera-stage-note"), "Capturing…");
    s.settle();
    let meta = s.text("camera-stage-photo-meta");
    let (w, h) = meta.split_once(" × ").expect("w × h");
    assert!(w.parse::<u32>().expect("width") > 0 && h.parse::<u32>().expect("height") > 0, "{meta}");
    assert_eq!(s.text("camera-stage-note"), "JPEG");
    assert!(s.find("camera-stage-photo").is_some(), "thumbnail shows the photo");

    // Stop closes the session and returns to the demo viewfinder; the photo stays.
    s.press("camera-stage-stop");
    s.settle();
    assert_eq!(s.text("camera-stage-status"), "Stopped");
    assert!(s.text("camera-stage-enable").contains("Restart camera"));
    assert_eq!(s.preview_session(), None);
    assert_eq!(camera.session_count(), 0);
    assert_eq!(s.text("camera-stage-photo-meta"), meta);

    // Denied: a calm explanation with Retry; the viewfinder stays usable.
    camera.set_permission(CameraPermissionState::Denied, CameraPermissionState::Denied);
    s.press("camera-stage-enable");
    s.settle();
    assert_eq!(s.text("camera-stage-blocked-title"), "Camera access is off");
    assert_eq!(s.text("camera-stage-status"), "Camera off");
    assert_eq!(camera.session_count(), 0);

    camera.set_permission(CameraPermissionState::Granted, CameraPermissionState::Granted);
    s.press("camera-stage-retry");
    s.settle();
    assert!(s.text("camera-stage-status").starts_with("Live · "));
    assert_eq!(camera.session_count(), 1);

    // Navigating away unmounts the stage, which closes its session.
    s.visible.set(false);
    s.settle();
    assert!(s.find("camera-stage-root").is_none());
    assert_eq!(camera.session_count(), 0, "unmount released the camera");
    drop(ops);
}

#[test]
fn superseded_answers_never_leave_a_camera_running() {
    let _host = CAMERA_HOST.lock().unwrap_or_else(|e| e.into_inner());
    let camera = Arc::new(MemoryCameraBackend::new());
    let ops = box_camera_host_ops(Arc::clone(&camera));
    assert_eq!(ops.register_global(), NvModStatus::Ok);
    let mut s = Stage::mount(true);

    // Stop while "Connecting…": the permission answer starts `open_session`, Stop lands before
    // its answer, and the session it opens is closed instead of shown.
    s.press("camera-stage-enable");
    s.step();
    assert_eq!(s.text("camera-stage-status"), "Connecting…", "open_session in flight");
    s.press("camera-stage-stop");
    s.settle();
    assert_eq!(s.text("camera-stage-status"), "Stopped");
    assert_eq!(s.preview_session(), None);
    assert_eq!(camera.session_count(), 0, "the late session was closed");

    // Restart: the waiting chip replaces Enable, so one press opens exactly one session.
    s.press("camera-stage-enable");
    assert!(s.find("camera-stage-enable").is_none());
    s.settle();
    assert!(s.text("camera-stage-status").starts_with("Live · "));
    assert_eq!(camera.session_count(), 1);

    // Switch twice before the host answers: Switch and the shutter wait for the first.
    let first = s.text("camera-stage-status");
    s.press("camera-stage-switch");
    assert!(!s.try_press("camera-stage-switch"), "Switch is disabled while switching");
    assert!(!s.try_press("camera-stage-shutter"), "no shot while the tracks are swapped");
    s.settle();
    let second = s.text("camera-stage-status");
    assert!(second.starts_with("Live · ") && second != first, "moved exactly one camera on: {first} → {second}");
    assert_eq!(camera.session_count(), 1);

    // Unmount while a shot is in flight: the late photo is released, never shown.
    s.press("camera-stage-shutter");
    s.visible.set(false);
    s.settle();
    assert!(s.find("camera-stage-root").is_none());
    assert_eq!(camera.session_count(), 0);
    drop(ops);
}

#[test]
fn stage_without_a_camera_host_explains_and_stays_in_demo_mode() {
    let _host = CAMERA_HOST.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = Stage::mount(false);
    s.press("camera-stage-enable");
    s.settle();
    assert_eq!(s.text("camera-stage-blocked-title"), "No camera on this host");
    assert!(s.find("camera-stage-retry").is_some());
    assert_eq!(s.preview_session(), None);
}
