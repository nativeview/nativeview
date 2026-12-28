//! Inline QR scanner view wired to `packages/modules/camera` (`BarcodeScanConfig`,
//! `CameraPreviewTable`, `EVENT_BARCODE_DETECTED`) and `packages/modules/haptics`
//! (`NotificationHaptic::Success` / `Warning`).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{Dimension, FlexAlign, FlexJustify};
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_camera::{
    decode_camera_barcode_detected, BarcodeFormat, BarcodeScanConfig, CameraMirrorMode,
    CameraOrientationLock, CameraPreviewTable, CameraResizeMode, CameraSessionConfig,
    DirectCameraClient, EVENT_BARCODE_DETECTED, NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_haptics::{DirectHapticsClient, HapticsBackend, NotificationHaptic};
use nativeview_reactive::{
    create_effect, on_cleanup, untrack, use_shared_signal, Callback, LocalSignal, SharedSignal,
};
use nativeview_style::TypedStyle;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row,
};
use nativeview_view::{component, table_effect, view, Show, View};

use crate::controller::{CompanionCommand, CompanionController};
use crate::ui::muted_text_style;
use crate::uri::{CompanionUri, UriError};

/// Validates a decoded QR barcode string as a [`CompanionUri`] and triggers tactile confirmation
/// through `haptics` (`Success` on a valid Companion URI, `Warning` on unsupported payloads).
pub fn handle_scanned_barcode(
    value: &str,
    allow_local_dev: bool,
    haptics: Option<&dyn HapticsBackend>,
) -> Result<CompanionUri, UriError> {
    match CompanionUri::parse(value, allow_local_dev) {
        Ok(uri) => {
            if let Some(h) = haptics {
                let _ = h.notification(NotificationHaptic::Success);
            }
            Ok(uri)
        }
        Err(err) => {
            if let Some(h) = haptics {
                let _ = h.notification(NotificationHaptic::Warning);
            }
            Err(err)
        }
    }
}

