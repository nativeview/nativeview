# `nativeview-web-auth-web`

Browser Web/WASM leaf for `nativeview-web-auth`.

## Behavior

- Opens an OAuth popup window via `window.open(url, "nv_web_auth", "popup=yes,width=520,height=680")`.
- Accepts completion messages only from same-origin `window.postMessage` or `BroadcastChannel("nv_web_auth_callback")` payloads carrying `{ type: "nv_web_auth_callback", callbackUrl: "..." }`.
- Polls `popup.closed` and resolves `WebAuthOutcome::Cancelled` if the user closes the popup or `cancel_session()` is called.
- Returns `NvModStatus::PermissionDenied` if the browser blocks the popup, and `NvModStatus::InvalidArg` if a second session is started while one is active.
