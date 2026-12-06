//! Native tests of `nativeview-camera-web`: `CameraWebSystem` SSR / commit output (attributes the
//! browser camera host binds on, mirror and fit CSS, zero-alloc steady state), the Rust pre-call
//! hooks, and `web_camera` / `web_camera_host_ops` over the shared in-memory backend. The browser
//! host itself runs in `hosts/web-shell/e2e/camera.mjs`.

use std::sync::{Arc, Mutex};

use nativeview_abi::{EventSet, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_backend_web::{WebBackend, WebStoreRenderer, WebTableSystem};
use nativeview_camera::{
    CameraDimensions, CameraEvent, CameraFlashMode, CameraLensKind,
    CameraMirrorMode, CameraOrientationLock, CameraPhotoQualityPrioritization, CameraPosition,
    CameraPreviewEvent, CameraPreviewTable, CameraResizeMode, CameraSessionConfig,
    CameraSessionState, CameraStabilizationMode, CameraTorchMode, CameraWhiteBalanceMode,
    CapturedPhoto, DirectCameraClient, PhotoCaptureFormat, PhotoCaptureOptions, SnapshotOptions,
    DEFAULT_SNAPSHOT_QUALITY, MAX_ZOOM_RAMP_RATE, MIN_ZOOM_RAMP_RATE,
};
use nativeview_camera_web::preview::{MIRROR_ATTR, SESSION_ATTR};
use nativeview_camera::spec::CameraContract;
use nativeview_camera::CameraRules;
use nativeview_camera_web::{
    subscribe_web_camera, web_camera, web_camera_host_ops, CameraWebSystem,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

/// The inline CSS `CameraWebSystem` contributes to `node`'s `style` (SSR and live path alike).
fn inline_css(store: &NodeStore, node: NodeId) -> String {
    let mut out = String::new();
    CameraWebSystem::new().write_inline_css(store, node, &mut out);
    out
}

fn config() -> CameraSessionConfig {
    CameraSessionConfig {
        device_id: String::new(),
        position: CameraPosition::Front,
        lens_kind: CameraLensKind::Wide,
        format_id: None,
        constraints: Vec::new(),
        enable_photo: true,
        enable_video: true,
        enable_audio: false,
        enable_frame_processor: false,
        target_fps: 30.0,
        zoom: 1.0,
        torch: CameraTorchMode::Off,
        stabilization: CameraStabilizationMode::Off,
        active: true,
        enable_hdr: false,
        enable_multi_cam: false,
        photo_quality_prioritization: CameraPhotoQualityPrioritization::Balanced,
        max_photo_dimensions: None,
    }
}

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
    assert!(html.contains("data-nv-camera=\"1\""), "{html}");
    assert!(html.contains("data-nv-camera-session=\"7\""), "{html}");
    assert!(html.contains("data-nv-camera-fit=\"contain\""), "{html}");
    assert!(html.contains("data-nv-camera-mirror=\"always\""), "{html}");
    assert!(html.contains("object-fit:contain;"), "{html}");
    assert!(html.contains("scale:-1 1;"), "{html}");
}

#[test]
fn camera_web_system_commit_node_dirty_words_and_zero_alloc() {
    assert_counts_only_this_thread();
    let (len, positive_allocs) = count_allocs(|| {
        let v = std::hint::black_box(vec![0xA5u8; 64]);
        v.len()
    });
    assert_eq!(len, 64);
    assert!(
        positive_allocs > 0,
        "positive control must observe heap allocation"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<CameraPreviewTable>(n)
            .session_id(100)
            .fit(CameraResizeMode::Cover)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::Auto);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut renderer = WebStoreRenderer::new().with_table_system(CameraWebSystem::new());
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(
        inline_css(&store, n),
        "object-fit:cover;scale:-1 1;"
    );

    // 1. Events-only word change (Word 0) must skip attr/CSS writes with 0 allocations.
    {
        let mut tx = store.tx();
        tx.set(
            n,
            CameraPreviewTable::LISTENERS,
            EventSet::EMPTY.with(CameraPreviewEvent::Ready),
        );
        tx.commit_into(&mut changes);
    }
    let (res, event_only_allocs) = count_allocs(|| renderer.commit(&store, &changes));
    res.unwrap();
    assert_eq!(
        event_only_allocs, 0,
        "events-only CameraPreviewTable commit must allocate 0 bytes"
    );

    // 2. Session-only word change (Word 1) with non-Auto mirror must skip inline CSS + static
    //    attrs and update `data-nv-camera-session` in place with 0 allocations.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n).session_id(101);
        tx.commit_into(&mut changes);
    }
    let (res, session_only_allocs) = count_allocs(|| renderer.commit(&store, &changes));
    res.unwrap();
    assert_eq!(
        session_only_allocs, 0,
        "steady-state session_id-only commit must allocate 0 bytes"
    );
    assert!(renderer
        .plugin_attrs(n)
        .iter()
        .any(|(k, v)| k == "data-nv-camera-session" && v == "101"));

    // 3. Style word change (Word 2) updates fit/mirror attrs and static inline CSS lookup.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n)
            .fit(CameraResizeMode::Contain)
            .mirror(CameraMirrorMode::Never);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(inline_css(&store, n), "object-fit:contain;scale:none;");

    // 4. Setting `ImageSampling::Nearest` emits `image-rendering:pixelated;`; other modes omit it.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n)
            .sampling(nativeview_camera::ImageSampling::Nearest);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(
        inline_css(&store, n),
        "object-fit:contain;scale:none;image-rendering:pixelated;"
    );
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n)
            .sampling(nativeview_camera::ImageSampling::High);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(inline_css(&store, n), "object-fit:contain;scale:none;");
}

