# `nativeview-notifications`

Cross-platform native OS notifications capability module for Native View Engine.

## Platform Backends

| Platform | Implementation |
| :--- | :--- |
| macOS 10.14+ / iOS 10+ | `UNUserNotificationCenter` (`UserNotifications.framework`) with automatic unbundled-process detection |
| Linux | Pure C11 GIO D-Bus core (no `libnotify`, no GTK): `org.freedesktop.Notifications` on desktops, the XDG notification portal inside Flatpak/Snap, in-process schedules, launcher badges, and UnifiedPush |
| Windows 10/11 | Pure C11 core. After `configure_windows_toasts`: WinRT toasts through `ToastNotificationManager` (raw ABI, `combase.dll` loaded at runtime, no Windows App SDK) with action buttons, an inline reply box, a hero image, one-shot schedules, Action Center history, and a COM activator for click/reply events; badges and WNS for packaged (MSIX) apps. Before that, or if WinRT is unavailable: `Shell_NotifyIconW` balloons (one at a time, no actions, no schedules) |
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

## Windows Toasts

`NativeNotifications` starts in balloon mode, which needs no registration and works in any
executable. Call `configure_windows_toasts` once at startup to switch to toasts:

```rust,ignore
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

For unpackaged apps this writes `HKCU\Software\Classes\AppUserModelId\<aumid>` (`DisplayName`,
`IconUri`, `CustomActivator`) and `HKCU\Software\Classes\CLSID\<clsid>\LocalServer32`, so a toast
clicked in Action Center after the app exited relaunches it with `-Embedding`. No Start Menu
shortcut is created. `unregister_windows_toasts` deletes both keys. Packaged apps use their package
identity; set `activator_clsid` to the manifest's `ToastNotificationActivation` CLSID.

Windows-specific behavior:

- Inline replies: every `TextInput` action shares one reply box; its text arrives as
  `NotificationEventKind::Replied` with `reply_text`.
- Schedules are one-shot. `DelaySeconds`, `UnixTimestampMs`, and the next local occurrence of
  `CalendarDaily` / `CalendarWeekly` are supported; `repeats: true` returns `Unsupported`.
- Attachments: the first `Image` attachment with a `file://` URI is shown as the hero image.
- `Critical` urgency uses the `urgent` toast scenario on Windows 11 22H2 and later.
- `url` and `data` are carried in the activation arguments, so they come back with every click,
  including after a relaunch.
- Channels and foreground presentation policies do not exist on Windows (`Unsupported`).

## Linux

`NativeNotifications` talks to the session bus directly; no `libnotify` or GTK is linked.

- **Backend.** Classic desktops use `org.freedesktop.Notifications`. Inside Flatpak or Snap the XDG
  portal (`org.freedesktop.portal.Notification`) is used. Each falls back to the other when the
  preferred service is missing; set `NV_NOTIFICATIONS_BACKEND=portal` or `=freedesktop` to force
  one. `capabilities().supports_sandboxed_portal` reports which one is active.
- **Clicks.** Body clicks and action buttons arrive as `Clicked` with `action_id`, `action_index`,
  `url`, and `data`. `Dismissed` is reported only when the user closes a notification on a
  `org.freedesktop.Notifications` server; expiry and `cancel_notification` are not dismissals, and
  the portal has no close signal. `TextInput` actions are shown as plain buttons
  (`supports_inline_reply` is `false`).
- **Schedules.** All trigger kinds, one-shot and repeating, are kept in memory by the running
  process and fire on its notification thread. They do not survive a restart: re-schedule at
  startup. `list_pending` returns each schedule's next fire time. Calendar triggers follow local
  wall time across DST changes.
- **Attachments.** The first `file://` image attachment is shown (freedesktop `image-path` hint, or
  an inline portal icon up to 4 MiB). `asset://` and `https://` attachments are ignored.
- **Badges and desktop entry.** `set_badge_count` and `badge` emit
  `com.canonical.Unity.LauncherEntry` (Dash to Dock, KDE Plasma, Unity). They need a desktop entry,
  found from `$FLATPAK_ID`, `$GIO_LAUNCHED_DESKTOP_FILE`, the default `GApplication` id, or the
  program name (`g_set_prgname`) when a matching `.desktop` file exists. The same id is sent as the
  `desktop-entry` hint.
- **Remote push (UnifiedPush).** When a distributor (`org.unifiedpush.Distributor.*`, for example
  ntfy or KUnifiedPush) is on the session bus, `register_push` returns its endpoint URL in
  `PushRegistration::token` (`PushTransportKind::UnifiedPush`). `vapid_public_key` is forwarded to
  the distributor. The registration is stored under
  `$XDG_DATA_HOME/nativeview/unifiedpush/<app-id>.state` and the same token is reused after a
  restart. Messages arrive as `push_received`: UTF-8 payloads as `body`, binary (for example RFC 8291
  encrypted) payloads base64-encoded with `data` entry `encoding=base64`; decryption is up to the
  app. Messages are received while the app runs and has called `register_push` (call it at every
  startup). Without a distributor, push calls return `Unsupported`.
- Channels and foreground presentation policies do not exist on Linux (`Unsupported`).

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