/// Live camera preview & QR scanner card mounted inline when "Scan QR" is active.
#[component]
pub fn QrScannerPanel(
    controller: Arc<CompanionController>,
    #[prop(into)] on_close: Callback<()>,
) -> impl View {
    let host = use_direct_host();
    let session_raw = SharedSignal::new(0u32);
    let session_id = use_shared_signal(&session_raw);
    let status_raw = SharedSignal::new(String::from("Starting camera QR scanner..."));
    let status = use_shared_signal(&status_raw);
    let last_bounds = LocalSignal::new(Option::<[f32; 4]>::None);
    let in_flight = Arc::new(AtomicBool::new(false));
    let unmounted = Arc::new(AtomicBool::new(false));
    let active_sid = Arc::new(AtomicU32::new(0));
    let accepted = Arc::new(AtomicBool::new(false));

    // Open a camera session with QR barcode scanning enabled when a host camera is registered.
    let host_open = host.clone();
    let sid_async = session_raw.clone();
    let status_async = status_raw.clone();
    let in_flight_open = Arc::clone(&in_flight);
    let unmounted_open = Arc::clone(&unmounted);
    let active_sid_open = Arc::clone(&active_sid);
    create_effect(move || {
        let _rev = host_open.binding_revision();
        let sid_tx = sid_async.clone();
        let status_tx = status_async.clone();
        let in_flight_cb = Arc::clone(&in_flight_open);
        let unmounted_cb = Arc::clone(&unmounted_open);
        let active_sid_cb = Arc::clone(&active_sid_open);
        untrack(|| {
            if unmounted_open.load(Ordering::Acquire)
                || active_sid_open.load(Ordering::Acquire) != 0
            {
                return;
            }
            let Some(cam) = host_open.client::<DirectCameraClient>() else {
                status_tx.set("Camera host unavailable on this device; paste a URI above.".into());
                return;
            };
            if in_flight_open.swap(true, Ordering::AcqRel) {
                return;
            }
            let device_id = cam
                .list_devices()
                .ok()
                .and_then(|devs| devs.into_iter().next().map(|d| d.id))
                .unwrap_or_default();
            let cfg = CameraSessionConfig {
                device_id,
                active: true,
                barcode_scan: BarcodeScanConfig {
                    enabled: true,
                    formats: vec![BarcodeFormat::Qr],
                    throttle_ms: 400,
                },
                ..CameraSessionConfig::default()
            };
            let _ = cam.open_session(
                cfg,
                Box::new(move |res| {
                    in_flight_cb.store(false, Ordering::Release);
                    match res {
                        Ok(sid) if sid != 0 => {
                            active_sid_cb.store(sid, Ordering::SeqCst);
                            if unmounted_cb.load(Ordering::SeqCst) {
                                if active_sid_cb.swap(0, Ordering::SeqCst) == sid
                                    && let Some(c) = DirectCameraClient::new()
                                {
                                    let _ = c.close_session(sid);
                                }
                                return;
                            }
                            sid_tx.set(sid);
                            status_tx.set(
                                "Point camera at a nativeview.org or cargo nv dev QR code.".into(),
                            );
                        }
                        Ok(_) | Err(_) => {
                            if !unmounted_cb.load(Ordering::Acquire) {
                                status_tx.set(
                                    "Unable to open camera session (check camera permissions)."
                                        .into(),
                                );
                            }
                        }
                    }
                }),
            );
        });
    });

    // Release camera session when scanner closes or unmounts.
    let host_cleanup = host.clone();
    let unmounted_cleanup = Arc::clone(&unmounted);
    let active_sid_cleanup = Arc::clone(&active_sid);
    on_cleanup(move || {
        unmounted_cleanup.store(true, Ordering::SeqCst);
        let sid = active_sid_cleanup.swap(0, Ordering::SeqCst);
        if sid != 0
            && let Some(cam) = host_cleanup.client::<DirectCameraClient>()
        {
            let _ = cam.close_session(sid);
        }
    });

    // Listen for live `barcode_detected` Direct-FFI events from `packages/modules/camera`.
    let host_ev = host;
    let ctrl_ev = Arc::clone(&controller);
    let active_sid_ev = Arc::clone(&active_sid);
    let accepted_ev = Arc::clone(&accepted);
    let status_ev = status_raw;
    let close_cb = on_close;
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_BARCODE_DETECTED,
        move |payload| {
            if accepted_ev.load(Ordering::Acquire) {
                return;
            }
            let Ok(ev) = decode_camera_barcode_detected(payload) else {
                return;
            };
            let current_sid = active_sid_ev.load(Ordering::Acquire);
            if current_sid != 0 && ev.barcode.session_id != current_sid {
                return;
            }
            last_bounds.set(Some([
                ev.barcode.x,
                ev.barcode.y,
                ev.barcode.width,
                ev.barcode.height,
            ]));
            let haptics_client = host_ev.client::<DirectHapticsClient>();
            let haptics_ref: Option<&dyn HapticsBackend> =
                haptics_client.as_deref().map(|c| c as &dyn HapticsBackend);
            match handle_scanned_barcode(&ev.barcode.value, ctrl_ev.allow_local_dev(), haptics_ref)
            {
                Ok(_) => {
                    if accepted_ev.swap(true, Ordering::AcqRel) {
                        return;
                    }
                    status_ev.set(format!("Detected: {}", ev.barcode.value));
                    ctrl_ev.enqueue_command(CompanionCommand::OpenUri(ev.barcode.value));
                    close_cb.call(());
                }
                Err(err) => {
                    status_ev.set(format!("Unsupported QR code: {err}"));
                }
            }
        },
    );

    let bounds_readout = Show::new(
        move || last_bounds.get().is_some(),
        move || {
            view! {
                Text(
                    move || {
                        let [x, y, w, h] = last_bounds.get().unwrap_or([0.0; 4]);
                        format!("QR region: x={x:.2} y={y:.2} w={w:.2} h={h:.2}")
                    },
                    style: move || muted_text_style(&use_theme()),
                )
            }
        },
    );

    let session_id_badge = session_id.clone();

    view! {
        Card(
            variant: CardVariant::Elevated,
            padding: 16.0,
            gap: 12.0,
            test_id: "companion-qr-panel",
        ) {
            Row(
                nv_style: TypedStyle::row()
                    .width_pct(100.0)
                    .justify(FlexJustify::SpaceBetween)
                    .align(FlexAlign::Center),
            ) {
                Row(nv_style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                    Text(
                        "QR Code Scanner",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(14.0)
                                .font_weight(600)
                                .color(theme.text.primary)
                        },
                    )
                    Badge(
                        label: move || if session_id_badge.get() != 0 { "Live" } else { "Standby" },
                        variant: BadgeVariant::Accent,
                        subtle: true,
                    )
                }
                Button(
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    test_id: "companion-qr-close-btn",
                    on_press: move |()| on_close.call(()),
                ) {
                    "Dismiss"
                }
            }

            // Native camera preview table surface
            Node(
                test_id: "companion-qr-preview",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height(Dimension::Points(200.0))
                        .radius(theme.radius.md)
                        .bg(theme.surface.sunken)
                        .border(1.0, theme.border.default)
                },
                with: table_effect(
                    move || session_id.get(),
                    |tx, node, &sid| {
                        tx.edit::<CameraPreviewTable>(node)
                            .session_id(nativeview_camera::CameraSessionId(sid))
                            .fit(CameraResizeMode::Cover)
                            .mirror(CameraMirrorMode::Auto)
                            .orientation_lock(CameraOrientationLock::Auto);
                    },
                ),
            )

            Col(nv_style: TypedStyle::col().gap(4.0)) {
                Node {
                    Text(
                        move || status.get(),
                        test_id: "companion-qr-status",
                        style: move || muted_text_style(&use_theme()),
                    )
                }
                {bounds_readout}
            }
        }
    }
}
