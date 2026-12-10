# `nativeview-notifications`

Cross-platform native OS notifications capability module for Native View Engine.

## Platform Backends

| Platform | Implementation |
| :--- | :--- |
| macOS 10.14+ / iOS 10+ | `UNUserNotificationCenter` (`UserNotifications.framework`) with automatic unbundled-process detection |
| Linux | Pure C11 `org.freedesktop.Notifications` D-Bus client over `GIO` on a dedicated `GMainLoop` thread (zero `libnotify`, zero GTK3) |
| Windows | Pure C11 Win32 `Shell_NotifyIconW` (`NIF_INFO`) over a hidden message window (no MSIX package identity required; displays one balloon at a time and does not render `actions` buttons) |
| Android | `NotificationManager` / `NotificationChannel` / `Notification.Builder` host with `RemoteInput` replies, `AlarmManager` scheduling, and a pluggable push transport (no AndroidX or Firebase dependency; FCM in the optional `android-fcm` library) |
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

## Android

`AndroidNotificationsHost` (artifact `nativeview-notifications-android`) needs no AndroidX or
Google Play Services. Its manifest declares `POST_NOTIFICATIONS`, `RECEIVE_BOOT_COMPLETED`, and the
receivers below; nothing else is required from the app.

**Taps.** Body taps and `foreground = true` actions open the app's launch Activity directly.
Forward that Activity's intents so they produce `clicked` events (each tap is reported once, also
across `onCreate` + `onNewIntent`, recreation, and launches from Recents):

```kotlin
override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    host = AndroidNotificationsHost(applicationContext, activity = this)
    host.handleLaunchIntent(intent)
}

override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    host.handleLaunchIntent(intent)
}
```

`foreground = false` actions, `TextInput` replies (`android.app.RemoteInput`, reported as
`Replied` with `reply_text`), and dismissals are handled in the background by
`NotificationActionReceiver` without opening the app.

**Channels.** `upsert_channel` / `delete_channel` map to `NotificationChannel` and
`NotificationChannelGroup` (API 26+). After creation Android lets the app change a channel's name,
description, and group; importance, sound, and vibration then belong to the user. Requests without
`channel_id` use built-in channels chosen by `urgency` and `silent`.

**Scheduling.** Triggers use `AlarmManager` and are stored in
`filesDir/nv_scheduled_notifications.bin`, so they survive reboots and app updates
(`NotificationBootReceiver`). `exact = true` uses an exact alarm only when the app may schedule
one: on Android 12+ the app must declare `SCHEDULE_EXACT_ALARM` (granted by the user) or
`USE_EXACT_ALARM`. Otherwise the alarm is inexact and may be delayed by the OS.

**Attachments and badges.** The first `file://` or `asset://` image attachment is shown with
`BigPictureStyle`, decoded at most 1024 px on its longest edge. `https://` attachments are not
downloaded. Android launchers derive badges from notifications, so `set_badge_count` and
`badge` set `Notification.number` on notifications posted afterwards.

**Remote push.** Install a `PushTokenProvider` (FCM, UnifiedPush, or your own transport) with
`NativeNotificationsHost.setPushTokenProvider(...)`, and report token rotations and messages through
`NativeNotificationsHost.onPushTokenRefreshed(...)` / `onRemotePushReceived(...)`. For FCM add
`nativeview-notifications-android-fcm` and call `FcmPushTokenProvider.install()` in
`Application.onCreate`; its `NvFirebaseMessagingService` forwards tokens and messages. Messages with
a `notification` payload received in the foreground are shown through the host; data-only messages
are delivered silently as `push_received`.
