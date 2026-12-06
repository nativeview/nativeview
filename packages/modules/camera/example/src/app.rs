//! Root `CameraDemoApp` view: live camera viewport, HUD badges, OS event subscriptions, and cards.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel, EdgeInsets, FlexAlign, FlexJustify};
use nativeview_app::{DirectHostHandle, use_direct_event, use_direct_host};
use nativeview_camera::{CameraPermissionState, CameraPreviewTable, CameraThermalState};
use nativeview_interop::traits::{
    HighContrast, SafeAreaInsets, TextScale, use_trait, use_trait_store,
};
use nativeview_reactive::{LocalSignal, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    DirectSystemEnvClient, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, ThemeSnapshot,
    decode_system_env_theme_changed,
};
use nativeview_tables::tables::{FlexWrap, Overflow, OverflowWrap, ScrollAxes};
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, ThemeConfig, ThemeMode, ThemeProvider, use_theme,
};
use nativeview_view::{AriaProps, ScrollProps, Show, View, component, table_effect, view};

use crate::actions::{refresh_host_inventory, request_camera_permission};
use crate::controls::{ProOpticsAndPreviewControls, SessionAndCaptureControls};
use crate::devices::CapabilitiesAndDevicesCard;
use crate::events::use_camera_lifecycle;
use crate::format::{cycle_in_ring, permission_label, thermal_label};
use crate::state::{CameraDemoSignals, CameraLifetime};
use crate::video_effects::VideoEffectsCard;

fn query_host_theme(host: &DirectHostHandle) -> Option<ThemeSnapshot> {
    let env = host.peek_env()?;
    let local_async = Arc::clone(host.local_async());
    // SAFETY: `env` stays valid while bound by the active host runtime.
    let client = unsafe { DirectSystemEnvClient::from_env(env, local_async) }?;
    client.get_theme().ok().map(ThemeSnapshot::from)
}

#[component]
pub fn CameraDemoApp() -> impl View {
    let host = use_direct_host();
    let trait_store = use_trait_store();

    let theme_mode = LocalSignal::new(ThemeMode::System);
    let initial_snap = query_host_theme(&host);
    if let Some(snap) = initial_snap
        && let Some(store) = &trait_store
    {
        store.set::<TextScale>(TextScale::sanitize(snap.font_scale()));
    }
    let host_theme = LocalSignal::new(initial_snap);

    let host_hydrate = host.clone();
    let store_hydrate = trait_store.clone();
    create_effect(move || {
        let _rev = host_hydrate.binding_revision();
        untrack(|| {
            let next = query_host_theme(&host_hydrate);
            if let Some(store) = &store_hydrate {
                let scale =
                    next.map_or(TextScale::DEFAULT, |s| TextScale::sanitize(s.font_scale()));
                store.set::<TextScale>(scale);
            }
            host_theme.set_if_changed(next);
        });
    });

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
                host_theme.set_if_changed(Some(snap));
            }
        },
    );

    let theme = move || {
        let active_snap = host_theme.get();
        let trait_scheme = use_trait::<ColorScheme>();
        let trait_hc = use_trait::<HighContrast>();
        let trait_contrast = if trait_hc {
            ContrastLevel::High
        } else {
            ContrastLevel::Standard
        };
        let os_appearance = Appearance {
            scheme: active_snap
                .and_then(|s| s.color_scheme)
                .unwrap_or(trait_scheme),
            contrast: active_snap.map_or(trait_contrast, |s| s.contrast),
        };
        ThemeConfig {
            mode: theme_mode.get(),
            ..ThemeConfig::new(AppBrand::Default)
        }
        .resolve(os_appearance)
    };

    view! {
        ThemeProvider(theme: theme) {
            CameraDemoContent(theme_mode: theme_mode)
        }
    }
}

