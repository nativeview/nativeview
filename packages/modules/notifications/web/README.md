# `nativeview-notifications-web`

Browser leaf for `nativeview-notifications`. It implements the `Notifications` capability with the
Web Notifications API, a Service Worker, the Push API (VAPID), and the Badging API.

## Usage

```rust
use nativeview_notifications_web::{
    subscribe_web_notifications, web_notifications, web_notifications_host_ops,
    web_notifications_service, DEFAULT_SERVICE_WORKER_PATH, SERVICE_WORKER_JS,
};
```

- On `wasm32`, `WebNotifications` binds to `js/host.js` through the generated
  `export_notifications_web_host!` glue and enforces `NotificationsRules` validation/sanitization.
- On non-wasm targets (native tests and SSR), `WebNotifications` aliases
  `nativeview_notifications::MemoryNotifications`.
- Call `subscribe_web_notifications` to forward `clicked`, `dismissed`, `push_token_changed`, and
  `push_received` events to a Direct-FFI event sink.

## Service Worker

Serve `SERVICE_WORKER_JS` (the file `js/service-worker.js`) from your app's origin, by default at
`DEFAULT_SERVICE_WORKER_PATH` (`/nv-notifications-sw.js`). A worker only controls pages inside its
scope, so serve it from the root (or the directory that contains your app pages). If your app
already has a Service Worker, add `importScripts('/nv-notifications-sw.js')` to it instead.

When the page has an active Service Worker registration, notifications are shown with
`registration.showNotification(...)`:

- action buttons are rendered, up to the browser's `Notification.maxActions` (2 in Chrome);
- the first `Image` attachment with an `https://` URI becomes the large image (`file://` and
  `asset://` attachments are accepted for native hosts and skipped in the browser);
- notifications stay in the system tray after the tab closes, and clicking one focuses an open
  window of your app or opens `url` (same-origin `http(s)` URLs only; anything else, including
  `blob:` and custom schemes, opens the worker scope);
- actions created with `foreground: false` report the click without focusing or opening a window;
- a click goes to the one window it focused or opened, never to every tab. The worker holds it
  for 30 seconds, so the host created in a window the click opened still receives `clicked`.

Requests are checked against the same rules as the Rust contract (`NotificationsRules`) before
anything is shown, and everything the worker relays back (push payloads in particular) is
sanitized the same way: invalid ids are dropped, `javascript:` / `vbscript:` / `data:` links become
`null`, and control and Bidi characters are stripped from text.

Without a Service Worker the host falls back to `new Notification(...)`: no action buttons, and
notifications disappear with the page. Android Chrome only allows Service Worker notifications;
there, `schedule_or_show` returns `Unsupported` until a worker controls the page.

`capabilities()` reflects what is active right now: `supports_action_buttons`, `max_actions`, and
`supports_attachments` become true once a worker registration is active.

## Web Push

`register_push` needs a `PushRegisterConfig` with `vapid_public_key` set to your server's VAPID
public key (base64url, 65-byte uncompressed P-256 point). It asks for notification permission when
it is still undetermined, registers `service_worker_path` (or reuses the page's registration, or
registers `/nv-notifications-sw.js`), and subscribes with `userVisibleOnly: true`. The returned
`PushRegistration` carries the push endpoint in `token` and the `p256dh` / `auth` keys your server
needs to encrypt messages. Subscribing again with the same key reuses the subscription; a different
key replaces it.

Push payloads are JSON: `{ "id", "title", "body", "url", "silent", "data", "actions", "image",
"icon", "badge" }` (`data` as an object of strings or a `[{ "key", "value" }]` list; `actions` as
`[{ "id", "label" }]`, at most 4 and capped by the browser; `image` / `icon` must be `https:` or
same-origin URLs). Plain-text payloads become the body. Every payload is delivered to open pages
as `push_received` / `poll_push_messages`; a payload with a `title` that is not `silent` is also
shown. Browsers require a visible notification for each push (`supports_silent_push` is `false`),
and the page only learns about a rotated subscription (`push_token_changed`) while it is open.

## Scheduling, badges, and foreground policy

- Triggers (`DelaySeconds`, `UnixTimestampMs`, `CalendarDaily`, `CalendarWeekly`, repeating) run on
  page timers. They only fire while the page is open, background tabs may delay them, and
  `list_pending` returns exactly the schedules that are armed in this page.
- `set_badge_count` and `NotificationRequest::badge` use `navigator.setAppBadge` /
  `clearAppBadge`; browsers show the badge for installed web apps. Without the Badging API,
  `set_badge_count` returns `Unsupported`.
- `set_foreground_presentation` applies while the page is visible: with `show_banner` and
  `add_to_list` both off nothing is shown, with `play_sound` off notifications are silent, and with
  `update_badge` off badges are left alone. The policy is also sent to the Service Worker, which
  applies it to incoming pushes and keeps it in Cache Storage across worker restarts.
- Channels and inline replies are not available in browsers (`Unsupported`).

## Tests

```bash
node --test packages/modules/notifications/web/js/*.test.mjs
node packages/modules/notifications/example/web/e2e.mjs   # headless Chrome + real Service Worker
```
