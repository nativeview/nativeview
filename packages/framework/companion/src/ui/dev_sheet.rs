//! Host-isolated Dev Sheet view (`DevSheetApp`), running on a secondary host-owned
//! `SurfaceRuntime` so a hung, trapped, or hostile guest can never block exit or spoof
//! permissions.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_clipboard::{ClipboardBackend, DirectClipboardClient};
use nativeview_guest_wasm::{GuestLogLevel, TrustTier};
use nativeview_reactive::{use_shared_signal, LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, ScrollAxes};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, Col, Row,
};
use nativeview_view::{component, view, For, ScrollProps, Show, View};

use crate::controller::{CompanionCommand, CompanionController, CompanionMode};
use crate::storage::format_byte_size;
use crate::ui::{mono_text_style, muted_text_style, section_heading_style};

fn trust_badge(tier: TrustTier) -> (&'static str, BadgeVariant) {
    match tier {
        TrustTier::VerifiedOfficial => ("Verified Official", BadgeVariant::Success),
        TrustTier::ThirdPartyHttps => ("Third-Party HTTPS", BadgeVariant::Accent),
        TrustTier::LocalDev => ("Unverified Local", BadgeVariant::Warning),
    }
}

fn log_level_badge(level: GuestLogLevel) -> (&'static str, BadgeVariant) {
    match level {
        GuestLogLevel::Error => ("ERR", BadgeVariant::Danger),
        GuestLogLevel::Warn => ("WRN", BadgeVariant::Warning),
        GuestLogLevel::Info => ("INF", BadgeVariant::Accent),
        GuestLogLevel::Debug => ("DBG", BadgeVariant::Neutral),
    }
}

