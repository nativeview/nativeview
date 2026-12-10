<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-auth`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-auth.svg)](https://crates.io/crates/nativeview-web-auth)
[![docs.rs](https://docs.rs/nativeview-web-auth/badge.svg)](https://docs.rs/nativeview-web-auth)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/web-auth) · [API Reference](https://docs.rs/nativeview-web-auth) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/web-auth)

Browser-based OAuth 2.0, OIDC, and SSO authentication for NativeView applications.

Presents an OS-managed browser session ([`WebAuthService`](https://docs.rs/nativeview-web-auth/latest/nativeview_web_auth/?search=WebAuthService) / [`DirectWebAuthClient`](https://docs.rs/nativeview-web-auth/latest/nativeview_web_auth/?search=DirectWebAuthClient)),
validates authorization URLs and callback schemes via [`WebAuthRules`](https://docs.rs/nativeview-web-auth/latest/nativeview_web_auth/?search=WebAuthRules), enforces one active
session per host, and returns the redirect callback URL so your app can extract the
authorization code with [`extract_query_param`](https://docs.rs/nativeview-web-auth/latest/nativeview_web_auth/?search=extract_query_param).

# Quickstart

```rust
use std::sync::{Arc, Mutex};
use nativeview_web_auth::{
    extract_query_param, MemoryWebAuth, WebAuthError, WebAuthOutcome, WebAuthRequest,
    WebAuthService,
};

fn main() -> Result<(), WebAuthError> {
    let service = WebAuthService::new(Arc::new(MemoryWebAuth::new()));
    assert!(service.can_authenticate()?);

    let req = WebAuthRequest::new(
        "https://accounts.example.com/authorize?client_id=demo&redirect_uri=myapp%3A%2F%2Fcallback",
        "myapp",
    )
    .with_ephemeral_session(true);

    let out = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&out);
    service.authenticate(req, Box::new(move |res| *slot.lock().expect("lock") = Some(res)));

    let auth = out.lock().expect("lock").take().expect("fired")?;
    if auth.outcome == WebAuthOutcome::Completed {
        let code = extract_query_param(auth.callback_url.as_deref().unwrap(), "code");
        assert!(code.is_some());
    }
    Ok(())
}
```

# Platforms

- **macOS & iOS**: `ASWebAuthenticationSession` (`AuthenticationServices.framework`).
- **Android**: Custom Tabs (`Intent.ACTION_VIEW`, zero AndroidX) with default-browser fallback.
- **Web (WASM)**: Browser popup (`window.open`) + same-origin `postMessage` / `BroadcastChannel` via `nativeview-web-auth-web`.
- **Linux & Windows**: RFC 8252 ephemeral TCP loopback (`127.0.0.1:0`) + `GIO`/`xdg-open` (Linux) or `ShellExecuteW` (Windows), enabled via the `native` feature.
- **Headless / Tests**: Deterministic [`MemoryWebAuth`](https://docs.rs/nativeview-web-auth/latest/nativeview_web_auth/?search=MemoryWebAuth).

See the module guides in `docs/` (`index.mdx`, `getting-started.mdx`,
`validation-and-callbacks.mdx`, `testing-and-platforms.mdx`) for full setup and recipes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