#[test]
fn auto_mirror_is_left_to_the_host_and_session_changes_stay_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<CameraPreviewTable>(n).session_id(3).mirror(CameraMirrorMode::Auto);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let mut renderer = WebStoreRenderer::new().with_table_system(CameraWebSystem::new());
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(inline_css(&store, n), "object-fit:cover;", "auto never writes scale");
    let attrs = renderer.plugin_attrs(n);
    assert!(attrs.iter().any(|(k, v)| k == MIRROR_ATTR && v == "auto"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == SESSION_ATTR && v == "3"), "{attrs:?}");

    // Switching sessions re-binds through the host event, never rewrites the inline CSS.
    {
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(n).session_id(4);
        tx.commit_into(&mut changes);
    }
    let (res, allocs) = count_allocs(|| renderer.commit(&store, &changes));
    res.unwrap();
    assert_eq!(allocs, 0, "auto-mirror session switch must allocate 0 bytes");
    assert_eq!(inline_css(&store, n), "object-fit:cover;");
}

#[test]
fn contract_validates_and_applies_the_camera_policy() {
    type C = CameraRules;
    const S: SurfaceToken = SurfaceToken::NULL;
    let bad = NvModStatus::InvalidArg;
    let mut cfg = config();

    let run_open = |c: CameraSessionConfig| -> Result<CameraSessionConfig, NvModStatus> {
        let out = Arc::new(Mutex::new(None));
        let out_c = Arc::clone(&out);
        let seen = Arc::new(Mutex::new(None));
        let seen_c = Arc::clone(&seen);
        C::open_session(
            S,
            c,
            Box::new(move |r| *out_c.lock().unwrap() = Some(r)),
            move |passed, done| {
                *seen_c.lock().unwrap() = Some(passed);
                done(Ok(1));
                None
            },
        );
        out.lock().unwrap().take().unwrap()?;
        Ok(seen.lock().unwrap().take().unwrap())
    };
    let run_cfg = |sid: u32, c: CameraSessionConfig| -> Result<(u32, CameraSessionConfig), NvModStatus> {
        let out = Arc::new(Mutex::new(None));
        let out_c = Arc::clone(&out);
        let seen = Arc::new(Mutex::new(None));
        let seen_c = Arc::clone(&seen);
        C::configure_session(
            S,
            sid,
            c,
            Box::new(move |r| *out_c.lock().unwrap() = Some(r)),
            move |id, passed, done| {
                *seen_c.lock().unwrap() = Some((id, passed));
                done(Ok(()));
                None
            },
        );
        out.lock().unwrap().take().unwrap()?;
        Ok(seen.lock().unwrap().take().unwrap())
    };

    assert_eq!(run_open(cfg.clone()), Ok(cfg.clone()));
    assert_eq!(run_cfg(4, cfg.clone()), Ok((4, cfg.clone())));
    for dims in [CameraDimensions { width: 0, height: 480 }, CameraDimensions { width: 640, height: 0 }] {
        cfg.max_photo_dimensions = Some(dims);
        assert_eq!(run_open(cfg.clone()), Err(bad));
        assert_eq!(run_cfg(4, cfg.clone()), Err(bad));
    }

    let mut zoom_seen = None;
    assert_eq!(C::set_zoom(S, 1, 2.5, |id, z| { zoom_seen = Some((id, z)); Ok(()) }), Ok(()));
    assert_eq!(zoom_seen, Some((1, 2.5)));
    for z in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(C::set_zoom(S, 1, z, |_, _| Ok(())), Err(bad), "{z}");
    }

    let ramp = |z, r| {
        let mut seen = None;
        C::ramp_zoom(S, 1, z, r, |id, zz, rr| { seen = Some((id, zz, rr)); Ok(()) })?;
        Ok(seen.unwrap())
    };
    assert_eq!(ramp(2.0, 1.0), Ok((1, 2.0, 1.0)));
    assert_eq!(ramp(2.0, 1e-6), Ok((1, 2.0, MIN_ZOOM_RAMP_RATE)));
    assert_eq!(ramp(2.0, 1e9), Ok((1, 2.0, MAX_ZOOM_RAMP_RATE)));
    for (z, r) in [(0.0, 1.0), (2.0, 0.0), (f32::NAN, 1.0), (2.0, f32::INFINITY), (-2.0, 1.0)] {
        assert_eq!(ramp(z, r), Err(bad), "{z} {r}");
    }

    let focus = |x, y| {
        let mut seen = None;
        C::focus_point(S, 1, x, y, |id, xx, yy| { seen = Some((id, xx, yy)); Ok(()) })?;
        Ok(seen.unwrap())
    };
    assert_eq!(focus(0.0, 1.0), Ok((1, 0.0, 1.0)));
    for (x, y) in [(1.5, 0.5), (0.5, -0.01), (f32::NAN, 0.5), (0.5, f32::INFINITY)] {
        assert_eq!(focus(x, y), Err(bad), "{x} {y}");
    }

    assert_eq!(C::set_exposure_bias(S, 1, -2.0, |_, _| Ok(())), Ok(()));
    assert_eq!(C::set_exposure_bias(S, 1, f32::NAN, |_, _| Ok(())), Err(bad));

    assert_eq!(C::set_manual_exposure(S, 1, 100.0, 1, |_, _, _| Ok(())), Ok(()));
    assert_eq!(C::set_manual_exposure(S, 1, 0.0, 1_000_000, |_, _, _| Ok(())), Err(bad));
    assert_eq!(C::set_manual_exposure(S, 1, 100.0, 0, |_, _, _| Ok(())), Err(bad));
    assert_eq!(C::set_manual_exposure(S, 1, f32::INFINITY, 1, |_, _, _| Ok(())), Err(bad));

    let (manual, auto) = (CameraWhiteBalanceMode::Manual, CameraWhiteBalanceMode::Auto);
    assert_eq!(C::set_white_balance(S, 1, manual, 5500.0, -10.0, |_, _, _, _| Ok(())), Ok(()));
    assert_eq!(C::set_white_balance(S, 1, manual, 0.0, 0.0, |_, _, _, _| Ok(())), Err(bad), "manual needs a temperature");
    assert_eq!(C::set_white_balance(S, 1, auto, 0.0, 0.0, |_, _, _, _| Ok(())), Ok(()));
    assert_eq!(C::set_white_balance(S, 1, CameraWhiteBalanceMode::Locked, f32::NAN, 0.0, |_, _, _, _| Ok(())), Err(bad));
    assert_eq!(C::set_white_balance(S, 1, auto, 5500.0, f32::NAN, |_, _, _, _| Ok(())), Err(bad));

    let photo = |quality| PhotoCaptureOptions {
        flash: CameraFlashMode::Off,
        quality,
        enable_hdr: false,
        enable_shutter_sound: false,
        output_path: None,
        format: PhotoCaptureFormat::Jpeg,
        preserve_exif: false,
    };
    let run_photo = |opts: PhotoCaptureOptions| -> Result<PhotoCaptureOptions, NvModStatus> {
        let out = Arc::new(Mutex::new(None));
        let out_c = Arc::clone(&out);
        let seen = Arc::new(Mutex::new(None));
        let seen_c = Arc::clone(&seen);
        C::take_photo(
            S,
            1,
            opts,
            Box::new(move |r| *out_c.lock().unwrap() = Some(r)),
            move |_id, passed, done| {
                *seen_c.lock().unwrap() = Some(passed);
                done(Ok(CapturedPhoto {
                    bytes: Vec::new(),
                    mime_type: String::new(),
                    width: 0,
                    height: 0,
                    saved_path: None,
                }));
                None
            },
        );
        out.lock().unwrap().take().unwrap()?;
        Ok(seen.lock().unwrap().take().unwrap())
    };
    assert_eq!(run_photo(photo(100)), Ok(photo(100)));
    assert_eq!(run_photo(photo(0)), Ok(photo(0)), "0 is the platform default");
    assert_eq!(run_photo(photo(101)), Err(bad));

    let snap = |quality| SnapshotOptions { quality, output_path: None, format: PhotoCaptureFormat::Jpeg };
    let quality = |q| -> Result<u8, NvModStatus> {
        let seen = Arc::new(Mutex::new(None));
        let seen_c = Arc::clone(&seen);
        C::take_snapshot(
            S,
            1,
            snap(q),
            Box::new(|_| {}),
            move |_id, passed, done| {
                *seen_c.lock().unwrap() = Some(passed.quality);
                done(Ok(CapturedPhoto {
                    bytes: Vec::new(),
                    mime_type: String::new(),
                    width: 0,
                    height: 0,
                    saved_path: None,
                }));
                None
            },
        );
        Ok(seen.lock().unwrap().take().unwrap())
    };
    assert_eq!(quality(0), Ok(DEFAULT_SNAPSHOT_QUALITY));
    assert_eq!(quality(200), Ok(100));
    assert_eq!(quality(42), Ok(42));
}