/// Secondary-surface host-isolated Dev Sheet showing active origin & trust badge, Reload,
/// Permissions, Copy Deep Link, live guest telemetry, `nv_host_log` console viewer, and Exit to
/// Companion Home.
#[component]
pub fn DevSheetApp(controller: Arc<CompanionController>) -> impl View {
    let host = use_direct_host();
    let rev = use_shared_signal(controller.state_revision());
    let refresh_tick = LocalSignal::new(0u64);
    let copy_feedback = LocalSignal::new(Option::<String>::None);

    let snap = {
        let ctrl = Arc::clone(&controller);
        Memo::new(move || {
            let _ = rev.get();
            let _ = refresh_tick.get();
            ctrl.dev_sheet_snapshot()
        })
    };

    let ctrl_reload = Arc::clone(&controller);
    let ctrl_perms = Arc::clone(&controller);
    let ctrl_home = Arc::clone(&controller);
    let ctrl_copy = Arc::clone(&controller);

    let copy_banner = Show::new(
        move || copy_feedback.get().is_some(),
        move || {
            view! {
                Text(
                    move || copy_feedback.get().unwrap_or_default(),
                    test_id: "devsheet-copy-feedback",
                    style: move || muted_text_style(&use_theme()),
                )
            }
        },
    );

    let empty_logs = Show::new(
        move || snap.with(|s| s.console_logs.is_empty()),
        move || {
            view! {
                Text(
                    "No guest log records captured.",
                    test_id: "devsheet-logs-empty",
                    style: move || muted_text_style(&use_theme()),
                )
            }
        },
    );

    let log_rows = For::new(
        move || {
            snap.with(|s| {
                s.console_logs
                    .iter()
                    .cloned()
                    .enumerate()
                    .collect::<Vec<_>>()
            })
        },
        |(idx, rec)| (*idx, rec.monotonic_ms),
        move |entry_sig| {
            view! {
                Row(
                    nv_style: TypedStyle::row()
                        .width_pct(100.0)
                        .gap(8.0)
                        .align(FlexAlign::Center),
                ) {
                    Badge(
                        label: move || log_level_badge(entry_sig.get().1.level).0,
                        variant: move || log_level_badge(entry_sig.get().1.level).1,
                        subtle: true,
                    )
                    Text(
                        move || {
                            let (_, rec) = entry_sig.get();
                            format!("[{}ms] {}", rec.monotonic_ms, rec.message)
                        },
                        style: move || mono_text_style(&use_theme()),
                    )
                }
            }
        },
    );

    view! {
        Node(
            test_id: "companion-devsheet-root",
            with: ScrollProps::new().axes(ScrollAxes::Vertical),
            style: move || {
                let theme = use_theme();
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .bg(theme.surface.canvas)
                    .padding(16.0)
                    .gap(16.0)
            },
        ) {
            // Mode & Trust Badge Header
            Row(
                nv_style: TypedStyle::row()
                    .width_pct(100.0)
                    .justify(FlexJustify::SpaceBetween)
                    .align(FlexAlign::Center)
                    .gap(8.0),
            ) {
                Col(nv_style: TypedStyle::col().flex_grow(1.0).gap(2.0)) {
                    Text(
                        move || {
                            snap.with(|s| match &s.mode {
                                CompanionMode::Launcher => "Companion Home".to_owned(),
                                CompanionMode::WasmGuest(g) => g.app_name.clone(),
                                CompanionMode::PairSession(p) => format!("Paired: {}", p.host),
                                CompanionMode::ErrorRecovery(e) => e.title.clone(),
                            })
                        },
                        test_id: "devsheet-title",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(18.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Text(
                        move || {
                            snap.with(|s| match &s.mode {
                                CompanionMode::Launcher => "Host launcher active".to_owned(),
                                CompanionMode::WasmGuest(g) => {
                                    format!("{} · route {}", g.canonical_origin, g.route)
                                }
                                CompanionMode::PairSession(p) => {
                                    format!("QUIC {} · WSS {}", p.quic_port, p.wss_port)
                                }
                                CompanionMode::ErrorRecovery(e) => e.detail.clone(),
                            })
                        },
                        test_id: "devsheet-subtitle",
                        style: move || muted_text_style(&use_theme()),
                    )
                }
                Badge(
                    label: move || {
                        snap.with(|s| match &s.mode {
                            CompanionMode::Launcher => "Launcher",
                            CompanionMode::WasmGuest(g) => trust_badge(g.trust_tier).0,
                            CompanionMode::PairSession(_) => {
                                if s.pair_connected {
                                    "Connected"
                                } else {
                                    "Reconnecting"
                                }
                            }
                            CompanionMode::ErrorRecovery(_) => "Recovery",
                        })
                    },
                    variant: move || {
                        snap.with(|s| match &s.mode {
                            CompanionMode::Launcher => BadgeVariant::Neutral,
                            CompanionMode::WasmGuest(g) => trust_badge(g.trust_tier).1,
                            CompanionMode::PairSession(_) => {
                                if s.pair_connected {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Warning
                                }
                            }
                            CompanionMode::ErrorRecovery(_) => BadgeVariant::Danger,
                        })
                    },
                    test_id: "devsheet-trust-badge",
                )
            }

            // Host-Isolated Action Controls
            Node(
                style: TypedStyle::row()
                    .width_pct(100.0)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(8.0),
            ) {
                Button(
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    test_id: "devsheet-reload-btn",
                    on_press: move |()| ctrl_reload.enqueue_command(CompanionCommand::Reload),
                ) {
                    "Reload App"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "devsheet-permissions-btn",
                    on_press: move |()| {
                        ctrl_perms.enqueue_command(CompanionCommand::OpenPermissions);
                    },
                ) {
                    "Open Permissions"
                }
                Button(
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    test_id: "devsheet-copy-link-btn",
                    on_press: move |()| {
                        let link = snap.with(|s| s.deep_link.clone());
                        if let Some(clip) = host.client::<DirectClipboardClient>() {
                            let _ = clip.write_text(&link);
                        }
                        ctrl_copy.set_last_copied_link(link.clone());
                        copy_feedback.set(Some(format!("Copied: {link}")));
                    },
                ) {
                    "Copy Deep Link"
                }
                Button(
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    test_id: "devsheet-refresh-btn",
                    on_press: move |()| refresh_tick.set(refresh_tick.get().saturating_add(1)),
                ) {
                    "Refresh"
                }
                Button(
                    variant: ButtonVariant::Destructive,
                    size: ButtonSize::Sm,
                    test_id: "devsheet-exit-home-btn",
                    on_press: move |()| ctrl_home.enqueue_command(CompanionCommand::GoHome),
                ) {
                    "Exit to Companion Home"
                }
            }

            { copy_banner }

            // Live Telemetry Card
            Card(variant: CardVariant::Elevated, padding: 14.0, gap: 8.0) {
                Text(
                    "Live Telemetry",
                    style: move || section_heading_style(&use_theme()),
                )
                Text(
                    move || {
                        snap.with(|s| {
                            format!(
                                "Guest RAM: {} / {}",
                                format_byte_size(s.memory_bytes as u64),
                                format_byte_size(s.max_memory_bytes as u64)
                            )
                        })
                    },
                    test_id: "devsheet-telemetry-ram",
                    style: move || mono_text_style(&use_theme()),
                )
                Text(
                    move || {
                        snap.with(|s| {
                            format!(
                                "Fuel last call: {} / {} (remaining {})",
                                s.fuel_used, s.fuel_budget, s.fuel_remaining
                            )
                        })
                    },
                    test_id: "devsheet-telemetry-fuel",
                    style: move || mono_text_style(&use_theme()),
                )
                Text(
                    move || {
                        snap.with(|s| {
                            format!(
                                "Frames published: {} · Wire RX {} · TX {}",
                                s.frame_count,
                                format_byte_size(s.wire_bytes_rx),
                                format_byte_size(s.wire_bytes_tx)
                            )
                        })
                    },
                    test_id: "devsheet-telemetry-wire",
                    style: move || muted_text_style(&use_theme()),
                )
            }

            // Console Log Viewer (nv_host_log ring buffer)
            Card(variant: CardVariant::Outlined, padding: 14.0, gap: 8.0) {
                Row(nv_style: TypedStyle::row().width_pct(100.0)) {
                    Text(
                        "Console Logs (nv_host_log)",
                        style: move || section_heading_style(&use_theme()),
                    )
                }
                {empty_logs}
                {log_rows}
            }
        }
    }
}
