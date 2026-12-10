<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-notifications`

[![crates.io](https://img.shields.io/crates/v/nativeview-notifications.svg)](https://crates.io/crates/nativeview-notifications)
[![docs.rs](https://docs.rs/nativeview-notifications/badge.svg)](https://docs.rs/nativeview-notifications)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/notifications) · [API Reference](https://docs.rs/nativeview-notifications) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/notifications)

Local and remote OS notifications for Native View Engine: scheduling, action buttons, inline
replies, attachments, channels, badges, deep links, and push on Apple, Android, Web, Windows, and
Linux.

The module docs (`packages/modules/notifications/docs/`) cover per-platform setup, scheduling,
interactive notifications, routing taps through `nativeview-router`, remote push (including the
iOS Notification Service Extension), and testing. This page summarizes the crate and the
platform-specific behavior.

## Platform backends

| Platform | Implementation |
| :--- | :--- |
| macOS 13+ / iOS 16+ | `UNUserNotificationCenter`: scheduling, actions and inline replies, attachments, badge, foreground policy, APNs push, and the `NativeViewNotificationsExtensionApple` Notification Service Extension library |
| Android | `NotificationManager` / `NotificationChannel` host with `RemoteInput` replies, `AlarmManager` schedules, and a pluggable push transport (no AndroidX or Firebase dependency; FCM in the optional `android-fcm` library) |
| Web | `nativeview-notifications-web`: Service Worker `showNotification` (actions, images) or `new Notification(...)`, Web Push (VAPID), the Badging API, and schedules that run while the page is open |
| Windows 10/11 | WinRT toasts after `configure_windows_toasts` (actions, inline reply, hero image, one-shot schedules, Action Center history; badges and WNS for packaged apps); `Shell_NotifyIconW` balloons before that |
| Linux | C11 GIO D-Bus core (no `libnotify`, no GTK): `org.freedesktop.Notifications`, or the XDG notification portal inside Flatpak/Snap; in-process schedules, launcher badges, and UnifiedPush |
| Flutter | `nativeview_notifications_flutter` plugin over the Apple and Android hosts (iOS, macOS, Android) |
| Tests | [`MemoryNotifications`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=MemoryNotifications) |

## Quick start

This runs against the in-memory backend used in tests. In an app, call the same methods on the
[`DirectNotificationsClient`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=DirectNotificationsClient) you get from the host.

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
        foreground: true,
    }]
);
```

## Feature flags

- `spec` (default): request types, [`NotificationsBackend`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsBackend) / [`NotificationsAsyncBackend`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsAsyncBackend),
  [`DirectNotificationsClient`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=DirectNotificationsClient), [`NotificationsRules`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationsRules), [`MemoryNotifications`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=MemoryNotifications), and
  [`NotificationEvent`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=NotificationEvent). Links no OS framework.
- `native`: compiles and links the OS notification core (`NativeNotifications`) on macOS/iOS,
  Linux, and Windows. Enable it only in host binaries, not in dynamically loaded app libraries.

## Platform notes

### Apple

- `DelaySeconds` and `UnixTimestampMs` map to `UNTimeIntervalNotificationTrigger` (a timestamp
  keeps millisecond precision; one already in the past is delivered immediately); `CalendarDaily`
  and `CalendarWeekly` map to `UNCalendarNotificationTrigger`.
- Attachments are local `file://` images (10 MB), audio (5 MB), and video (50 MB); the file is
  copied, never moved. Remote media belongs in the Notification Service Extension.
- Channels do not exist (`Unsupported`). Without an app bundle (`cargo test`, `swift test`), OS
  calls return `Unsupported`.
- Remote push needs the app delegate's APNs callbacks forwarded to `NvApplePushDelegateBridge`
  (Swift) or `apple_push` (Rust); call `install()` from `didFinishLaunching` so the tap that
  launched the app is kept.

### Android

