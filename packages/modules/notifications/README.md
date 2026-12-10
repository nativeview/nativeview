# `nativeview-notifications`

Local and remote OS notifications for Native View Engine: scheduling, action buttons, inline
replies, attachments, channels, badges, deep links, and push on Apple, Android, Web, Windows, and
Linux.

[Module Docs](https://nativeview.org/docs/modules/notifications) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/notifications)

The module docs cover setup per platform, scheduling, interactive notifications, routing taps
through `nativeview-router`, remote push, and testing. This README summarizes the API and the
platform-specific behavior.

## Platform Backends

| Platform | Implementation |
| :--- | :--- |
| macOS 13+ / iOS 16+ | `UNUserNotificationCenter` (`UserNotifications.framework`): scheduling, actions and inline replies, attachments, badge, foreground policy, APNs push, and a Notification Service Extension library (see [Apple](#apple-ios--macos)) |
| Linux | Pure C11 GIO D-Bus core (no `libnotify`, no GTK): `org.freedesktop.Notifications` on desktops, the XDG notification portal inside Flatpak/Snap, in-process schedules, launcher badges, and UnifiedPush |
| Windows 10/11 | Pure C11 core. After `configure_windows_toasts`: WinRT toasts through `ToastNotificationManager` (raw ABI, `combase.dll` loaded at runtime, no Windows App SDK) with action buttons, an inline reply box, a hero image, one-shot schedules, Action Center history, and a COM activator for click/reply events; badges and WNS for packaged (MSIX) apps. Before that, or if WinRT is unavailable: `Shell_NotifyIconW` balloons (one at a time, no actions, no schedules) |
| Android | `NotificationManager` / `NotificationChannel` / `Notification.Builder` host with `RemoteInput` replies, `AlarmManager` scheduling, and a pluggable push transport (no AndroidX or Firebase dependency; FCM in the optional `android-fcm` library) |
| Web | `nativeview-notifications-web`: Service Worker `showNotification` (actions, images) or `new Notification(...)`, Web Push (VAPID), the Badging API, and schedules that run while the page is open |
| Flutter | `nativeview_notifications_flutter` plugin over the Apple and Android hosts (iOS, macOS, Android) |
| Headless / Tests | Deterministic `MemoryNotifications` backend |

## Quick Start

This runs against the in-memory backend used in tests. In an app, call the same methods on the
`DirectNotificationsClient` you get from the host (see the module docs).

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
shortcut is created. `unregister_windows_toasts(Some(&config))` deletes both keys, also from an
uninstaller that never configured toasts (`None` removes the active registration). Packaged apps use their package
identity; set `activator_clsid` to the manifest's `ToastNotificationActivation` CLSID.

Windows-specific behavior:

- Inline replies: every `TextInput` action shares one reply box; its text arrives as
  `NotificationEventKind::Replied` with `reply_text`.
- Schedules are one-shot. `DelaySeconds`, `UnixTimestampMs`, and the next local occurrence of
  `CalendarDaily` / `CalendarWeekly` are supported; `repeats: true` returns `Unsupported`.
- Attachments: the first `Image` attachment with a local-drive `file:///C:/...` URI is shown as the
  hero image. Network (`file://host/...`) URIs are ignored, so showing a toast never triggers SMB
  authentication.
- `Critical` urgency uses the `urgent` toast scenario on Windows 11 22H2 and later.
- `url` and `data` are carried in the activation arguments, so they come back with every click,
  including after a relaunch. Payloads are kept within 5 KiB: when they would exceed it, buttons
  carry only the notification and action ids (body clicks keep `url` and `data`), and a request
  that does not fit even then is rejected with `InvalidArg`.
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

## Apple (iOS / macOS)

`AppleNotificationsHost` (SwiftPM product `NativeViewNotificationsApple`) and the Rust
`NativeNotifications` backend share one Objective-C core over `UNUserNotificationCenter`:

- Triggers: `DelaySeconds` maps to `UNTimeIntervalNotificationTrigger` (repeating needs at least 60 s);
  `UnixTimestampMs`, `CalendarDaily`, and `CalendarWeekly` map to `UNCalendarNotificationTrigger`. A
  timestamp that is already due is delivered immediately. `list_pending` / `list_delivered` read the
  notification center.
- Actions: `Button` and `TextInput` (`UNTextInputNotificationAction`) with `destructive` and
  `foreground`. Inline replies arrive as `Replied` events with `reply_text`; every interaction
  carries `action_id`, `action_index`, `url`, `data`, and `is_remote`.
- Attachments: local `file://` URIs only (`file:///path`, `file://localhost/path`; percent-escapes
  and literal spaces are accepted, `..` components are not). The source must be a regular file (a
  symbolic link is rejected) no larger than Apple's limit for its kind: 10 MB image, 5 MB audio,
  50 MB video. The core copies it to a private staging file, so the caller's file is never moved,
  and removes the copies again if the request fails. Remote media belongs in the Notification
  Service Extension below.
- `set_badge_count` and `NotificationRequest::badge` set the app icon badge.
- `set_foreground_presentation` controls banner, sound, badge, and list presentation while the app is
  in the foreground. Sound plays only for notifications that have one (`silent == false`).
- Without an app bundle (CLI tools, `cargo test`, `swift test`), OS operations return `Unsupported`
  instead of crashing.

### Remote push

APNs delivers the device token and background pushes to the application delegate, so forward
those callbacks to `NvApplePushDelegateBridge`:

```swift
import NativeViewNotificationsApple
import UIKit

final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        // Installs the notification center delegate early so a tap that launched the app is
        // buffered and delivered once a host and event sink exist.
        NvApplePushDelegateBridge.install()
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: deviceToken)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        NvApplePushDelegateBridge.didFailToRegisterForRemoteNotifications(error: error)
    }

    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification userInfo: [AnyHashable: Any],
        fetchCompletionHandler completionHandler: @escaping (UIBackgroundFetchResult) -> Void
    ) {
        completionHandler(NvApplePushDelegateBridge.didReceiveRemoteNotification(userInfo) ? .newData : .noData)
    }
}
```

`register_push` (with `request_provisional` for quiet provisional authorization) resolves with the
lowercase hex token. `push_token_changed` fires when the token first arrives or rotates, and a host
created later receives the current token right away. Payloads with `"content-available": 1` produce
`push_received` (`silent` when the payload has no alert); alert pushes received in the foreground
produce `push_received` from the notification center delegate. Push `data` comes from `nv_data` or,
if absent, from the payload's other top-level string and number values (`aps`, `id`, `url`, and
`nv_*` keys excluded); `url` comes from `nv_url` or `url`. When the app has no delegate that can
receive the token, `register_push` fails with `Unsupported` instead of waiting, and without an
answer from APNs it fails with `IoError` after 30 seconds. `capabilities()` reports
`supports_remote_push` and `push_transport: Apns` only in a bundled app whose delegate can receive
the token; otherwise remote push is reported as unavailable (`PushTransportKind::None`).

Apps that use the Rust `NativeNotifications` backend forward the same callbacks to
`nativeview_notifications::apple_push` (`install`, `did_register`, `did_fail`, `did_receive`).
Rust and SwiftPM each link their own copy of the Apple core; each copy forwards every delegate
callback to the others in the process, so forwarding to either side reaches both.

### Notification Service Extension

The `NativeViewNotificationsExtensionApple` product is for the `.appex` target. It depends only on
Foundation and UserNotifications (no NativeView runtime, no UIKit/SwiftUI), which keeps the extension
well inside iOS's memory limit for service extensions:

```swift
import NativeViewNotificationsExtensionApple

final class NotificationService: NvNotificationServiceHandler, @unchecked Sendable {
    override var appGroupIdentifier: String? { "group.com.example.app" }
    override var incrementsUnreadBadge: Bool { true }
}
```

For each push with `"mutable-content": 1`, the handler:

1. runs the optional `mutator` (`NvNotificationPayloadMutator`), e.g. to decrypt or localize the
   content; if it throws, the original content is delivered,
2. records an `NvNotificationReceipt` in the App Group (`NvNotificationAppGroupStore`, newest 64
   kept) and optionally sets the badge from the shared unread counter,
3. downloads the media named by `nv_attachment_url`, `attachment_url`, or `image_url` (top level or
   in `nv_data`). Only `https://` to public hosts is accepted, on the first request and on every
   redirect (at most 5): `localhost`, `*.local`, `*.internal`, loopback, private, link-local, and
   other non-public IP literals, and numeric host spellings are refused. Host names are not
   resolved, so a public name that points at a private address is not caught. The response needs
   a 2xx status and a `Content-Type` header that names the file's actual container
   (`image/jpeg`, `image/png`, `image/gif`, `audio/mpeg`, `audio/wav`, `audio/aiff`, `audio/mp4`,
   `video/mp4`, `video/quicktime`, `video/mpeg`, plus common aliases). Status and type are checked
   on the first body bytes. The body streams to a temporary file and is aborted once it exceeds
   `maxAttachmentBytes` (10 MB by default; Apple's per-type limits also apply).

When iOS calls `serviceExtensionTimeWillExpire()`, the download is cancelled and the content as of
the last completed step is delivered; the App Group store is not changed after that point. The main
app reads the handoff with `NvNotificationAppGroupStore(suiteName:)`: `drainReceipts()`,
`unreadCount`, `setUnreadCount(_:)`. With the App Group entitlement the store is a file in the
group container that both processes update under a file lock with atomic replacement; without a
container it falls back to `UserDefaults(suiteName:)`, which is not shared across processes.

`example/ios/build-simulator.sh` builds the showcase app with an embedded
`PlugIns/NvNotificationsServiceExtension.appex`.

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
Forward that Activity's intents so they produce `clicked` events. Each tap is reported once, also
across `onCreate` + `onNewIntent`, recreation, and launches from Recents, and intents that other
apps send to the exported Activity are ignored:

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
`BigPictureStyle`. `file://` paths must point into the app's own storage (`filesDir`, `cacheDir`,
`noBackupFilesDir`, or the external files/cache directories). Images are downsampled while decoding
and kept to about 256 KiB so the notification fits in one system call; a notification the system
still rejects is posted without the picture. `https://` attachments are not downloaded. Android launchers derive badges from notifications, so `set_badge_count` and
`badge` set `Notification.number` on notifications posted afterwards.

**Remote push.** Install a `PushTokenProvider` (FCM, UnifiedPush, or your own transport) with
`NativeNotificationsHost.setPushTokenProvider(...)`, and report token rotations and messages through
`NativeNotificationsHost.onPushTokenRefreshed(...)` / `onRemotePushReceived(...)`. For FCM add
`nativeview-notifications-android-fcm` and call `FcmPushTokenProvider.install()` in
`Application.onCreate`; its `NvFirebaseMessagingService` forwards tokens and messages. Messages with
a `notification` payload received in the foreground are shown through the host; data-only messages
are delivered silently as `push_received`.
