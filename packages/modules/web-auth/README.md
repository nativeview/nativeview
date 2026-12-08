# `nativeview-web-auth`

Browser-based OAuth / OIDC authentication capability module for NativeView applications.

## Platform Implementations

- **macOS & iOS**: `ASWebAuthenticationSession` (`AuthenticationServices.framework`), honoring `ephemeral_session` via `prefersEphemeralWebBrowserSession` and mapping user dismissal (`ASWebAuthenticationSessionErrorCodeCanceledLogin`) to `WebAuthOutcome::Cancelled`.
- **Android**: Custom Tabs (`Intent.ACTION_VIEW` with Custom Tabs session extras and default-browser fallback, zero AndroidX) with `deliverCallbackUri` and `onHostResume` activity hooks.
- **Web**: Same-origin browser popup (`window.open`) listening for same-origin `postMessage` and `BroadcastChannel` callbacks while polling `popup.closed` for user cancellation.
- **Linux**: RFC 8252 ephemeral TCP loopback listener (`127.0.0.1:0`) with self-pipe cancel wakeup and `GIO` (`g_app_info_launch_default_for_uri`) / `xdg-open` browser launch.
- **Windows**: RFC 8252 ephemeral Winsock2 loopback listener (`127.0.0.1:0`) with `WSAEventSelect` cancel wakeup and `ShellExecuteW` browser launch.

## Validation & Session Rules

- `url` must use `https://` with a non-empty host or `http://` strictly on a loopback host (`127.0.0.1`, `[::1]`, or `localhost`), with no control characters, whitespace, or userinfo, and at most 8,192 bytes.
- `callback_scheme` must follow RFC 3986 (`[A-Za-z][A-Za-z0-9+.-]*`, 1 to 64 ASCII characters) and must not be a disallowed scheme (`javascript`, `data`, `file`, `about`, `vbscript`, `blob`, `filesystem`).
- Only one authentication session may be active per host at a time. Starting a second concurrent `authenticate` call while one is in-flight fails with `NvModStatus::InvalidArg`.

## Usage

```rust
use std::sync::Arc;
use nativeview_web_auth::{
    extract_query_param, MemoryWebAuth, WebAuthOutcome, WebAuthRequest, WebAuthService,
};

let service = WebAuthService::new(Arc::new(MemoryWebAuth::new()));
assert!(service.can_authenticate().unwrap());

let request = WebAuthRequest::new(
    "https://accounts.example.com/authorize?client_id=demo&redirect_uri=nvauth%3A%2F%2Fcallback",
    "nvauth",
)
.with_ephemeral_session(true);

service.authenticate(
    request,
    Box::new(|result| {
        if let Ok(auth) = result
            && auth.outcome == WebAuthOutcome::Completed
            && let Some(url) = auth.callback_url.as_deref()
        {
            let _code = extract_query_param(url, "code");
        }
    }),
);
```
