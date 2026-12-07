# `nativeview-notifications-web`

Browser leaf for `nativeview-notifications`, implementing the `Notifications` capability over the
standard Web `Notification` API (`Notification.permission`, `Notification.requestPermission()`,
`new Notification(...)`, `close()`, `onclick`, and `onclose`).

## Usage

```rust
use nativeview_notifications_web::{
    subscribe_web_notifications, web_notifications, web_notifications_host_ops,
    web_notifications_service,
};
```

- On `wasm32`, `WebNotifications` binds to `js/host.js` through the generated
  `export_notifications_web_host!` glue and enforces `NotificationsRules` validation/sanitization.
- On non-wasm targets (native tests and SSR), `WebNotifications` aliases
  `nativeview_notifications::MemoryNotifications`.
- Call `subscribe_web_notifications` to forward click and dismiss events to a Direct-FFI event sink.
