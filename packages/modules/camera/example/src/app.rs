//! Root `CameraDemoApp` view: live camera viewport, HUD badges, OS event subscriptions, and cards.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dioxus_signals::{ReadableExt, Signal, SyncStorage, WritableExt};
use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_camera::{
    decode_camera_error, decode_camera_interrupted, decode_camera_recording_progress,
    decode_camera_session_state_changed, decode_camera_thermal_state_changed,
    decode_camera_video_effects_changed, CameraPermissionState, CameraPreviewTable,
    CameraSessionState, CameraThermalState, EVENT_DEVICE_LIST_CHANGED, EVENT_ERROR,
    EVENT_INTERRUPTED, EVENT_RECORDING_PROGRESS, EVENT_SESSION_STATE_CHANGED,
    EVENT_THERMAL_STATE_CHANGED, EVENT_VIDEO_EFFECTS_CHANGED, NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::traits::{use_trait_store, HighContrast, TextScale};
use nativeview_dioxus::{table_attr_fn, use_direct_event, use_direct_session_event};
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    decode_system_env_theme_changed, DirectSystemEnvClient, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, ThemeConfig, ThemeMode, ThemeProvider,
};

use crate::actions::{refresh_host_inventory, request_camera_permission};
use crate::controls::{ProOpticsAndPreviewControls, SessionAndCaptureControls};
use crate::devices::CapabilitiesAndDevicesCard;
use crate::video_effects::VideoEffectsCard;
use crate::state::{
    cycle_in_ring, format_camera_error, interruption_label, invoke_camera, permission_label,
    session_state_label, thermal_label, CameraDemoSignals, CameraLifetime,
};

fn query_host_theme(host: &DirectHostHandle) -> Option<ThemeSnapshot> {
    let env = host.peek_env()?;
    let local_async = Arc::clone(host.local_async());
    // SAFETY: `env` stays valid while bound by the active host runtime.
    let client = unsafe { DirectSystemEnvClient::from_env(env, local_async) }?;
    client.get_theme().ok().map(ThemeSnapshot::from)
}

#[component]
pub fn CameraDemoApp() -> Element {
    let host = use_direct_host();
    let trait_store = use_trait_store();
    let trait_scheme = use_trait::<ColorScheme>();
    let trait_hc = use_trait::<HighContrast>();
    let trait_contrast = if trait_hc {
        ContrastLevel::High
    } else {
        ContrastLevel::Standard
    };

    let theme_mode =
        dioxus_core::use_hook(|| Signal::<ThemeMode, SyncStorage>::new_maybe_sync(ThemeMode::System));
    let (mut host_theme, theme_hydrated_rev) = dioxus_core::use_hook(|| {
        let initial = query_host_theme(&host);
        if let Some(snap) = initial
            && let Some(store) = &trait_store
        {
            store.set::<TextScale>(TextScale::sanitize(snap.font_scale()));
        }
        (
            Signal::<Option<ThemeSnapshot>, SyncStorage>::new_maybe_sync(initial),
            Rc::new(RefCell::new(host.binding_revision())),
        )
    });

    let binding_rev = host.binding_revision();
    let mut active_snap = *host_theme.read();
    if binding_rev != *theme_hydrated_rev.borrow() {
        *theme_hydrated_rev.borrow_mut() = binding_rev;
        let next = query_host_theme(&host);
        if let Some(store) = &trait_store {
            let scale = next.map_or(TextScale::DEFAULT, |s| TextScale::sanitize(s.font_scale()));
            store.set::<TextScale>(scale);
        }
        if *host_theme.peek() != next {
            let _ = host_theme.try_write().map(|mut w| *w = next);
        }
        active_snap = next;
    }

    let mut theme_ev_sig = host_theme;
    let ev_trait_store = trait_store;
    use_direct_event(
        NV_MOD_SYSTEM_ENV_SERVICE_ID,
        EVENT_THEME_CHANGED,
        move |payload| {
            if let Ok(ev) = decode_system_env_theme_changed(payload) {
                let snap = ThemeSnapshot::from(ev.snapshot);
                if let Some(store) = &ev_trait_store {
                    store.set::<TextScale>(TextScale::sanitize(snap.font_scale()));
                }
                let next = Some(snap);
                if *theme_ev_sig.peek() != next {
                    let _ = theme_ev_sig.try_write().map(|mut w| *w = next);
                }
            }
        },
    );

    let os_appearance = Appearance {
        scheme: active_snap.and_then(|s| s.color_scheme).unwrap_or(trait_scheme),
        contrast: active_snap.map_or(trait_contrast, |s| s.contrast),
    };
    let theme = ThemeConfig {
        mode: *theme_mode.read(),
        ..ThemeConfig::new(AppBrand::Default)
    }
    .resolve(os_appearance);

    rsx! {
        ThemeProvider {
            theme,
            CameraDemoContent { theme_mode }
        }
    }
}