#[component]
fn CameraDemoContent(theme_mode: LocalSignal<ThemeMode>) -> impl View {
    let host = use_direct_host();
    let signals = CameraDemoSignals::use_init();
    let life = CameraLifetime::new();

    use_camera_lifecycle(&host, &signals, &life);

    let preview_table = {
        let s = signals.clone();
        table_effect(
            move || {
                (
                    s.session_id.get(),
                    s.fit_mode.get(),
                    s.mirror_mode.get(),
                    s.orientation_lock.get(),
                    s.sampling_mode.get(),
                )
            },
            |tx, node, &(cur_sid, fit, mirror, orient, sampling)| {
                tx.edit::<CameraPreviewTable>(node)
                    .session_id(cur_sid)
                    .fit(fit)
                    .mirror(mirror)
                    .orientation_lock(orient)
                    .sampling(sampling);
            },
        )
    };

    let s_perm_lbl = signals.clone();
    let s_perm_var = signals.clone();
    let s_therm_lbl = signals.clone();
    let s_therm_var = signals.clone();
    let s_perm_btn = signals.clone();
    let s_refresh = signals.clone();
    let s_no_hw = signals.clone();
    let s_hud_bg = signals.clone();
    let s_hud_lbl = signals.clone();
    let s_rec_when = signals.clone();
    let s_rec_text = signals.clone();
    let s_status = signals.clone();
    let s_event = signals.clone();
    let s_session = signals.clone();
    let s_effects = signals.clone();
    let s_optics = signals.clone();
    let s_devices = signals;

    let h_perm = host.clone();
    let h_refresh = host;
    let l_perm = life.clone();
    let l_session = life;

    let no_hw_banner = Show::new(
        move || s_no_hw.capabilities.get().is_some_and(|c| !c.has_camera),
        move || {
            view! {
                Card(
                    test_id: "cam-no-hardware-banner",
                    variant: CardVariant::Elevated,
                    padding: 12.0,
                    gap: 4.0,
                ) {
                    Text(
                        "No Virtual Camera Hardware Detected (e.g., iOS Simulator)",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .font_weight(700)
                                .color(theme.status.warning.text)
                        },
                    )
                    Text(
                        "Capabilities and permissions above are queried live from AVFoundation. Real live video preview, photo capture, and video recording run on macOS, physical iOS/Android devices, or Web browsers.",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .color(theme.text.secondary)
                                .overflow_wrap(OverflowWrap::BreakWord)
                        },
                    )
                }
            }
        },
    );

    let rec_hud_pill = Show::new(
        move || s_rec_when.is_recording.get(),
        move || {
            let s_txt = s_rec_text.clone();
            view! {
                Node(
                    test_id: "cam-rec-hud-pill",
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_bottom_px(10.0)
                        .inset_left_px(10.0)
                        .z_index(2)
                        .padding_xy(10.0, 5.0)
                        .radius(999.0)
                        .bg(ColorRgba::rgba(12, 16, 24, 212))
                        .border(1.0, ColorRgba::rgba(248, 113, 113, 160)),
                ) {
                    Text(
                        move || s_txt.recording_summary.get(),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .line_height_ratio(theme.typography.caption.line_height)
                                .color(ColorRgba::WHITE)
                        },
                    )
                }
            }
        },
    );

    view! {
        Node(
            test_id: "cam-demo-root",
            with: ScrollProps::new().axes(ScrollAxes::Vertical),
            style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(theme.surface.canvas)
            },
        ) {
            Node(
                style: move || {
                    let safe = use_trait::<SafeAreaInsets>();
                    let content_insets = EdgeInsets {
                        top: 16.0 + safe.top,
                        right: 14.0 + safe.right,
                        bottom: 24.0 + safe.bottom,
                        left: 14.0 + safe.left,
                    };
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .flex_shrink(0.0)
                        .padding_insets(content_insets)
                },
            ) {
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .max_width_px(920.0)
                        .flex_col()
                        .flex_shrink(0.0)
                        .gap(14.0),
                ) {
                    // Header bar
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::new().flex_col().gap(2.0)) {
                            Text(
                                "NV Camera Studio",
                                test_id: "cam-app-title",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.title.size)
                                        .line_height_ratio(theme.typography.title.line_height)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                },
                            )
                            Text(
                                "Direct-FFI Control Plane (0x0019) + nv.camera.preview",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .line_height_ratio(theme.typography.caption.line_height)
                                        .color(theme.text.tertiary)
                                },
                            )
                        }
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        ) {
                            Badge(
                                test_id: "cam-permission-badge",
                                label: move || {
                                    format!("Perm: {}", permission_label(s_perm_lbl.permission.get()))
                                },
                                variant: move || match s_perm_var.permission.get() {
                                    CameraPermissionState::Granted => BadgeVariant::Success,
                                    CameraPermissionState::Denied
                                    | CameraPermissionState::Restricted => BadgeVariant::Danger,
                                    CameraPermissionState::NotDetermined => BadgeVariant::Warning,
                                },
                            )
                            Badge(
                                test_id: "cam-thermal-badge",
                                label: move || {
                                    format!(
                                        "Thermal: {}",
                                        thermal_label(s_therm_lbl.thermal_state.get())
                                    )
                                },
                                variant: move || match s_therm_var.thermal_state.get() {
                                    CameraThermalState::Nominal => BadgeVariant::Neutral,
                                    CameraThermalState::Fair => BadgeVariant::Warning,
                                    CameraThermalState::Serious
                                    | CameraThermalState::Critical => BadgeVariant::Danger,
                                },
                            )
                            Button(
                                test_id: "cam-btn-theme-mode",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    let next = cycle_in_ring(theme_mode.peek(), &ThemeMode::ALL);
                                    theme_mode.set(next);
                                },
                            ) {
                                Text(move || format!("Theme: {}", theme_mode.get().label()))
                            }
                            Button(
                                test_id: "cam-btn-request-perm",
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    request_camera_permission(&h_perm, &s_perm_btn, &l_perm);
                                },
                            ) {
                                Text("Request Permission")
                            }
                            Button(
                                test_id: "cam-btn-refresh",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    if refresh_host_inventory(&h_refresh, &s_refresh) {
                                        s_refresh.set_status(
                                            "Refreshed host capabilities & camera devices",
                                        );
                                    } else {
                                        s_refresh.set_status("Direct camera host unavailable");
                                    }
                                },
                            ) {
                                Text("Refresh")
                            }
                        }
                    }

                    // Simulator / no-hardware notice
                    {no_hw_banner}

                    // Live camera preview viewport with HUD overlay badges
                    Node(
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .position_relative()
                                .width_pct(100.0)
                                .height_px(300.0)
                                .radius(14.0)
                                .overflow(Overflow::Hidden)
                                .bg(ColorRgba::rgba(10, 14, 22, 255))
                                .border(1.0, theme.border.default)
                        },
                    ) {
                        Node(
                            test_id: "cam-preview-surface",
                            aria: AriaProps::new().label("Live camera video preview"),
                            with: preview_table,
                            style: TypedStyle::new().width_pct(100.0).height_pct(100.0),
                        )

                        // Top-left live status HUD badge
                        Node(
                            test_id: "cam-hud-badge",
                            style: move || {
                                let recording = s_hud_bg.is_recording.get();
                                TypedStyle::new()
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
                                    .border(1.0, ColorRgba::rgba(255, 255, 255, 64))
                            },
                        ) {
                            Text(
                                move || {
                                    let cur_sid = s_hud_lbl.session_id.get();
                                    let recording = s_hud_lbl.is_recording.get();
                                    let paused = s_hud_lbl.stream_paused.get();
                                    let zoom = s_hud_lbl.zoom_factor.get();
                                    let active_dev_name = s_hud_lbl
                                        .active_device()
                                        .map_or_else(|| "No Device".to_owned(), |d| d.name);
                                    let hud_state = if cur_sid == 0 {
                                        "IDLE"
                                    } else if recording {
                                        "REC"
                                    } else if paused {
                                        "PAUSED"
                                    } else {
                                        "LIVE"
                                    };
                                    if cur_sid != 0 {
                                        format!(
                                            "{hud_state} · #{cur_sid} · {active_dev_name} · {zoom:.1}x"
                                        )
                                    } else {
                                        format!("{hud_state} · {active_dev_name} · {zoom:.1}x")
                                    }
                                },
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .line_height_ratio(theme.typography.caption.line_height)
                                        .font_weight(700)
                                        .color(ColorRgba::WHITE)
                                },
                            )
                        }

                        // Bottom-left live recording progress HUD pill when recording
                        {rec_hud_pill}
                    }

                    // Live status & OS telemetry event bar
                    Card(
                        test_id: "cam-status-bar",
                        variant: CardVariant::Elevated,
                        padding: 10.0,
                        gap: 4.0,
                    ) {
                        Text(
                            move || s_status.status_line.get(),
                            test_id: "cam-status-line",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.primary)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                            },
                        )
                        Text(
                            move || s_event.event_line.get(),
                            test_id: "cam-event-line",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .line_height_ratio(theme.typography.caption.line_height)
                                    .color(theme.text.secondary)
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                            },
                        )
                    }

                    SessionAndCaptureControls(signals: s_session, life: l_session)
                    VideoEffectsCard(signals: s_effects)
                    ProOpticsAndPreviewControls(signals: s_optics)
                    CapabilitiesAndDevicesCard(signals: s_devices)
                }
            }
        }
    }
}
