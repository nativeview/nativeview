//! `module-camera`: the live Camera stage. It opens the host's real camera through
//! `nativeview-camera`'s Direct-FFI client — `getUserMedia` via the browser leaf on the web, the OS
//! camera on native docs hosts — and streams it into an `nv.camera.preview` layer, with device
//! switching, zoom stops and torch when the device reports them, and a real JPEG shutter.
//!
//! The server-rendered state never touches the camera: it is a demo viewfinder with one
//! "Enable camera" action. The view draws no card of its own: the page's stage frame owns it.

mod adaptive;
mod art;
mod commands;
mod controls;
pub mod model;
mod rig;
mod viewfinder;

use nativeview_app::{use_direct_event, use_direct_host, use_direct_session_event};
use nativeview_camera::{
    CameraInterruptionReason, CameraSessionState, EVENT_DEVICE_LIST_CHANGED, EVENT_ERROR, EVENT_INTERRUPTED,
    EVENT_SESSION_STATE_CHANGED, NV_MOD_CAMERA_SERVICE_ID, decode_camera_error, decode_camera_interrupted,
    decode_camera_session_state_changed,
};
use nativeview_docs::state::{StageStatus, try_use_stage_context};
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use std::cell::Cell;

use nativeview_reactive::{LocalSignal, create_effect, on_cleanup};
use nativeview_style::TypedStyle;
use nativeview_view::{Node, View, component, define_split_view};

use adaptive::CameraChapter;
use model::{Phase, Stage};
use rig::Camera;

pub const PLAYGROUND_ID: &str = "module-camera";

const SOURCE: &str = r#"use nativeview_app::use_direct_host;
use nativeview_camera::{
    CameraMirrorMode, CameraPreviewTable, CameraResizeMode, CameraSessionConfig,
    DirectCameraClient, PhotoCaptureFormat, PhotoCaptureOptions,
};

let host = use_direct_host();
let camera = host.client::<DirectCameraClient>().expect("host provides the camera service");

camera.request_permission(false, Box::new(move |state| { /* Granted / Denied */ }));
let device = camera.list_devices()?.remove(0);
camera.open_session(
    CameraSessionConfig { device_id: device.id, enable_photo: true, active: true, ..Default::default() },
    Box::new(move |session| session_id.set(session.unwrap_or(0))),
);

// Any node becomes the live preview (`<video>` on the web, the OS preview layer natively).
Node::new().with(table_effect(move || session_id.get(), |tx, node, &id| {
    tx.edit::<CameraPreviewTable>(node)
        .session_id(id)
        .fit(CameraResizeMode::Cover)
        .mirror(CameraMirrorMode::Auto);
}));

camera.take_photo(session, PhotoCaptureOptions { format: PhotoCaptureFormat::Jpeg, quality: 92, .. },
    Box::new(|photo| println!("{} × {}", photo?.width, photo?.height)));"#;

define_split_view!(
    pg_camera_stage_split,
    "pg_camera_stage",
    || CameraStage::new(),
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        {
            use std::sync::Arc;
            use std::sync::atomic::{AtomicU32, Ordering};
            static REGISTERED_GEN: AtomicU32 = AtomicU32::new(0);

            nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_camera_stage", |reg| {
                reg.register(nativeview_camera_web::CameraWebSystem::new());
            });
            if let Some(env) = use_direct_host().peek_env()
                && let Some(state) = nativeview_backend_web_runtime::WebDirectState::from_env(env)
            {
                let surface_gen = state.surface().reload_gen;
                if REGISTERED_GEN.swap(surface_gen, Ordering::AcqRel) != surface_gen {
                    let camera = nativeview_camera_web::web_camera();
                    state.register_op(Box::new(nativeview_camera_web::web_camera_host_ops(
                        Arc::clone(&camera),
                    )));
                    if let Ok(events) = nativeview_camera_web::subscribe_web_camera(
                        &camera,
                        state.event_sink(),
                        state.surface(),
                    ) {
                        state.retain_guard(Box::new(events));
                    }
                }
            }
        }
        let _ = cx;
    }
);

/// Registers the stage under [`PLAYGROUND_ID`].
pub fn register(reg: &mut PlaygroundRegistry) {
    reg.register_split(
        PlaygroundMeta::new(PLAYGROUND_ID, "Live Camera", SOURCE)
            .with_default_height(440),
        pg_camera_stage_split,
    );
}

