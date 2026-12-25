<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-notifications-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-notifications-web.svg)](https://crates.io/crates/nativeview-notifications-web)
[![docs.rs](https://docs.rs/nativeview-notifications-web/badge.svg)](https://docs.rs/nativeview-notifications-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-notifications-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/notifications/web)

Browser leaf of `nativeview-notifications`: generated `export_notifications_web_host!` binding
(ADR-018) over `js/host.js`, which delivers through the page's active Service Worker
(`registration.showNotification`, action buttons, images) or `new Notification(...)` without
one, relays clicks / dismissals / pushes from the drop-in worker ([`SERVICE_WORKER_JS`](https://docs.rs/nativeview-notifications-web/latest/nativeview_notifications_web/?search=SERVICE_WORKER_JS)),
subscribes to Web Push (`PushManager` + VAPID), keeps session-scoped schedules, and sets the
app badge (`navigator.setAppBadge`).

[`WebNotifications`](https://docs.rs/nativeview-notifications-web/latest/nativeview_notifications_web/?search=WebNotifications) wraps `WebNotificationsHost` on `wasm32` with [`NotificationsRules`](https://docs.rs/nativeview-notifications-web/latest/nativeview_notifications_web/?search=NotificationsRules)
validation/sanitization so even direct calls enforce the shared contract, and aliases
[`nativeview_notifications::MemoryNotifications`](https://docs.rs/nativeview-notifications/latest/nativeview_notifications/?search=MemoryNotifications) elsewhere so hosts name one type, box it
with [`web_notifications_host_ops`](https://docs.rs/nativeview-notifications-web/latest/nativeview_notifications_web/?search=web_notifications_host_ops), and route push events with [`subscribe_web_notifications`](https://docs.rs/nativeview-notifications-web/latest/nativeview_notifications_web/?search=subscribe_web_notifications).

[`NotificationsRules`](https://docs.rs/nativeview-notifications-web/latest/nativeview_notifications_web/?search=NotificationsRules): nativeview_notifications::NotificationsRules

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
