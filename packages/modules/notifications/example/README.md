# `nativeview-notifications` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-notifications` across Desktop Skia, Web WASM, Apple SwiftUI (macOS & iOS Simulator), Linux GTK4 + GIO D-Bus, Windows Win32, Android, and Flutter:

- Checking and requesting notification permission (`check_permission` / `request_permission`),
- Posting instant and delayed notifications with title, body, subtitle, tag, urgency, silent delivery, and action buttons,
- Cancelling a single notification by ID (`cancel_notification`) or all notifications (`cancel_all`),
- Atomically draining and inspecting clicked, action-clicked, and dismissed events (`poll_events`),
- Displaying policy validation rejections from the shared notification limits.

The Desktop Skia / Web WASM (`src/`) and Flutter (`flutter/`) showcases cover the full v2 API: host `capabilities`, OS-scheduled delivery (`NotificationTrigger::delay_secs`, `list_pending`), inline replies, deep-link URLs and metadata, a notification channel (`upsert_channel` / `delete_channel`), the app badge (`set_badge_count`), foreground presentation (`set_foreground_presentation`), push registration (`register_push` / `unregister_push`), and an event log showing each event's action id and index, reply text, URL, metadata, and remote flag. Push events (`clicked`, `dismissed`, `push_received`) trigger a `poll_events` / `poll_push_messages` drain, so each record is logged once.

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI and policy files exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (backed by `MemoryNotifications` over `OwnedHostOps<NvModNotificationsHostOps>`):

```bash
cargo run --manifest-path packages/modules/notifications/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
cargo run --manifest-path packages/modules/notifications/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/notifications/example/Cargo.toml -- --screenshot /tmp/notifications-showcase.png
cargo test --manifest-path packages/modules/notifications/example/Cargo.toml
```

## Web WASM (Rust)

Build the Web bundle backed by `WebNotifications`:

```bash
wasm-pack build packages/modules/notifications/example --target web --out-dir web/pkg -- --features web
```

Copy the drop-in Service Worker next to `index.html` (the page registers it when present; without
it the showcase falls back to in-page `new Notification(...)` without action buttons), then serve
`packages/modules/notifications/example/web/` with any static HTTP server over `http://localhost`
or HTTPS and open `index.html`:

```bash
cp packages/modules/notifications/web/js/service-worker.js packages/modules/notifications/example/web/nv-notifications-sw.js
```

`web/e2e.mjs` checks the browser host against the real Service Worker in headless Chrome
(delivery, action clicks, dismissals, a push sent over CDP, the cold-launch click handoff, session
scheduling, badges, and `register_push`), and needs only Node and Chrome:

```bash
node packages/modules/notifications/example/web/e2e.mjs --screenshot /tmp/notifications-sw.png
```

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/notifications/example/macos/` depending on `NativeViewNotificationsApple`. When run as an unbundled executable via `swift run`, `AppleNotificationsHost` reports `unsupported` rather than touching `UNUserNotificationCenter`; switch to the in-memory driver in the toolbar to test delivery and event polling without an `.app` bundle.

```bash
swift run --package-path packages/modules/notifications/example/macos NotificationsShowcaseApp
swift build --package-path packages/modules/notifications/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/notifications/example/macos -Xswiftc -warnings-as-errors
```

## Apple iOS Simulator Showcase (`ios/`)

Standalone bundled iOS Simulator `.app` (`packages/modules/notifications/example/ios/`) mounting the shared `ShowcaseKit` (`NotificationsShowcaseView`) over `AppleNotificationsHost` (`UNUserNotificationCenter`) and the simulated driver.

```bash
# Build NvNotificationsShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/notifications/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/notifications/example/ios/build/NvNotificationsShowcase.app
xcrun simctl launch booted io.github.nativeview.notifications-showcase
```

## Linux GTK4 + GIO D-Bus (`linux/`)

Standalone CMake C++20/C11 GTK4 showcase in `packages/modules/notifications/example/linux/` wired directly to `nv::notifications::linux_host::LinuxNotificationsHost` and the pure-C11 GIO `org.freedesktop.Notifications` core (`../../linux/core.c`). Exercises permission checks, posting notifications with ID/title/body/urgency/silent controls, single and bulk cancellation, event polling, and generated `NvNotificationsPolicy` validation probes.

```bash
cmake -S packages/modules/notifications/example/linux -B packages/modules/notifications/example/linux/build
cmake --build packages/modules/notifications/example/linux/build
ctest --test-dir packages/modules/notifications/example/linux/build --output-on-failure
./packages/modules/notifications/example/linux/build/notifications_linux_showcase
```

## Windows Win32 (`windows/`)

A Win32 window over `WindowsNotificationsHost`. It starts with `Shell_NotifyIconW` balloons; **Register toasts** switches to WinRT toasts with action buttons, an inline reply, a hero image, one-shot schedules, and Action Center history. See [`windows/README.md`](windows/README.md).

```bash
cmake -S packages/modules/notifications/example/windows -B build/notifications-windows
cmake --build build/notifications-windows
ctest --test-dir build/notifications-windows   # --self-test in balloon mode
```

## Android (`android/`)

Standalone zero-AndroidX Android application in `packages/modules/notifications/example/android/` depending on `nativeview-notifications-android` (`AndroidNotificationsHost`, `NotificationActionReceiver`, generated `NvNotificationsPolicy`) and `nativeview-host-java`. Exercises permission checks/prompts, posting notifications across urgency levels and silent mode, cancelling by ID or all, click/action/dismiss event polling, and single-source policy validation probes.

```bash
# Run Robolectric unit tests and assemble the debug APK
./gradlew -p packages/modules/notifications/example/android testDebugUnitTest assembleDebug --no-daemon

# Install on an Android emulator or connected device
adb install -r packages/modules/notifications/example/android/build/outputs/apk/debug/nativeview-notifications-example-android-debug.apk
```

## Flutter

Standalone Flutter showcase in `packages/modules/notifications/example/flutter/` depending on `nativeview_notifications_flutter`. It shows the host capabilities, requests permission, sends notifications with a deep-link URL, metadata, action buttons, and an inline reply, schedules them with a delay trigger (listed through `listPendingAsync`), creates a channel, sets the badge, toggles the foreground presentation, registers for push, and logs every tap, reply, dismissal, push message, and token change with its `actionId`, `replyText`, `url`, `data`, and remote flag. Events arrive on the plugin's event streams (`clicked`, `dismissed`, `pushReceived`, `pushTokenChanged`), which wake a `pollEventsAsync` / `pollPushMessagesAsync` drain so each record is logged once. The "In-memory simulator" mode runs the same UI against `InMemoryNotificationsAdapter`.

The repository omits generated Flutter platform runners, so run `flutter create --platforms=macos .` (or your target platform) once locally before `flutter run`:

```bash
cd packages/modules/notifications/example/flutter
flutter pub get
flutter analyze
flutter test
flutter create --platforms=macos .
flutter run -d macos
# Plugin round trip against the real OS (capabilities, channels, scheduling, listings):
flutter test integration_test -d macos
```