/// Ends the session when the host closes, interrupts or fails it, and follows device hot-plug.
/// The filter reads the shared stage, which a completion updates before the UI mirror runs, so
/// an event in the same batch as `open_session`'s answer still matches its session.
fn follow_host_events(camera: &Camera) {
    let shared = camera.stage().clone();
    let session = move || {
        let shared = shared.clone();
        move || {
            let id = shared.with(|s| s.session);
            (id != 0).then_some(id)
        }
    };
    let cam = camera.clone();
    use_direct_session_event(NV_MOD_CAMERA_SERVICE_ID, EVENT_SESSION_STATE_CHANGED, session(), move |payload| {
        if let Ok(ev) = decode_camera_session_state_changed(payload)
            && ev.state == CameraSessionState::Closed
        {
            cam.session_lost(None, false);
        }
    });
    let cam = camera.clone();
    use_direct_session_event(NV_MOD_CAMERA_SERVICE_ID, EVENT_INTERRUPTED, session(), move |payload| {
        if let Ok(ev) = decode_camera_interrupted(payload) {
            let why = match ev.reason {
                CameraInterruptionReason::Backgrounded => "Paused while the page was hidden.",
                CameraInterruptionReason::InUseByAnotherClient => "Another app took the camera.",
                CameraInterruptionReason::DeviceDisconnected => "The camera was disconnected.",
                _ => "The camera was interrupted.",
            };
            cam.session_lost(Some(why.to_owned()), true);
        }
    });
    let cam = camera.clone();
    use_direct_session_event(NV_MOD_CAMERA_SERVICE_ID, EVENT_ERROR, session(), move |payload| {
        if let Ok(ev) = decode_camera_error(payload) {
            cam.session_lost(Some(ev.message), true);
        }
    });
    let cam = camera.clone();
    use_direct_event(NV_MOD_CAMERA_SERVICE_ID, EVENT_DEVICE_LIST_CHANGED, move |_| cam.refresh_devices());
}

/// The interactive stage: viewfinder plus control bar, filling its container's width.
#[component]
pub fn CameraStage() -> impl View {
    let host = use_direct_host();
    let camera = Camera::new(host.clone());
    let stage = LocalSignal::new(Stage::default());
    let shared = camera.stage().subscribe();
    create_effect(move || stage.set(shared.get()));
    follow_host_events(&camera);
    let rebound = camera.clone();
    let bound_rev = Cell::new(host.binding_revision());
    create_effect(move || {
        let rev = host.binding_revision();
        if bound_rev.replace(rev) != rev {
            rebound.host_rebound();
        }
    });
    let release = camera.clone();
    on_cleanup(move || release.release());

    let stage_ctx = try_use_stage_context();
    create_effect(move || {
        let Some(ctx) = stage_ctx else { return };
        let status = stage.with(|s| match s.phase {
            Phase::Live => StageStatus::live(),
            Phase::Requesting => StageStatus::custom("Connecting", false),
            Phase::Idle | Phase::Blocked(_) | Phase::Stopped => StageStatus::demo(),
        });
        ctx.set_status(status);
    });
    let cmd_cam = camera.clone();
    let last_cmd_seq = Cell::new(stage_ctx.map_or(0, |c| c.latest_command_seq()));
    create_effect(move || {
        let Some(ctx) = stage_ctx else { return };
        let Some(cmd) = ctx.last_command() else { return };
        if cmd.seq == last_cmd_seq.get() || !cmd.matches_stage("camera") {
            return;
        }
        last_cmd_seq.set(cmd.seq);
        if let Some(msg) = cmd_cam.apply_command(&cmd) {
            ctx.set_feedback(msg);
        }
    });

    let chapter = move || {
        let slug = stage_ctx.and_then(|ctx| ctx.chapter_slug());
        CameraChapter::from_slug(slug.as_deref())
    };
    let adaptive_panel = stage_ctx.map(|_| adaptive::chapter_panel(stage, camera.clone(), chapter));

    Node::new()
        .test_id("camera-stage-root")
        .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).padding(14.0).gap(12.0))
        .child(viewfinder::viewfinder(stage, camera.clone()))
        .child(controls::control_bar(stage, camera))
        .child(adaptive_panel)
}
