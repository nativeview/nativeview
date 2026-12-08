# `nativeview-share`

Cross-platform native share sheet capability module for NativeView.

## Platform Support

- **macOS**: `NSSharingServicePicker` anchored to the active key or main window.
- **iOS**: `UIActivityViewController` presented on the top-most view controller with iPad popover anchoring.
- **Android**: Android SDK `Intent.ACTION_SEND` / `Intent.ACTION_SEND_MULTIPLE` wrapped in `Intent.createChooser` (zero AndroidX).
- **Web**: Browser Web Share API (`navigator.share` and `navigator.canShare`) via `nativeview-share-web`.
- **Linux**: XDG Desktop Portal (`org.freedesktop.portal.OpenURI`) over GIO with `xdg-email` and `xdg-open` fallbacks.
- **Windows**: Win32 `IDataTransferManagerInterop::ShowShareUIForWindow` (loaded dynamically from `combase.dll`) with a `ShellExecuteW` `mailto:` fallback on desktop sessions.
- **Dart & Flutter**: Pure-Dart web-safe types and adapters (`nativeview_share_dart`) plus a Flutter plugin (`nativeview_share_flutter`).

## Quick Start

Build a `SharePayload` with at least one of non-empty `text`, a valid `url` (`http://`, `https://`, or `mailto:`), or up to 16 `file_paths`:

```rust
use std::sync::Arc;
use nativeview_share::{MemoryShare, ShareOutcome, SharePayload, ShareService};

let backend = Arc::new(MemoryShare::new());
let service = ShareService::new(backend);

assert_eq!(service.can_share(), Ok(true));

let payload = SharePayload::text("Check out NativeView")
    .with_title("Share NativeView")
    .with_url("https://nativeview.org");

assert!(payload.validate().is_ok());
```

Inside a NativeView component, resolve `DirectShareClient` from the active host environment:

```rust,ignore
use std::sync::Arc;
use nativeview_app::use_direct_host;
use nativeview_share::{DirectShareClient, ShareAsyncBackend as _, ShareOutcome, SharePayload};

let host = use_direct_host();
if let Some(env) = host.peek_env() {
    let client = unsafe { DirectShareClient::from_env(env, Arc::clone(host.local_async())) };
    if let Some(client) = client {
        let payload = SharePayload::url("https://nativeview.org").with_title("NativeView");
        let _ = client.share(
            payload,
            Box::new(|result| match result {
                Ok(res) if res.outcome == ShareOutcome::Completed => {
                    // Shared successfully; inspect `res.activity_type` if provided by the OS.
                }
                Ok(_) => {
                    // User dismissed the share sheet.
                }
                Err(_status) => {
                    // Unsupported runtime, permission denied, or validation failure.
                }
            }),
        );
    }
}
```

## Validation Rules

Every platform enforces the same contract before invoking the OS share sheet:

- At least one of non-empty `text`, non-empty `url`, or non-empty `file_paths` is required.
- `url` accepts only `http://`, `https://`, and `mailto:` schemes (up to 8,192 bytes) and rejects `javascript:`, `data:`, `file:`, whitespace, and control characters.
- `file_paths` accepts up to 16 non-empty entries without NUL or control characters. On Web, file path sharing returns `Unsupported`; on Android API 24+, `file://` URIs are rejected in favor of `content://` URIs.
- `title` and `subject` are bounded to 256 bytes and disallow NUL and control characters. `text` is bounded to 32,768 bytes and disallows NUL and non-whitespace control characters.

## Standalone Showcase

See [`example/`](example/README.md) for a runnable Skia desktop and Web/WASM interactive showcase.
