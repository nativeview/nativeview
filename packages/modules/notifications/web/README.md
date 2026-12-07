# `nativeview-notifications-web`

Browser leaf for `nativeview-notifications`, implementing the `Notifications` capability over the
standard Web `Notification` API (`Notification.permission`, `Notification.requestPermission()`,
`new Notification(...)`, `close()`, `onclick`, and `onclose`).

## Usage

```rust
use nativeview_notifications_web::{
    web_notifications, web_notifications_host_ops, web_notifications_service,
};
```

- On `wasm32`, `WebNotifications` binds directly to `js/host.js` through the generated
  `export_notifications_web_host!` glue.
- On non-wasm targets (native tests and SSR), `WebNotifications` aliases
  `nativeview_notifications::MemoryNotifications`.
