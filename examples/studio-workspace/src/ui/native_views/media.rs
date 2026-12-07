//! Opt-in native surface leaves for **Aether Studio Workspace** (Slice 2):
//! - `BlurSurfaceCard` (`feature = "blur"`): writes live `nv.blur_surface` (`BlurSurface`) rows
//!   backed by Apple `NSVisualEffectView` / `UIBlurEffect`, Windows DWM, Flutter `BackdropFilter`,
//!   and Web `backdrop-filter`.
//! - `CameraHuddleStage` (`feature = "camera"`): drives `DirectCameraClient` (`NV_MOD_CAMERA_SERVICE_ID`)
//!   and binds live sessions into `CameraPreviewTable` (`nv.camera.preview`) with automatic teardown.

#[cfg(feature = "camera")]
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[cfg(feature = "blur")]
use nativeview_blur::{BlurMaterial, BlurSurface};
#[cfg(feature = "camera")]
use nativeview_camera::{
    CameraMirrorMode, CameraPreviewTable, CameraResizeMode, CameraSessionConfig, DirectCameraClient,
};
use nativeview_reactive::LocalSignal;
#[cfg(feature = "camera")]
use nativeview_reactive::{SharedSignal, create_effect, on_cleanup};
#[cfg(feature = "blur")]
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Card, CardVariant};
use nativeview_view::{View, component, table_effect, view};

#[cfg(feature = "camera")]
use nativeview_app::{DirectHostHandle, use_direct_host};

use crate::ui::style::{StudioStyle, flex_dims, row_between, text_style, use_studio_style};

#[cfg(feature = "blur")]
const BLUR_MATERIALS: [(BlurMaterial, &str); 6] = [
    (BlurMaterial::UltraThin, "UltraThin"),
    (BlurMaterial::Thin, "Thin"),
    (BlurMaterial::Regular, "Regular"),
    (BlurMaterial::Thick, "Thick"),
    (BlurMaterial::Chrome, "Chrome"),
    (BlurMaterial::SystemMaterial, "System"),
];

fn media_btn_style(s: &StudioStyle, active: Option<bool>) -> TypedStyle {
    s.compact_control(flex_dims(20.0), 3, s.m.pill_radius, active)
}

/// Opt-in backdrop blur surface card writing `nv.blur_surface` (`BlurSurface`) rows reactively.
#[cfg(feature = "blur")]
#[component]
pub(crate) fn BlurSurfaceCard() -> impl View {
    let mat_idx = LocalSignal::new(2usize); // BlurMaterial::Regular
    let full_intensity = LocalSignal::new(true);

    let blur_mod = table_effect(
        move || {
            let (mat, _) = BLUR_MATERIALS[mat_idx.get() % BLUR_MATERIALS.len()];
            let intensity = if full_intensity.get() { 1.0_f32 } else { 0.5_f32 };
            (mat, intensity)
        },
        |tx, node, &(material, intensity)| {
            tx.edit::<BlurSurface>(node)
                .material(material)
                .intensity(intensity)
                .tint(Some(Rgba(0x1E29_3B38)));
        },
    );

    view! {
        Card(
            variant: CardVariant::Subtle,
            test_id: "studio-blur-card",
            padding: 5.0,
            gap: 4.0,
        ) {
            Node(style: row_between()) {
                Text(
                    "BACKDROP BLUR",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                )
                Text(
                    move || {
                        let (_, name) = BLUR_MATERIALS[mat_idx.get() % BLUR_MATERIALS.len()];
                        let pct = if full_intensity.get() { 100 } else { 50 };
                        format!("{name} ({pct}%)")
                    },
                    test_id: "studio-blur-status",
                    style: move || text_style(use_studio_style().t.text.link, 9.0),
                )
            }
            Node(
                test_id: "studio-blur-surface",
                with: blur_mod,
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(36.0)
                        .padding(6.0)
                        .radius(s.m.button_radius as f32)
                        .border(1.0, s.t.border.default)
                },
            ) {
                Text(
                    "nv.blur_surface live backdrop",
                    style: move || text_style(use_studio_style().t.text.secondary, 10.0),
                )
            }
            Node(style: TypedStyle::new().width_pct(100.0).flex_row().gap(4.0)) {
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "studio-blur-cycle",
                    nv_style: move || media_btn_style(&use_studio_style(), None),
                    on_press: move |()| mat_idx.set((mat_idx.get() + 1) % BLUR_MATERIALS.len()),
                ) {
                    "Cycle Material"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "studio-blur-intensity",
                    nv_style: move || {
                        media_btn_style(&use_studio_style(), Some(full_intensity.get()))
                    },
                    on_press: move |()| full_intensity.set(!full_intensity.get()),
                ) {
                    Text(move || if full_intensity.get() { "100%" } else { "50%" })
                }
            }
        }
    }
}

