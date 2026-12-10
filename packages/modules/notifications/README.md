# `nativeview-notifications`

Cross-platform native OS notifications capability module for Native View Engine.

## Platform Backends

| Platform | Implementation |
| :--- | :--- |
| macOS 10.14+ / iOS 10+ | `UNUserNotificationCenter` (`UserNotifications.framework`) with automatic unbundled-process detection |
| Linux | Pure C11 `org.freedesktop.Notifications` D-Bus client over `GIO` on a dedicated `GMainLoop` thread (zero `libnotify`, zero GTK3) |
| Windows | Pure C11 Win32 `Shell_NotifyIconW` (`NIF_INFO`) over a hidden message window (no MSIX package identity required; displays one balloon at a time and does not render `actions` buttons) |
| Android | Pure `NotificationManager` / `NotificationChannel` (API 26+) / `Notification.Builder` Java host with `POST_NOTIFICATIONS` permission support (zero AndroidX) |
| Web | Browser `Notification` Web API leaf (`nativeview-notifications-web`) |
| Headless / Tests | Deterministic `MemoryNotifications` backend |

## Quick Start

```rust
use nativeview_notifications::{
    MemoryNotifications, NotificationAction, NotificationEvent, NotificationPermission,
    NotificationRequest, NotificationUrgency, NotificationsBackend,
};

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
    }]
);
```

## Feature Flags

- `spec` (default): Direct-FFI specification types, `NotificationsBackend`, `DirectNotificationsClient`,
  `NotificationsRules`, `MemoryNotifications`, and `NotificationEvent`.
- `native`: Compiles and links the OS-native notification core (`NativeNotifications`) on macOS/iOS,
  Linux, and Windows. Leave disabled in dynamically loaded app dylibs so only the host process links
  OS frameworks.
