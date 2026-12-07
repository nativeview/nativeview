# `nativeview-clipboard`

Standalone opt-in clipboard capability module (`packages/modules/clipboard`, **Capability Module layer**) with lock-free `ServiceSlots` dispatch, wire-free Direct-First C-ABI ops, and generated `ByteTransport` wire codecs.

## Key Public API

- `NV_MOD_CLIPBOARD_SERVICE_ID`, `ClipboardBackend`, `ClipboardAsyncBackend`, `ClipboardFormat`, `RichClipboardPayload`, `MemoryClipboard`, `NativeClipboard`
- `METHOD_READ_TEXT`, `METHOD_READ_TEXT_ASYNC`, `METHOD_WRITE_TEXT`, `METHOD_HAS_TEXT`, `METHOD_CLEAR`, `METHOD_READ_RICH`, `METHOD_WRITE_RICH`, `METHOD_HAS_FORMAT`, `METHOD_READ_RICH_ASYNC`, `METHOD_WRITE_RICH_ASYNC`
- `DirectClipboardClient`, `NvModClipboardHostOps`, `ClipboardService`, `box_clipboard_host_ops`, `cf_html::{encode_cf_html, decode_cf_html}`

```rust
use nativeview_clipboard::{ClipboardBackend, MemoryClipboard};

let clip = MemoryClipboard::new();
clip.write_text("hello").unwrap();
assert_eq!(clip.read_text().unwrap().as_deref(), Some("hello"));
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-host-services`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-clipboard
```