#[cfg(feature = "camera")]
fn resolve_camera_client(host: &DirectHostHandle) -> Option<DirectCameraClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
    unsafe { DirectCameraClient::from_env(env, Arc::clone(host.local_async())) }
}

/// Opt-in live camera huddle stage binding Direct-FFI `DirectCameraClient` sessions directly into
/// `CameraPreviewTable` (`nv.camera.preview`) with automatic cleanup on stop, rebind, or unmount.
#[cfg(feature = "camera")]
#[component]
pub(crate) fn CameraHuddleStage() -> impl View {
    let host = use_direct_host();
    let session_id = SharedSignal::new(0u32);
    let pending_req = SharedSignal::new(None::<u64>);
    let fit = LocalSignal::new(CameraResizeMode::Cover);
    let status_text = SharedSignal::new("Camera idle".to_owned());
    let epoch = Arc::new(AtomicU64::new(1));

    let session_id_view = session_id.subscribe();
    let status_text_view = status_text.subscribe();

    let host_rev = host.clone();
    let sid_rev = session_id.clone();
    let req_rev = pending_req.clone();
    let status_rev = status_text.clone();
    let epoch_rev = Arc::clone(&epoch);
    create_effect(move || {
        let _rev = host_rev.binding_revision();
        epoch_rev.fetch_add(1, Ordering::AcqRel);
        let _ = sid_rev.set(0);
        let _ = req_rev.set(None);
        match resolve_camera_client(&host_rev) {
            Some(client) => match client.list_devices() {
                Ok(devices) => {
                    let _ = status_rev.set(format!("Ready ({} device(s))", devices.len()));
                }
                Err(status) => {
                    let _ = status_rev.set(format!("Camera status: {status:?}"));
                }
            },
            None => {
                let _ = status_rev.set("Camera host unavailable".to_owned());
            }
        }
    });

    let host_cleanup = host.clone();
    let sid_cleanup = session_id.clone();
    let req_cleanup = pending_req.clone();
    let epoch_cleanup = Arc::clone(&epoch);
    on_cleanup(move || {
        epoch_cleanup.fetch_add(1, Ordering::AcqRel);
        if let Some(client) = resolve_camera_client(&host_cleanup) {
            if let Some(req) = req_cleanup.get() {
                client.cancel(req);
            }
            let sid = sid_cleanup.get();
            if sid != 0 {
                let _ = client.close_session(sid);
            }
        }
        let _ = req_cleanup.set(None);
        let _ = sid_cleanup.set(0);
    });

    let sid_preview = session_id_view.clone();
    let sid_label = session_id_view.clone();
    let sid_btn_style = session_id_view.clone();
    let sid_btn_text = session_id_view;
    let preview_mod = table_effect(
        move || (sid_preview.get(), fit.get()),
        |tx, node, &(sid, mode)| {
            tx.edit::<CameraPreviewTable>(node)
                .session_id(sid)
                .fit(mode)
                .mirror(CameraMirrorMode::Auto);
        },
    );

    let host_toggle = host;
    let sid_toggle = session_id;
    let req_toggle = pending_req;
    let status_toggle = status_text;
    let epoch_toggle = epoch;
    view! {
        Card(
            variant: CardVariant::Subtle,
            test_id: "studio-camera-card",
            padding: 5.0,
            gap: 4.0,
        ) {
            Node(style: row_between()) {
                Text(
                    "CAMERA HUDDLE",
                    style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
                )
                Text(
                    move || status_text_view.get(),
                    test_id: "studio-camera-status",
                    style: move || text_style(use_studio_style().t.text.link, 9.0),
                )
            }
            Node(
                test_id: "studio-camera-preview",
                with: preview_mod,
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .height_px(64.0)
                        .padding(6.0)
                        .radius(s.m.button_radius as f32)
                        .bg(s.t.surface.raised)
                        .border(1.0, s.t.border.default)
                },
            ) {
                Text(
                    move || {
                        let sid = sid_label.get();
                        if sid == 0 {
                            "Preview standby (nv.camera.preview)".to_owned()
                        } else {
                            format!("Live preview session #{sid} ({:?})", fit.get())
                        }
                    },
                    test_id: "studio-camera-preview-label",
                    style: move || text_style(use_studio_style().t.text.secondary, 10.0),
                )
            }
            Node(style: TypedStyle::new().width_pct(100.0).flex_row().gap(4.0)) {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "studio-camera-toggle",
                    nv_style: move || {
                        media_btn_style(&use_studio_style(), Some(sid_btn_style.get() != 0))
                    },
                    on_press: move |()| {
                        let Some(client) = resolve_camera_client(&host_toggle) else {
                            let _ = status_toggle.set("Camera host unavailable".to_owned());
                            return;
                        };
                        let active_sid = sid_toggle.get();
                        if active_sid != 0 {
                            epoch_toggle.fetch_add(1, Ordering::AcqRel);
                            let _ = client.close_session(active_sid);
                            let _ = sid_toggle.set(0);
                            let _ = status_toggle.set("Huddle stopped".to_owned());
                            return;
                        }
                        if let Some(prev_req) = req_toggle.get() {
                            client.cancel(prev_req);
                            let _ = req_toggle.set(None);
                        }
                        let _ = status_toggle.set("Opening camera...".to_owned());
                        let call_epoch = epoch_toggle.load(Ordering::Acquire);
                        let req_cb = req_toggle.clone();
                        let sid_cb = sid_toggle.clone();
                        let status_cb = status_toggle.clone();
                        let epoch_cb = Arc::clone(&epoch_toggle);
                        let req = client.open_session(
                            CameraSessionConfig::default(),
                            Box::new(move |res| {
                                if epoch_cb.load(Ordering::Acquire) != call_epoch {
                                    return;
                                }
                                let _ = req_cb.set(None);
                                match res {
                                    Ok(sid) => {
                                        let _ = sid_cb.set(sid);
                                        let _ = status_cb.set(format!("Live (#{sid})"));
                                    }
                                    Err(st) => {
                                        let _ = sid_cb.set(0);
                                        let _ = status_cb.set(format!("Open failed: {st:?}"));
                                    }
                                }
                            }),
                        );
                        let _ = req_toggle.set(req);
                    },
                ) {
                    Text(move || if sid_btn_text.get() != 0 { "Stop Huddle" } else { "Start Huddle" })
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "studio-camera-fit",
                    nv_style: move || media_btn_style(&use_studio_style(), None),
                    on_press: move |()| {
                        let next = match fit.get() {
                            CameraResizeMode::Cover => CameraResizeMode::Contain,
                            _ => CameraResizeMode::Cover,
                        };
                        fit.set(next);
                    },
                ) {
                    Text(move || format!("Fit: {:?}", fit.get()))
                }
            }
        }
    }
}

