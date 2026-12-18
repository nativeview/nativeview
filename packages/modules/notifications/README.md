<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-notifications`

[![crates.io](https://img.shields.io/crates/v/nativeview-notifications.svg)](https://crates.io/crates/nativeview-notifications)
[![docs.rs](https://docs.rs/nativeview-notifications/badge.svg)](https://docs.rs/nativeview-notifications)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/notifications) · [API Reference](https://docs.rs/nativeview-notifications) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/notifications)

Local, live, and remote OS notifications for Native View Engine: scheduling, live progress and
timer updates, action buttons, inline replies, attachments, channels, badges, deep links, and
remote push across iOS, macOS, Android, Web, Windows, and Linux.

Use this crate for local alerts, scheduled reminders, interactive notification actions, app
badges, and push registrations. Pair it with `nativeview-router` for routing notification taps
into screens, or `nativeview-linking` for incoming app URLs outside notifications.

## Quickstart

This runs against [`MemoryNotifications`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=MemoryNotifications) with zero OS prompts. In a live app, call the same
[`NotificationsBackend`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsBackend) and [`NotificationsAsyncBackend`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsAsyncBackend) methods on the
[`DirectNotificationsClient`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=DirectNotificationsClient) obtained from the host.

```rust
use nativeview_notifications::{
    MemoryNotifications, NotificationAction, NotificationEvent, NotificationPermission,
    NotificationRequest, NotificationUrgency, NotificationsBackend,
};

fn main() {
    let host = MemoryNotifications::with_permission(NotificationPermission::Granted);

    host.schedule_or_show(
        NotificationRequest::new("sync-1", "Sync complete")
            .body("12 files updated")
            .subtitle("Workspace")
            .tag("sync")
            .urgency(NotificationUrgency::Normal)
            .url("myapp://sync/1")
            .action(NotificationAction::button("open", "Open"))
            .action(NotificationAction::button("dismiss", "Dismiss")),
    )
    .expect("schedule notification");

    host.simulate_click("sync-1", Some(0)).expect("click");

    let events: Vec<NotificationEvent> = host
        .poll_events()
        .expect("poll")
        .into_iter()
        .map(NotificationEvent::from)
        .collect();

    assert_eq!(
        events,
        vec![NotificationEvent::Clicked {
            id: "sync-1".to_owned(),
            action_id: Some("open".to_owned()),
            action_index: Some(0),
            url: Some("myapp://sync/1".to_owned()),
            data: Vec::new(),
            is_remote: false,
            foreground: true,
        }]
    );
}
```

## Platform backends

| Platform | Implementation |
| :--- | :--- |
| macOS 13+ / iOS 16+ | `UNUserNotificationCenter`: scheduling, actions and inline replies, attachments, badge, foreground policy, APNs push, and the `NativeViewNotificationsExtensionApple` Notification Service Extension |
| Android | `NotificationManager` / `NotificationChannel` host with `RemoteInput` replies, `AlarmManager` schedules, and a pluggable `PushTokenProvider` (FCM in optional `nativeview-notifications-android-fcm`) |
| Web | `nativeview-notifications-web`: Service Worker `showNotification` (actions, images) or `new Notification(...)`, Web Push (VAPID), Badging API, and session-scoped schedules |
| Windows 10/11 | WinRT toasts after `configure_windows_toasts` (actions, inline reply, hero image, one-shot schedules, Action Center history; badges and WNS for packaged apps); `Shell_NotifyIconW` balloons before that |
| Linux | C11 GIO D-Bus core: `org.freedesktop.Notifications`, or the XDG notification portal inside Flatpak/Snap; in-process schedules, launcher badges, and UnifiedPush |
| Flutter | `nativeview_notifications_flutter` plugin over the Apple and Android hosts (iOS, macOS, Android) |
| Headless tests | [`MemoryNotifications`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=MemoryNotifications) |

## Feature flags

- `spec` (default): request types, [`NotificationsBackend`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsBackend) / [`NotificationsAsyncBackend`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsAsyncBackend),
  [`DirectNotificationsClient`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=DirectNotificationsClient), [`NotificationsRules`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsRules), [`MemoryNotifications`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=MemoryNotifications), and
  [`NotificationEvent`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationEvent). Links no OS framework.
- `native`: compiles and links the OS notification core (`NativeNotifications`) on macOS/iOS,
  Linux, and Windows. Enable it only in host binaries, not in dynamically loaded app libraries.

## Guides

Detailed per-platform setup, scheduling, interactive actions, `nativeview-router` deep links,
remote push (APNs, FCM, Web Push, WNS, UnifiedPush, iOS Notification Service Extension), and
testing guides live in `packages/modules/notifications/docs/` and at
<https://nativeview.org/docs/modules/notifications>.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
