<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-clipboard`

[![crates.io](https://img.shields.io/crates/v/nativeview-clipboard.svg)](https://crates.io/crates/nativeview-clipboard)
[![docs.rs](https://docs.rs/nativeview-clipboard/badge.svg)](https://docs.rs/nativeview-clipboard)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-clipboard) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/clipboard)

Cross-platform clipboard capability module for **Native View Engine**.

`nativeview-clipboard` provides a single-source clipboard contract (`NV_MOD_CLIPBOARD_SERVICE_ID`)
supporting plain UTF-8 text, rich multi-format text (HTML + RTF + plain text), PNG images, and
file-path lists across macOS (`NSPasteboard`), iOS (`UIPasteboard`), Windows (`CF_UNICODETEXT` /
`HTML Format` / `Rich Text Format`), Linux (native Wayland `wl_data_device_manager` and X11
ICCCM/`INCR`), Android, and Web.

Every write is validated once in Rust by [`ClipboardRules`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardRules) (embedded NUL rejection, PNG
signature and 64 MiB cap, file-list bounds) before reaching any OS leaf or in-process backend.
Dispatch runs lock-free in-process via [`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots)
(`SLOT_CLIPBOARD`), wire-free over C ABI via [`NvModClipboardHostOps`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=NvModClipboardHostOps) /
[`DirectClipboardClient`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=DirectClipboardClient), or remotely over generated `spec::wire` codecs.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Native View Engine Platform Host Module" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Use [`MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard) for deterministic in-process or headless testing, or wrap any OS
backend in [`FallbackClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=FallbackClipboard) so unsupported environments degrade gracefully:

```rust
use nativeview_clipboard::{
    ClipboardBackend, ClipboardFormat, MemoryClipboard, RichClipboardPayload,
};

let clipboard = MemoryClipboard::new();
clipboard.write_text("Hello, Native View!").unwrap();
assert!(clipboard.has_text().unwrap());
assert_eq!(clipboard.read_text().unwrap().as_deref(), Some("Hello, Native View!"));

// Multi-format rich payloads expose per-format presence queries.
clipboard
    .write_rich(RichClipboardPayload {
        plain_text: Some("Bold".into()),
        html: Some("<b>Bold</b>".into()),
        rtf: None,
    })
    .unwrap();
assert!(clipboard.has_format(ClipboardFormat::Html).unwrap());
assert!(!clipboard.has_format(ClipboardFormat::Rtf).unwrap());
```

Validation helpers and Windows `CF_HTML` framing are pure Rust and work on every target:

```rust
use nativeview_clipboard::cf_html::{decode_cf_html, encode_cf_html};
use nativeview_clipboard::validate_clipboard_text;

assert!(validate_clipboard_text("UTF-8 café 🚀").is_ok());
assert!(validate_clipboard_text("bad\0nul").is_err());

let framed = encode_cf_html("<strong>Hi</strong>").unwrap();
assert_eq!(decode_cf_html(framed.as_bytes()).unwrap(), "<strong>Hi</strong>");
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `spec` | Yes | Hybrid C ABI / wire spec types ([`spec`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=spec)), validation [`contract`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=contract), [`MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard), [`FallbackClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=FallbackClipboard), and portable `CF_HTML` / Linux MIME helpers. |
| `native` | No | Opt-in native OS clipboard cores (Apple AppKit/UIKit, Win32, Linux Wayland/X11) and `NativeClipboard` / `NativeDisplayHandle` / `NativeDisplayGuard`. Leave disabled in hot-reloaded app dylibs so only the host process links the OS core. |

## Key Types & Modules

- [`ClipboardBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardBackend) / [`ClipboardAsyncBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardAsyncBackend) — Core sync and async traits implemented by
  [`MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard), [`FallbackClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=FallbackClipboard), and (with `native`) `NativeClipboard`.
- [`ClipboardService`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardService) / [`DirectClipboardClient`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=DirectClipboardClient) — `ServiceSlots` and Direct-First C ABI
  clients sharing the generated [`spec`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=spec) contract.
- [`ClipboardRules`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardRules) / [`contract`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=contract) — Single-source write validators and conformance vectors.
- [`cf_html`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=cf_html) — RFC-compliant Windows `CF_HTML` header encoder/decoder.
- [`linux_proto`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=linux_proto) / [`linux_uri_list`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=linux_uri_list) — Portable Wayland/X11 MIME negotiation, `INCR` chunk
  assembly, and `text/uri-list` encoding tested on every OS.
- [`spec`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=spec) — Generated `#[nativeview_hybrid_spec]` ABI tables, method IDs, and wire codecs.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
