//! Interactive `view!` UI for the standalone `nativeview-notifications` showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::use_direct_host;
use nativeview_notifications::NotificationPermission;
use nativeview_reactive::SharedSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::actions::{
    trigger_cancel_all, trigger_cancel_last, trigger_check_permission, trigger_poll_events,
    trigger_post_notification, trigger_request_permission,
};
use crate::state::{permission_label, NotificationsSnapshot, NOTIFICATION_PRESETS};

/// Root interactive `view!` component exercising `DirectNotificationsClient` permissions,
/// normal/critical/silent/action notification delivery, cancellation, and polled click/dismiss events.
#[component]
pub fn NotificationsShowcaseApp() -> impl View {
    let host = use_direct_host();
    let shared_snap = SharedSignal::new(NotificationsSnapshot::default());
    let snap = shared_snap.subscribe();

    let preset_buttons: Vec<AnyView> = NOTIFICATION_PRESETS
        .into_iter()
        .map(|preset| {
            let host = host.clone();
            let snap = snap.clone();
            let variant = if preset.test_id == "preset-critical" {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            };
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: variant,
                    on_press: move |()| {
                        trigger_post_notification(
                            &host,
                            &snap,
                            preset.to_request(),
                            preset.button_label,
                        );
                    },
                ) {
                    Text(preset.button_label)
                }
            })
        })
        .collect();

    let host_check = host.clone();
    let snap_check = snap.clone();
    let host_req = host.clone();
    let snap_req = snap.clone();
    let shared_req = shared_snap.clone();
    let host_cancel_last = host.clone();
    let snap_cancel_last = snap.clone();
    let host_cancel_all = host.clone();
    let snap_cancel_all = snap.clone();
    let host_poll = host.clone();
    let snap_poll = snap.clone();

    let snap_perm_var = snap.clone();
    let snap_perm_lbl = snap.clone();
    let snap_active_lbl = snap.clone();
    let snap_events_lbl = snap.clone();
    let snap_op_var = snap.clone();
    let snap_op_lbl = snap.clone();
    let snap_active_readout = snap.clone();
    let snap_delivered_readout = snap.clone();
    let snap_events_readout = snap.clone();
    let snap_status_readout = snap.clone();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "notifications-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(740.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Notifications Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-permission",
                            variant: move || {
                                snap_perm_var.with(|s| match s.permission {
                                    NotificationPermission::Granted
                                    | NotificationPermission::Provisional => BadgeVariant::Success,
                                    NotificationPermission::Denied => BadgeVariant::Warning,
                                    NotificationPermission::NotDetermined => BadgeVariant::Neutral,
                                })
                            },
                            label: move || {
                                snap_perm_lbl.with(|s| permission_label(s.permission).to_owned())
                            },
                        )
                        Badge(
                            test_id: "badge-active-count",
                            variant: BadgeVariant::Accent,
                            label: move || {
                                snap_active_lbl.with(|s| format!("Active: {}", s.active_ids.len()))
                            },
                        )
                        Badge(
                            test_id: "badge-events-count",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                snap_events_lbl
                                    .with(|s| format!("Events: {}", s.polled_events.len()))
                            },
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if snap_op_var.with(|s| s.last_error.is_some()) {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || snap_op_lbl.with(|s| s.last_op.clone()),
                        )
                    }
                }

                Text(
                    "Direct-FFI nativeview-notifications: check/request permission, post normal/critical/silent/action notifications, cancel one or all, and inspect polled click/dismiss events.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Authorization & Delivery Presets",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-check-permission",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| trigger_check_permission(&host_check, &snap_check),
                        ) {
                            Text("Check Permission")
                        }
                        Button(
                            test_id: "action-request-permission",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                trigger_request_permission(&host_req, &snap_req, &shared_req);
                            },
                        ) {
                            Text("Request Permission")
                        }
                        {preset_buttons}
                    }
                }

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Lifecycle & Polled Interaction Events",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-poll-events",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| trigger_poll_events(&host_poll, &snap_poll),
                        ) {
                            Text("Poll Events")
                        }
                        Button(
                            test_id: "action-cancel-last",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                trigger_cancel_last(&host_cancel_last, &snap_cancel_last);
                            },
                        ) {
                            Text("Cancel Last")
                        }
                        Button(
                            test_id: "action-cancel-all",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| {
                                trigger_cancel_all(&host_cancel_all, &snap_cancel_all);
                            },
                        ) {
                            Text("Cancel All")
                        }
                    }
                }

                Node(
                    test_id: "notifications-inspector-card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Text(
                        "Live Notifications Inspector",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(14.0)
                        },
                    )
                    Text(
                        move || snap_active_readout.with(NotificationsSnapshot::active_summary),
                        test_id: "notifications-active-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            snap_delivered_readout.with(|s| {
                                format!(
                                    "Delivered Total: {} (Last: {})",
                                    s.delivered_count,
                                    s.last_delivered_id.as_deref().unwrap_or("none")
                                )
                            })
                        },
                        test_id: "notifications-delivered-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || snap_events_readout.with(NotificationsSnapshot::events_summary),
                        test_id: "notifications-events-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            snap_status_readout.with(|s| match s.last_error.as_deref() {
                                Some(err) => format!("Status: {err}"),
                                None => "Status: OK".to_owned(),
                            })
                        },
                        test_id: "notifications-status-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                        },
                    )
                }
            }
        }
    }
}