#[cfg(all(test, feature = "blur", feature = "camera", not(target_arch = "wasm32")))]
mod tests {
    use std::sync::{Arc, Mutex};

    use nativeview_abi::{EventBatchBuf, FrameId, NvModStatus, SurfaceId, TimestampUs};
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_blur::{BlurMaterial, BlurSurface};
    use nativeview_camera::{
        CameraPreviewTable, CameraResizeMode, MemoryCameraBackend, box_camera_host_ops,
    };
    use nativeview_tables::TestIdExt;
    use nv_runtime::direct::DirectHostPump;

    use crate::ui::StudioWorkspaceApp;

    static CAMERA_OPS_LOCK: Mutex<()> = Mutex::new(());

    fn press_id(app: &mut ReactiveRuntimeApp, test_id: &str) {
        let id = app
            .surface()
            .store()
            .get_by_test_id(test_id)
            .expect("node with test_id must exist");
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
        app.surface_mut().dispatch_events(batch.as_validated());
    }

    #[test]
    fn opt_in_blur_and_camera_leaves_write_tables_and_roundtrip_direct_ffi() {
        let _guard = CAMERA_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let camera_backend = Arc::new(MemoryCameraBackend::new());
        let camera_ops = box_camera_host_ops(Arc::clone(&camera_backend));
        assert_eq!(camera_ops.register_global(), NvModStatus::Ok);

        let mut pump = DirectHostPump::new();
        let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
            StudioWorkspaceApp::builder().build()
        });
        let _ = app.bind_direct_host_sync(Some(pump.env()));
        let mut backend = HeadlessBackend::new();

        // Commit Frame 1 and open Studio panel if collapsed.
        app.surface_mut()
            .commit_to(FrameId(1), &mut backend)
            .expect("frame 1");
        if app
            .surface()
            .store()
            .get_by_test_id("studio-blur-surface")
            .is_err()
        {
            press_id(&mut app, "toggle-studio");
            app.surface_mut()
                .commit_to(FrameId(2), &mut backend)
                .expect("frame 2");
        }

        // 1. Verify BlurSurface table row writes and updates reactively.
        let blur_node = app
            .surface()
            .store()
            .get_by_test_id("studio-blur-surface")
            .expect("blur surface node");
        let initial_blur = app
            .surface()
            .store()
            .try_row::<BlurSurface>(blur_node)
            .expect("BlurSurface row");
        assert_eq!(initial_blur.material(), BlurMaterial::Regular);
        assert!((initial_blur.intensity() - 1.0).abs() < 1e-4);

        press_id(&mut app, "studio-blur-cycle");
        press_id(&mut app, "studio-blur-intensity");
        app.surface_mut()
            .commit_to(FrameId(3), &mut backend)
            .expect("frame 3");
        let updated_blur = app
            .surface()
            .store()
            .try_row::<BlurSurface>(blur_node)
            .expect("updated BlurSurface row");
        assert_eq!(updated_blur.material(), BlurMaterial::Thick);
        assert!((updated_blur.intensity() - 0.5).abs() < 1e-4);

        // 2. Verify CameraPreviewTable binds live Direct-FFI session and closes cleanly.
        let cam_node = app
            .surface()
            .store()
            .get_by_test_id("studio-camera-preview")
            .expect("camera preview node");
        assert_eq!(
            app.surface()
                .store()
                .try_row::<CameraPreviewTable>(cam_node)
                .expect("CameraPreviewTable row")
                .session_id(),
            0
        );

        press_id(&mut app, "studio-camera-toggle");
        pump.drain(&mut app);
        press_id(&mut app, "studio-camera-fit");
        app.surface_mut()
            .commit_to(FrameId(4), &mut backend)
            .expect("frame 4");
        let active_cam = app
            .surface()
            .store()
            .try_row::<CameraPreviewTable>(cam_node)
            .expect("active CameraPreviewTable row");
        assert!(active_cam.session_id() > 0, "camera session should be live");
        assert_eq!(active_cam.fit(), CameraResizeMode::Contain);

        press_id(&mut app, "studio-camera-toggle");
        pump.drain(&mut app);
        app.surface_mut()
            .commit_to(FrameId(5), &mut backend)
            .expect("frame 5");
        assert_eq!(
            app.surface()
                .store()
                .try_row::<CameraPreviewTable>(cam_node)
                .expect("stopped CameraPreviewTable row")
                .session_id(),
            0
        );

        let _ = app.bind_direct_host_sync(None);
        drop(pump);
        drop(camera_ops);
    }
}