#[component]
fn CameraDemoContent(mut theme_mode: Signal<ThemeMode, SyncStorage>) -> Element {
    let theme = use_theme();
    let host = use_direct_host();
    let signals = CameraDemoSignals::use_init();
    let life = dioxus_core::use_hook(CameraLifetime::new);

    // Hydrate capabilities, permissions, and devices on mount / host rebind.
    let hydrated_rev = dioxus_core::use_hook(|| Rc::new(RefCell::new(0u64)));
    let binding_rev = host.binding_revision();
    if binding_rev != *hydrated_rev.borrow() && refresh_host_inventory(&host, signals) {
        life.remember_host(&host);
        *hydrated_rev.borrow_mut() = binding_rev;
    }

    let cur_sid = *signals.session_id.read();
    let active_filter = Some(cur_sid).filter(|&s| s != 0);

    // Subscribe to live per-session recording progress telemetry.
    let mut rec_prog_sig = signals;
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_RECORDING_PROGRESS,
        active_filter,
        move |payload| {
            if let Ok(ev) = decode_camera_recording_progress(payload) {
                let _ = rec_prog_sig.recording_summary.try_write().map(|mut w| {
                    *w = format!(
                        "Recording live · session #{} · {}ms · {} B",
                        ev.session_id, ev.duration_ms, ev.bytes_written
                    );
                });
            }
        },
    );

    // Subscribe to session lifecycle transitions.
    let mut state_sig = signals;
    let state_life = life.clone();
    let state_host = host.clone();
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_SESSION_STATE_CHANGED,
        active_filter,
        move |payload| {
            if let Ok(ev) = decode_camera_session_state_changed(payload) {
                let _ = state_sig.session_state.try_write().map(|mut w| *w = ev.state);
                let _ = state_sig
                    .stream_paused
                    .try_write()
                    .map(|mut w| *w = ev.state == CameraSessionState::Ready);
                if ev.state == CameraSessionState::Closed {
                    state_life.set_active_session(0);
                    let _ = state_sig.session_id.try_write().map(|mut w| *w = 0);
                    state_sig.reset_transient_session_flags();
                    let _ = invoke_camera(&state_host, |c| {
                        if let Ok(fx) = c.get_video_effects(0) {
                            let _ = state_sig.video_effects.try_write().map(|mut w| *w = fx);
                        }
                    });
                }
                state_sig.set_event(format!(
                    "Session #{} state → {}",
                    ev.session_id,
                    session_state_label(ev.state)
                ));
            }
        },
    );

    // Subscribe to OS interruptions (backgrounded, hardware in use, system pressure).
    let mut int_sig = signals;
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_INTERRUPTED,
        active_filter,
        move |payload| {
            if let Ok(ev) = decode_camera_interrupted(payload) {
                let _ = int_sig
                    .session_state
                    .try_write()
                    .map(|mut w| *w = CameraSessionState::Interrupted);
                int_sig.set_event(format!(
                    "Interrupted [session #{}]: {}",
                    ev.session_id,
                    interruption_label(ev.reason)
                ));
            }
        },
    );

    // Subscribe to device thermal state changes.
    let mut therm_sig = signals;
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_THERMAL_STATE_CHANGED,
        move |payload| {
            if let Ok(ev) = decode_camera_thermal_state_changed(payload) {
                let _ = therm_sig.thermal_state.try_write().map(|mut w| *w = ev.state);
                therm_sig.set_event(format!("Thermal pressure → {}", thermal_label(ev.state)));
            }
        },
    );

    // Subscribe to structured pipeline errors (`CameraErrorCode::DiskFull = 1001`, etc.).
    let mut err_sig = signals;
    use_direct_event(NV_MOD_CAMERA_SERVICE_ID, EVENT_ERROR, move |payload| {
        if let Ok(ev) = decode_camera_error(payload) {
            let formatted = format_camera_error(ev.session_id, ev.code, &ev.message);
            err_sig.set_event(formatted.clone());
            err_sig.set_status(formatted);
        }
    });

    // Subscribe to live OS / Control Center Video Effects state changes.
    let mut fx_sig = signals;
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_VIDEO_EFFECTS_CHANGED,
        move |payload| {
            if let Ok(ev) = decode_camera_video_effects_changed(payload) {
                let active_sid = *fx_sig.session_id.peek();
                if (active_sid == 0 && ev.session_id == 0)
                    || (active_sid != 0 && ev.session_id == active_sid)
                {
                    let _ = fx_sig.video_effects.try_write().map(|mut w| *w = ev.state);
                }
            }
        },
    );

    // Refresh hardware list when external cameras attach/detach.
    let dev_host = host.clone();
    let mut dev_sig = signals;
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_DEVICE_LIST_CHANGED,
        move |_| {
            if refresh_host_inventory(&dev_host, dev_sig) {
                dev_sig.set_event("Device list updated from OS");
            }
        },
    );

    // Release pending requests, active session, and Web blob URLs on unmount.
    let drop_host = host.clone();
    let drop_life = life.clone();
    dioxus_core::use_drop(move || {
        let sid = signals.session_id.try_read().map_or(0, |g| *g);
        drop_life.cancel_all_and_release(&drop_host, sid);
    });

    let caps = *signals.capabilities.read();
    let perm = *signals.permission.read();
    let active_dev_name = signals
        .active_device()
        .map_or_else(|| "No Device".to_owned(), |d| d.name);
    let zoom = *signals.zoom_factor.read();
    let fit = *signals.fit_mode.read();
    let mirror = *signals.mirror_mode.read();
    let orient = *signals.orientation_lock.read();
    let sampling = *signals.sampling_mode.read();
    let recording = *signals.is_recording.read();
    let paused = *signals.stream_paused.read();
    let thermal = *signals.thermal_state.read();
    let status_text = signals.status_line.read().clone();
    let event_text = signals.event_line.read().clone();
    let rec_text = signals.recording_summary.read().clone();

    let no_camera_hardware = caps.is_some_and(|c| !c.has_camera);
    let safe = use_trait::<SafeAreaInsets>();
    let content_insets = EdgeInsets {
        top: 16.0 + safe.top,
        right: 14.0 + safe.right,
        bottom: 24.0 + safe.bottom,
        left: 14.0 + safe.left,
    };

    let hud_state = if cur_sid == 0 {
        "IDLE"
    } else if recording {
        "REC"
    } else if paused {
        "PAUSED"
    } else {
        "LIVE"
    };
    let hud_label = if cur_sid != 0 {
        format!("{hud_state} · #{cur_sid} · {active_dev_name} · {zoom:.1}x")
    } else {
        format!("{hud_state} · {active_dev_name} · {zoom:.1}x")
    };

    let preview_table = table_attr_fn(move |tx, node| {
        tx.edit::<CameraPreviewTable>(node)
            .session_id(cur_sid)
            .fit(fit)
            .mirror(mirror)
            .orientation_lock(orient)
            .sampling(sampling);
    });

    let perm_variant = match perm {
        CameraPermissionState::Granted => BadgeVariant::Success,
        CameraPermissionState::Denied | CameraPermissionState::Restricted => BadgeVariant::Danger,
        CameraPermissionState::NotDetermined => BadgeVariant::Warning,
    };
    let thermal_variant = match thermal {
        CameraThermalState::Nominal => BadgeVariant::Neutral,
        CameraThermalState::Fair => BadgeVariant::Warning,
        CameraThermalState::Serious | CameraThermalState::Critical => BadgeVariant::Danger,
    };

    let h_refresh = host.clone();
    let h_perm = host;
    let l_perm = life.clone();
    let mut sig_refresh = signals;

    rsx! {
        scrollview {
            test_id: "cam-demo-root",
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .bg(theme.surface.canvas),

            view {
                nv_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .flex_shrink(0.0)
                    .padding_insets(content_insets),

                view {
                    nv_style: TypedStyle::new()
                        .width_pct(100.0)
                        .max_width_px(920.0)
                        .flex_col()
                        .flex_shrink(0.0)
                        .gap(14.0),

                // Header bar
                view {
                    nv_style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                    view {
                        nv_style: TypedStyle::new().flex_col().gap(2.0),
                        text {
                            test_id: "cam-app-title",
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.title.size)
                                .line_height_ratio(theme.typography.title.line_height)
                                .font_weight(700)
                                .color(theme.text.primary),
                            "NV Camera Studio"
                        }
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .color(theme.text.tertiary),
                            "Direct-FFI Control Plane (0x0019) + nv.camera.preview"
                        }
                    }
                    view {
                        nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                        Badge {
                            test_id: Some("cam-permission-badge".to_owned()),
                            label: format!("Perm: {}", permission_label(perm)),
                            variant: perm_variant,
                        }
                        Badge {
                            test_id: Some("cam-thermal-badge".to_owned()),
                            label: format!("Thermal: {}", thermal_label(thermal)),
                            variant: thermal_variant,
                        }
                        Button {
                            test_id: Some("cam-btn-theme-mode".to_owned()),
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            on_press: move |_| {
                                let next = cycle_in_ring(*theme_mode.read(), &ThemeMode::ALL);
                                let _ = theme_mode.try_write().map(|mut w| *w = next);
                            },
                            text { "Theme: {theme_mode.read().label()}" }
                        }
                        Button {
                            test_id: Some("cam-btn-request-perm".to_owned()),
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            on_press: move |_| request_camera_permission(&h_perm, signals, &l_perm),
                            text { "Request Permission" }
                        }
                        Button {
                            test_id: Some("cam-btn-refresh".to_owned()),
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            on_press: move |_| {
                                if refresh_host_inventory(&h_refresh, sig_refresh) {
                                    sig_refresh.set_status("Refreshed host capabilities & camera devices");
                                } else {
                                    sig_refresh.set_status("Direct camera host unavailable");
                                }
                            },
                            text { "Refresh" }
                        }
                    }
                }

                // Simulator / no-hardware notice
                if no_camera_hardware {
                    Card {
                        test_id: Some("cam-no-hardware-banner".to_owned()),
                        variant: CardVariant::Elevated,
                        padding: Some(12.0),
                        gap: Some(4.0),
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .font_weight(700)
                                .color(theme.status.warning.text),
                            "No Virtual Camera Hardware Detected (e.g., iOS Simulator)"
                        }
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .color(theme.text.secondary)
                                .overflow_wrap(OverflowWrap::BreakWord),
                            "Capabilities and permissions above are queried live from AVFoundation. Real live video preview, photo capture, and video recording run on macOS, physical iOS/Android devices, or Web browsers."
                        }
                    }
                }

                // Live camera preview viewport with HUD overlay badges
                view {
                    nv_style: TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .height_px(300.0)
                        .radius(14.0)
                        .overflow(Overflow::Hidden)
                        .bg(ColorRgba::rgba(10, 14, 22, 255))
                        .border(1.0, theme.border.default),

                    view {
                        test_id: "cam-preview-surface",
                        accessibility_label: "Live camera video preview",
                        nv_table: preview_table,
                        nv_style: TypedStyle::new().width_pct(100.0).height_pct(100.0),
                    }

                    // Top-left live status HUD badge
                    view {
                        test_id: "cam-hud-badge",
                        nv_style: TypedStyle::new()
                            .position_absolute()
                            .inset_top_px(10.0)
                            .inset_left_px(10.0)
                            .z_index(2)
                            .padding_xy(10.0, 5.0)
                            .radius(999.0)
                            .bg(if recording {
                                ColorRgba::rgba(185, 28, 28, 224)
                            } else {
                                ColorRgba::rgba(12, 16, 24, 204)
                            })
                            .border(1.0, ColorRgba::rgba(255, 255, 255, 64)),
                        text {
                            nv_style: TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .font_weight(700)
                                .color(ColorRgba::WHITE),
                            "{hud_label}"
                        }
                    }

                    // Bottom-left live recording progress HUD pill when recording
                    if recording {
                        view {
                            test_id: "cam-rec-hud-pill",
                            nv_style: TypedStyle::new()
                                .position_absolute()
                                .inset_bottom_px(10.0)
                                .inset_left_px(10.0)
                                .z_index(2)
                                .padding_xy(10.0, 5.0)
                                .radius(999.0)
                                .bg(ColorRgba::rgba(12, 16, 24, 212))
                                .border(1.0, ColorRgba::rgba(248, 113, 113, 160)),
                            text {
                                nv_style: TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .color(ColorRgba::WHITE),
                                "{rec_text}"
                            }
                        }
                    }
                }

                // Live status & OS telemetry event bar
                Card {
                    test_id: Some("cam-status-bar".to_owned()),
                    variant: CardVariant::Elevated,
                    padding: Some(10.0),
                    gap: Some(4.0),
                    text {
                        test_id: "cam-status-line",
                        nv_style: TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.primary)
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord),
                        "{status_text}"
                    }
                    text {
                        test_id: "cam-event-line",
                        nv_style: TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .color(theme.text.secondary)
                            .min_width_px(0.0)
                            .overflow_wrap(OverflowWrap::BreakWord),
                        "{event_text}"
                    }
                }

                SessionAndCaptureControls { signals, life }
                VideoEffectsCard { signals }
                ProOpticsAndPreviewControls { signals }
                CapabilitiesAndDevicesCard { signals }
                }
            }
        }
    }
}
