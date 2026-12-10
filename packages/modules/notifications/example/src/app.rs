//! Interactive `view!` UI for the standalone `nativeview-notifications` showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::{use_direct_event, use_direct_host};
use nativeview_notifications::{
    EVENT_CLICKED, EVENT_DISMISSED, EVENT_PUSH_RECEIVED, EVENT_PUSH_TOKEN_CHANGED,
    ForegroundPresentation, NV_MOD_NOTIFICATIONS_SERVICE_ID, NotificationEvent,
    NotificationPermission,
};
use nativeview_reactive::{SharedSignal, SharedSignalHandle, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use crate::actions::{
    trigger_badge, trigger_cancel, trigger_cancel_all, trigger_delete_channel, trigger_poll,
    trigger_post, trigger_presentation, trigger_refresh, trigger_register_push,
    trigger_request_permission, trigger_unregister_push, trigger_upsert_channel,
};
use crate::state::{
    NOTIFICATION_PRESETS, NotificationsSnapshot, capabilities_summary, permission_label,
};

type Snap = SharedSignalHandle<NotificationsSnapshot>;

fn button(
    test_id: &'static str,
    label: &'static str,
    variant: ButtonVariant,
    on_press: impl Fn() + 'static,
) -> AnyView {
    AnyView::new(view! {
        Button(test_id: test_id, size: ButtonSize::Sm, variant: variant, on_press: move |()| on_press()) {
            Text(label)
        }
    })
}

fn readout(
    test_id: &'static str,
    snap: &Snap,
    text: fn(&NotificationsSnapshot) -> String,
) -> AnyView {
    let snap = snap.clone();
    AnyView::new(view! {
        Text(
            move || snap.with(text),
            test_id: test_id,
            style: move || TypedStyle::new().color(use_theme().text.secondary).font_size(12.0),
        )
    })
}

fn card(test_id: &'static str, title: &'static str, mut children: Vec<AnyView>) -> AnyView {
    children.insert(0, AnyView::new(view! {
        Text(title, style: move || TypedStyle::new().color(use_theme().text.primary).font_size(13.0))
    }));
    AnyView::new(view! {
        Node(
            test_id: test_id,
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
            {children}
        }
    })
}

fn row(children: Vec<AnyView>) -> AnyView {
    AnyView::new(view! {
        Node(style: TypedStyle::row().width_pct(100.0).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
            {children}
        }
    })
}

/// Subscribes to the notification push events: taps, replies, dismissals, and pushes wake a
/// `poll_events` / `poll_push_messages` drain (so each record is logged once); token changes
/// update the push readout.
fn subscribe_events(host: &nativeview_app::DirectHostHandle, snap: &Snap) {
    for event_id in [EVENT_CLICKED, EVENT_DISMISSED, EVENT_PUSH_RECEIVED] {
        let (host, snap) = (host.clone(), snap.clone());
        use_direct_event(NV_MOD_NOTIFICATIONS_SERVICE_ID, event_id, move |_| {
            trigger_poll(&host, &snap)
        });
    }
    let snap = snap.clone();
    use_direct_event(
        NV_MOD_NOTIFICATIONS_SERVICE_ID,
        EVENT_PUSH_TOKEN_CHANGED,
        move |payload| {
            if let Some(NotificationEvent::PushTokenChanged(reg)) =
                NotificationEvent::read_direct(EVENT_PUSH_TOKEN_CHANGED, payload)
            {
                snap.with_mut(|cur| cur.registration = Some(reg));
            }
        },
    );
}

/// Root component exercising the Notifications v2 Direct-FFI surface: capabilities, permission,
/// immediate and scheduled delivery with actions / inline reply / deep links / metadata, a channel,
/// the app badge, foreground presentation, push registration, and the event log.
#[component]
pub fn NotificationsShowcaseApp() -> impl View {
    let host = use_direct_host();
    let shared = SharedSignal::new(NotificationsSnapshot::default());
    let snap = shared.subscribe();
    subscribe_events(&host, &snap);
    let (host_bind, snap_bind) = (host.clone(), snap.clone());
    create_effect(move || {
        // Load capabilities, permission, push state, lists, and queued events whenever a host binds.
        if host_bind.is_bound() {
            untrack(|| trigger_refresh(&host_bind, &snap_bind));
        }
    });

    macro_rules! act {
        ($test_id:literal, $label:literal, $variant:expr, |$h:ident, $s:ident, $sh:ident| $body:expr) => {{
            let ($h, $s, $sh) = (host.clone(), snap.clone(), shared.clone());
            let _ = &$sh;
            button($test_id, $label, $variant, move || $body)
        }};
    }

    let presets: Vec<AnyView> = NOTIFICATION_PRESETS
        .into_iter()
        .map(|preset| {
            let (host, snap) = (host.clone(), snap.clone());
            button(
                preset.test_id,
                preset.button_label,
                ButtonVariant::Secondary,
                move || {
                    trigger_post(&host, &snap, (preset.build)());
                },
            )
        })
        .collect();

    let authorization = card(
        "card-authorization",
        "Capabilities & permission",
        vec![
            readout("notifications-capabilities", &snap, |s| {
                s.capabilities
                    .as_ref()
                    .map_or_else(|| "Capabilities: unknown".to_owned(), capabilities_summary)
            }),
            row(vec![
                act!(
                    "action-refresh",
                    "Refresh",
                    ButtonVariant::Outline,
                    |h, s, _sh| trigger_refresh(&h, &s)
                ),
                act!(
                    "action-request-permission",
                    "Request permission",
                    ButtonVariant::Primary,
                    |h, s, sh| {
                        trigger_request_permission(&h, &s, &sh);
                    }
                ),
            ]),
        ],
    );

    let delivery = card(
        "card-delivery",
        "Send & schedule",
        vec![
            row(presets),
            readout(
                "notifications-pending-readout",
                &snap,
                NotificationsSnapshot::pending_summary,
            ),
            readout(
                "notifications-delivered-readout",
                &snap,
                NotificationsSnapshot::delivered_summary,
            ),
            row(vec![
                act!(
                    "action-cancel-reminder",
                    "Cancel reminder",
                    ButtonVariant::Outline,
                    |h, s, _sh| {
                        trigger_cancel(&h, &s, "reminder-standup");
                    }
                ),
                act!(
                    "action-cancel-all",
                    "Cancel all",
                    ButtonVariant::Destructive,
                    |h, s, _sh| trigger_cancel_all(&h, &s)
                ),
            ]),
        ],
    );

    let settings = card(
        "card-settings",
        "Channel, badge, foreground & push",
        vec![
            readout(
                "notifications-settings-readout",
                &snap,
                NotificationsSnapshot::settings_summary,
            ),
            row(vec![
                act!(
                    "action-create-channel",
                    "Create channel",
                    ButtonVariant::Outline,
                    |h, s, _sh| {
                        trigger_upsert_channel(&h, &s);
                    }
                ),
                act!(
                    "action-delete-channel",
                    "Delete channel",
                    ButtonVariant::Ghost,
                    |h, s, _sh| {
                        trigger_delete_channel(&h, &s);
                    }
                ),
                act!(
                    "action-badge-5",
                    "Badge 5",
                    ButtonVariant::Outline,
                    |h, s, _sh| trigger_badge(&h, &s, Some(5))
                ),
                act!(
                    "action-badge-clear",
                    "Clear badge",
                    ButtonVariant::Ghost,
                    |h, s, _sh| trigger_badge(&h, &s, None)
                ),
                act!(
                    "action-foreground-quiet",
                    "Quiet in foreground",
                    ButtonVariant::Outline,
                    |h, s, _sh| {
                        trigger_presentation(&h, &s, ForegroundPresentation::silent_banner());
                    }
                ),
                act!(
                    "action-foreground-all",
                    "Show all in foreground",
                    ButtonVariant::Ghost,
                    |h, s, _sh| {
                        trigger_presentation(&h, &s, ForegroundPresentation::all());
                    }
                ),
            ]),
            readout(
                "notifications-push-readout",
                &snap,
                NotificationsSnapshot::push_summary,
            ),
            row(vec![
                act!(
                    "action-register-push",
                    "Register push",
                    ButtonVariant::Outline,
                    |h, s, sh| {
                        trigger_register_push(&h, &s, &sh);
                    }
                ),
                act!(
                    "action-unregister-push",
                    "Unregister",
                    ButtonVariant::Ghost,
                    |h, s, sh| {
                        trigger_unregister_push(&h, &s, &sh);
                    }
                ),
            ]),
        ],
    );

    let log_snap = snap.clone();
    let events = card(
        "notifications-inspector-card",
        "Event log",
        vec![
            row(vec![act!(
                "action-poll-events",
                "Poll events",
                ButtonVariant::Secondary,
                |h, s, _sh| {
                    trigger_poll(&h, &s);
                }
            )]),
            AnyView::new(view! {
                Text(
                    move || log_snap.with(|s| if s.event_log.is_empty() {
                        "No events yet: tap a notification, an action, or reply inline.".to_owned()
                    } else {
                        s.event_log.join("\n")
                    }),
                    test_id: "notifications-events-readout",
                    style: move || TypedStyle::new().color(use_theme().text.primary).font_size(12.0),
                )
            }),
            readout("notifications-status-readout", &snap, |s| {
                match s.last_error.as_deref() {
                    Some(err) => format!("Status: {err}"),
                    None => "Status: OK".to_owned(),
                }
            }),
        ],
    );

    let (snap_perm_var, snap_perm_lbl, snap_op_var, snap_op_lbl) =
        (snap.clone(), snap.clone(), snap.clone(), snap.clone());
    let (snap_count, snap_events) = (snap.clone(), snap.clone());
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "notifications-showcase-root",
                style: move || {
                    TypedStyle::col().width_pct(100.0).max_width_px(760.0).padding(16.0).gap(12.0)
                        .bg(use_theme().surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row().width_pct(100.0).align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(8.0),
                ) {
                    Text(
                        "NativeView Notifications",
                        style: move || TypedStyle::new().color(use_theme().text.primary).font_size(18.0),
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Badge(
                            test_id: "badge-permission",
                            variant: move || snap_perm_var.with(|s| match s.permission {
                                NotificationPermission::Granted | NotificationPermission::Provisional => BadgeVariant::Success,
                                NotificationPermission::Denied => BadgeVariant::Warning,
                                NotificationPermission::NotDetermined => BadgeVariant::Neutral,
                            }),
                            label: move || snap_perm_lbl.with(|s| permission_label(s.permission).to_owned()),
                        )
                        Badge(
                            test_id: "badge-active-count",
                            variant: BadgeVariant::Accent,
                            label: move || snap_count.with(|s| format!("Delivered: {}", s.delivered.len())),
                        )
                        Badge(
                            test_id: "badge-events-count",
                            variant: BadgeVariant::Neutral,
                            label: move || snap_events.with(|s| format!("Events: {}", s.event_log.len())),
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || if snap_op_var.with(|s| s.last_error.is_some()) {
                                BadgeVariant::Warning
                            } else {
                                BadgeVariant::Neutral
                            },
                            label: move || snap_op_lbl.with(|s| s.last_op.clone()),
                        )
                    }
                }
                {authorization}
                {delivery}
                {settings}
                {events}
            }
        }
    }
}