Create `AndroidNotificationsHost` (artifact `nativeview-notifications-android`) in the launch
Activity and forward its intents and the permission result (`POST_NOTIFICATIONS` on Android 13+):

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

override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    host.onRequestPermissionsResult(requestCode, permissions, grantResults)
}
```

- Body taps and `foreground = true` actions open the launch Activity; background actions,
  `RemoteInput` replies, and dismissals are handled by a broadcast receiver.
- Channels (API 26+) map to `NotificationChannel`; posting to an unknown `channel_id` fails with
  `NotFound`. Schedules use `AlarmManager`, are stored in the app's files directory, and survive
  reboots; `exact = true` needs `SCHEDULE_EXACT_ALARM` or `USE_EXACT_ALARM`.
- The first `file://` (inside app storage) or `asset://` image is shown as a large picture.
  Badges are `Notification.number` on notifications posted afterwards.
- Remote push goes through a `PushTokenProvider`; `FcmPushTokenProvider.install()` from
  `nativeview-notifications-android-fcm` adds Firebase Cloud Messaging.

### Web

See `nativeview-notifications-web`: action buttons, images, and Web Push need its Service Worker;
schedules run only while the page is open; channels and inline replies are `Unsupported`.

### Windows

`NativeNotifications` starts with tray balloons (one at a time, no actions, no schedules). Call
`configure_windows_toasts` once at startup to switch to toasts:

```rust
use nativeview_notifications::{NativeNotifications, NotificationsBackend, WindowsToastConfig};

let notifications = NativeNotifications::new();
notifications.configure_windows_toasts(&WindowsToastConfig {
    aumid: "Acme.Mail".into(),
    display_name: "Acme Mail".into(),
    icon_path: String::new(),
    // A GUID your app owns; Windows activates it for clicks, buttons, and replies.
    activator_clsid: "{5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D90}".into(),
})?;
assert!(notifications.capabilities()?.supports_action_buttons);
```

- Unpackaged apps get `HKCU` `AppUserModelId` and `CLSID\...\LocalServer32` registrations, so a
  toast clicked after the app exited relaunches it with `-Embedding`;
  `unregister_windows_toasts` removes them. Packaged apps use their package identity.
- Schedules are one-shot (`repeats: true` returns `Unsupported`). The first local-drive
  `file:///C:/...` image becomes the hero image. `url` and `data` travel in the activation
  arguments, limited to 5 KiB.
- Badges and WNS need a packaged (MSIX) app: `register_push` returns the channel URI, and raw
  WNS notifications arrive as `push_received` while the app runs. Channels and foreground
  policies do not exist.

### Linux

- Uses `org.freedesktop.Notifications`, or the XDG portal inside Flatpak or Snap, each falling
  back to the other; `NV_NOTIFICATIONS_BACKEND=portal` or `=freedesktop` forces one.
- `Dismissed` is reported only by `org.freedesktop.Notifications` servers when the user closes a
  notification. `TextInput` actions are inline reply fields on XDG portals (version 2) that list
  the `im.reply-with-text` button purpose (`supports_inline_reply`), and plain buttons elsewhere.
- Schedules (all trigger kinds) live in the running process and are lost on exit: schedule again
  at startup.
- Launcher badges (`com.canonical.Unity.LauncherEntry`) need a `.desktop` file matching the
  application id. With a UnifiedPush distributor on the session bus, `register_push` returns its
  endpoint and messages arrive as `push_received` while the app runs.

### Flutter

- `nativeview_notifications_flutter` runs the Apple and Android hosts on iOS, macOS, and
  Android. iOS forwards APNs callbacks automatically; a macOS `FlutterAppDelegate` forwards them
  to the `NvNotificationsFlutterPlugin` class methods (`didRegisterForRemoteNotifications`,
  `didFailToRegisterForRemoteNotifications`, `didReceiveRemoteNotification`).
- `DartNotificationsHost.attachEventSink` forwards live `clicked`, `dismissed`,
  `pushTokenChanged`, and `pushReceived` events into the runtime's Direct-FFI event sink.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
