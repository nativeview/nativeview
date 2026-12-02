//! Unit & integration tests for `nve-camera-web`: `CameraWebSystem` SSR/mirror/fit emission,
//! error mapping, device/format parsing, Direct-FFI ops boxing, and frame-pipeline counters.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nve_abi::{NveModStatus, SurfaceToken};
use nve_backend_web::WebBackend;
use nve_camera::generated::CameraBackend as GeneratedCameraBackend;
use nve_camera::{
    box_camera_host_ops, CameraMirrorMode, CameraOrientationLock, CameraPosition,
    CameraPreviewTable, CameraResizeMode, DirectCameraClient,
};
use nve_camera_web::{
    default_browser_formats, map_web_camera_error_name, parse_enumerated_devices, CameraWebSystem,
    WebCamera, WebSessionMeta,
};
use nve_store::{ChangeSet, NodeId, NodeStore};

#[test]
fn camera_web_system_renders_slim_presentation_attrs_and_inline_css() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<CameraPreviewTable>(n)
        .session_id(7)
        .fit(CameraResizeMode::Contain)
        .mirror(CameraMirrorMode::Always)
        .orientation_lock(CameraOrientationLock::Portrait);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.table_registry_mut().register(CameraWebSystem::new());
    let html = web.render_html(&store);
    assert!(html.contains("<video"), "expected <video> tag: {html}");
    assert!(html.contains("data-nve-camera=\"1\""), "{html}");
    assert!(html.contains("data-nve-camera-session=\"7\""), "{html}");
    assert!(html.contains("data-nve-camera-fit=\"contain\""), "{html}");
    assert!(html.contains("data-nve-camera-mirror=\"always\""), "{html}");
    assert!(html.contains("object-fit:contain;"), "{html}");
    assert!(html.contains("transform:scaleX(-1);"), "{html}");
}

#[test]
fn error_mapping_device_parsing_and_direct_ops_roundtrip() {
    assert_eq!(
        map_web_camera_error_name("NotAllowedError"),
        NveModStatus::PermissionDenied
    );
    assert_eq!(
        map_web_camera_error_name("SecurityError"),
        NveModStatus::PermissionDenied
    );
    assert_eq!(
        map_web_camera_error_name("NotFoundError"),
        NveModStatus::NotFound
    );
    assert_eq!(
        map_web_camera_error_name("OverconstrainedError"),
        NveModStatus::InvalidArg
    );
    assert_eq!(
        map_web_camera_error_name("NotSupportedError"),
        NveModStatus::Unsupported
    );
    assert_eq!(
        map_web_camera_error_name("AbortError"),
        NveModStatus::Cancelled
    );
    assert_eq!(
        map_web_camera_error_name("UnknownError"),
        NveModStatus::IoError
    );

    let parsed = parse_enumerated_devices(
        "dev-1\tFaceTime HD\t1\ndev-2\tBack Camera\t0\ndev-3\tfake_device_0\t2\n",
    );
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].position, CameraPosition::Front);
    assert_eq!(parsed[1].position, CameraPosition::Back);
    assert_eq!(parsed[2].position, CameraPosition::External);

    let meta = WebSessionMeta {
        session_id: 1,
        device_id: "dev-1".into(),
        position: CameraPosition::Front,
        width: 1280,
        height: 720,
        fps: 60.0,
        is_front: true,
        has_torch: false,
        min_zoom: 1.0,
        max_zoom: 2.0,
        min_ev: -2.0,
        max_ev: 2.0,
        active: true,
        state: nve_camera::CameraSessionState::Active,
        enable_frame_processor: true,
    };
    let fmts = default_browser_formats(Some(&meta));
    assert_eq!(fmts.len(), 3);
    assert_eq!(fmts[0].video_width, 1280);
    assert_eq!(fmts[0].max_fps, 60.0);

    // Direct-FFI boxing + validation checks via DirectCameraClient.
    let cam = Arc::new(WebCamera::headless());
    let observed = Arc::new(AtomicU64::new(0));
    let observed_c = Arc::clone(&observed);
    cam.set_frame_observer(
        1,
        Some(Arc::new(move |st| {
            observed_c.store(st.frame_seq, Ordering::Relaxed);
        })),
    );
    let owned_ops = box_camera_host_ops(Arc::clone(&cam));
    let client =
        DirectCameraClient::from_owned_ops(&owned_ops, SurfaceToken::default()).expect("client");
    assert!(!client.capabilities().unwrap().has_camera);
    assert_eq!(client.set_zoom(1, -1.0), Err(NveModStatus::InvalidArg));
    assert_eq!(
        client.focus_point(1, 1.5, 0.5),
        Err(NveModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_exposure_bias(1, f32::NAN),
        Err(NveModStatus::InvalidArg)
    );
    assert_eq!(client.close_session(999), Err(NveModStatus::NotFound));
    assert_eq!(WebCamera::debug_slab_counts().js_sessions, 0);
}