static EVENTS: Mutex<Vec<(SurfaceToken, CameraEvent)>> = Mutex::new(Vec::new());

unsafe extern "C" fn record(
    _ctx: *mut core::ffi::c_void,
    target: SurfaceToken,
    _service: nativeview_abi::HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let bytes = if len == 0 {
        &[][..]
    } else {
        // SAFETY: the emitter keeps `(ptr, len)` readable for this call.
        unsafe { core::slice::from_raw_parts(ptr, len) }
    };
    let event = CameraEvent::read_direct(event_id, bytes).expect("valid camera event");
    EVENTS.lock().unwrap().push((target, event));
    0
}

#[test]
fn web_camera_boxes_the_shared_backend_with_its_event_sink() {
    let sink = NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(record) };
    let camera = web_camera();
    let events = subscribe_web_camera(&camera, sink, SurfaceToken::NULL).expect("subscribe");
    let ops = web_camera_host_ops(std::sync::Arc::clone(&camera));
    let surface = SurfaceToken::new(nativeview_abi::SurfaceId::from_raw_or_null(9), 1);
    let client = DirectCameraClient::from_owned_ops(&ops, surface).expect("client");
    assert!(client.capabilities().unwrap().has_camera);
    assert_eq!(client.close_session(404), Err(NvModStatus::NotFound));
    let devices = client.list_devices().unwrap();
    assert!(!devices.is_empty());
    let formats = client.list_formats(&devices[0].id).unwrap();
    assert!(!formats.is_empty());
    assert!(client.list_formats("no-such-camera").is_err());
    let opened = std::sync::Arc::new(Mutex::new(None));
    let slot = std::sync::Arc::clone(&opened);
    let _ = client.open_session(config(), Box::new(move |r| *slot.lock().unwrap() = Some(r)));
    let sid = opened.lock().unwrap().take().expect("in-memory open completes inline").expect("open");
    client.set_active(sid, false).expect("pause");
    let paused = CameraEvent::SessionStateChanged { session_id: sid, state: CameraSessionState::Ready };
    assert!(EVENTS.lock().unwrap().iter().any(|(t, e)| *t == surface && *e == paused), "{:?}", EVENTS.lock().unwrap());
    client.close_session(sid).expect("close");
    assert_eq!(client.close_session(sid), Err(NvModStatus::NotFound));

    // Dropping the subscription unroutes the events.
    drop(events);
    let before = EVENTS.lock().unwrap().len();
    let reopened = std::sync::Arc::new(Mutex::new(None));
    let slot = std::sync::Arc::clone(&reopened);
    let _ = client.open_session(config(), Box::new(move |r| *slot.lock().unwrap() = Some(r)));
    assert!(matches!(reopened.lock().unwrap().take(), Some(Ok(_))));
    assert_eq!(EVENTS.lock().unwrap().len(), before, "no events after the subscription dropped");
}
