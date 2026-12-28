//! Headless integration tests proving `nativeview_app::ReactiveRuntimeApp`, `ReactiveSkiaApp`,
//! and coalesced `SkiaHostServices::request_frame_wake` drive `nativeview-backend-skia-desktop`
//! with full reactive updates, pointer press dispatch, background async wakeups, reload-error
//! preservation, and `DesktopWindowHost::new_runtime_app[_with_bridge]`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

use nativeview_abi::{
    ColorRgba, EventBatchBuf, SurfaceId, SurfaceToken, TimestampUs, METHOD_WINDOW_REQUEST_FRAME,
    SERVICE_WINDOW,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia_desktop::{
    render_reactive_headless_screenshot_with_bridge, DesktopHostBridge, ReactiveSkiaApp,
};
use nativeview_engine::{HotPatchMsg, Viewport};
use nativeview_host_services::HostServiceProvider;
use nativeview_reactive::{spawn, LocalSignal};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, Text};

use super::services_tests::DIRECT_REGISTRY_TEST_LOCK;
use super::{
    DesktopApp, DesktopHostError, DesktopPreviewOptions, DesktopSession, DesktopSessionTestExt,
    DesktopWindowHost,
};
use crate::services::SkiaHostServices;

#[test]
fn request_frame_wake_coalesces_bursts_and_preserves_pre_sink_wakes() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let services = SkiaHostServices::new();
    let wake_calls = Arc::new(AtomicUsize::new(0));

    // Fire 3 wakes BEFORE attaching a sink -> attaching sink fires exactly once.
    services.request_frame_wake();
    services.request_frame_wake();
    services.request_frame_wake();

    let calls_cb = Arc::clone(&wake_calls);
    services.core.attach_wake_sink(Arc::new(move || {
        calls_cb.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(wake_calls.load(Ordering::SeqCst), 1);

    // Additional wakes while `pending_app_wake` is still armed coalesce to 0 extra calls!
    services.request_frame_wake();
    let _ = services.invoke_raw(SERVICE_WINDOW, METHOD_WINDOW_REQUEST_FRAME, &[]);
    assert_eq!(wake_calls.load(Ordering::SeqCst), 1);

    // Consuming the pending flag re-arms coalesced delivery for the next wake.
    assert!(services.take_pending_app_wake());
    assert!(!services.take_pending_app_wake());
    services.request_frame_wake();
    assert_eq!(wake_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn reactive_skia_app_runs_headlessly_with_skia_shell_services_and_async_wake() {
    #[derive(Clone, Default)]
    struct Gate {
        ready: Arc<AtomicBool>,
        waker: Arc<Mutex<Option<Waker>>>,
    }

    let gate = Gate::default();
    let gate_for_view = gate.clone();

    let mut app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
        let clicks = LocalSignal::new(0u32);
        let label = LocalSignal::new("PENDING".to_owned());
        let g = gate_for_view.clone();
        spawn(async move {
            core::future::poll_fn(|cx| {
                if g.ready.load(Ordering::Acquire) {
                    Poll::Ready(())
                } else {
                    *g.waker.lock().unwrap() = Some(cx.waker().clone());
                    if g.ready.load(Ordering::Acquire) {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                }
            })
            .await;
            label.set("RESOLVED".to_owned());
        });

        Node::new()
            .child(Text(move || format!("{}#{}", label.get(), clicks.get())).test_id("status"))
            .child(
                Node::new()
                    .test_id("inc")
                    .on_press(move |_| clicks.with_mut(|v| *v += 1))
                    .child(Text("+1")),
            )
    });

    let wake_hits = Arc::new(AtomicUsize::new(0));
    let hits_cb = Arc::clone(&wake_hits);
    app.install_wake_callback(Arc::new(move || {
        hits_cb.fetch_add(1, Ordering::SeqCst);
    }));

    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.attach_shell_capabilities();
    session.render_and_rasterize().unwrap();
    while session.app_mut().poll_async_work() {
        session.render_and_rasterize().unwrap();
    }

    let live_before = session.replica().store().live_nodes().count();
    assert!(live_before > 1);
    let read_status = |s: &DesktopSession<ReactiveSkiaApp>| {
        let id = s.replica().store().get_by_test_id("status").expect("replica status");
        s.replica()
            .store()
            .try_row::<TextContent>(id)
            .expect("replica TextContent")
            .text()
            .to_owned()
    };
    assert_eq!(read_status(&session), "PENDING#0");

    // Pointer press updates reactive tree & emits new NV02 frame.
    let btn = session.app().app().surface().store().get_by_test_id("inc").unwrap();
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, btn, TimestampUs::ZERO, 2.0, 2.0);
    assert!(session.app_mut().dispatch_events(batch.as_validated()));
    let bytes_before = session.last_frame_bytes().to_vec();
    session.render_and_rasterize().unwrap();
    assert_ne!(session.last_frame_bytes(), bytes_before.as_slice());
    assert_eq!(read_status(&session), "PENDING#1");

    // Rejected dylib reload preserves replica, last_frame_bytes & subsequent incremental NV02 sync.
    let bytes_before_reload = session.last_frame_bytes().to_vec();
    assert!(!bytes_before_reload.is_empty());
    let err = session
        .handle_hot_patch(HotPatchMsg::DylibReload {
            generation: 2,
            base_generation: 1,
            dylib_path: "nonexistent.dylib".into(),
            build_ms: 5,
            place_remap: Vec::new(),
        })
        .expect_err("in-process ReactiveSkiaApp must reject dylib reload");
    assert!(matches!(err, DesktopHostError::Reload(_)));
    assert_eq!(session.replica().store().live_nodes().count(), live_before);
    assert_eq!(
        session.last_frame_bytes(),
        bytes_before_reload.as_slice(),
        "failed reload must preserve last_frame_bytes"
    );

    // Background thread async wake triggers wake callback and updates replica + NV02 frame bytes cleanly.
    let before = wake_hits.load(Ordering::SeqCst);
    let bg_gate = gate.clone();
    std::thread::spawn(move || {
        bg_gate.ready.store(true, Ordering::Release);
        if let Some(w) = bg_gate.waker.lock().unwrap().take() {
            w.wake();
        }
    })
    .join()
    .unwrap();
    assert!(wake_hits.load(Ordering::SeqCst) > before);
    assert!(session.app_mut().poll_async_work());
    session.render_and_rasterize().unwrap();
    assert_ne!(
        session.last_frame_bytes(),
        bytes_before_reload.as_slice(),
        "post-wake render must emit updated frame bytes"
    );
    assert_eq!(session.replica().store().live_nodes().count(), live_before);
    assert_eq!(read_status(&session), "RESOLVED#1");
    assert!(!session.app_mut().poll_async_work());

    // Verify `DesktopWindowHost::new_runtime_app` and `new_runtime_app_with_bridge` bind services cleanly.
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let default_host = DesktopWindowHost::new_runtime_app(
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().child(Text("default-ok"))),
        DesktopPreviewOptions::default(),
    )
    .expect("DesktopWindowHost::new_runtime_app with ReactiveRuntimeApp");
    assert_eq!(default_host.window_count(), 0);
    drop(default_host);

    let bridge = SkiaHostServices::new();
    let host = DesktopWindowHost::new_runtime_app_with_bridge(
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || Node::new().child(Text("shell-ok"))),
        DesktopPreviewOptions::default(),
        bridge,
    )
    .expect("DesktopWindowHost::new_runtime_app_with_bridge with ReactiveRuntimeApp");
    assert_eq!(host.window_count(), 0);
    let session = host.session().expect("session");
    assert!(session.app().has_host_interface());
    assert!(session.app().has_direct_host_interface());
    assert_ne!(session.host_owner_tag(), 0);
    assert_ne!(session.direct_surface_token(), SurfaceToken::NULL);
}

#[test]
fn render_reactive_headless_screenshot_with_bridge_writes_valid_png() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let bridge = SkiaHostServices::new();
    let path = std::env::temp_dir().join(format!(
        "nv_reactive_headless_shot_{}_{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_file(&path);

    let options = DesktopPreviewOptions {
        width: 160.0,
        height: 96.0,
        scale_factor: 1.0,
        ..DesktopPreviewOptions::default()
    };
    render_reactive_headless_screenshot_with_bridge(options, path.clone(), bridge, || {
        Node::new().child(Text("png-ok").test_id("png-lbl"))
    })
    .expect("render_reactive_headless_screenshot_with_bridge");

    let bytes = std::fs::read(&path).expect("read emitted PNG");
    let _ = std::fs::remove_file(&path);
    assert!(bytes.len() > 24, "PNG payload too small: {}", bytes.len());
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "missing PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR", "missing PNG IHDR chunk");
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    assert_eq!((width, height), (160, 96));
}
