<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-clipboard`

[![crates.io](https://img.shields.io/crates/v/nativeview-clipboard.svg)](https://crates.io/crates/nativeview-clipboard)
[![docs.rs](https://docs.rs/nativeview-clipboard/badge.svg)](https://docs.rs/nativeview-clipboard)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/clipboard) · [API Reference](https://docs.rs/nativeview-clipboard) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/clipboard)

Cross-platform system clipboard for **Native View Engine**.

`nativeview-clipboard` reads, writes, probes, and clears the OS clipboard through
[`ClipboardBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardBackend) and [`ClipboardAsyncBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardAsyncBackend), supporting plain UTF-8 text, rich
multi-format text (HTML + RTF + plain text), PNG images (up to 64 MiB), and file-path lists
(up to 4,096 entries) across macOS (`NSPasteboard`), iOS (`UIPasteboard`), Android
(`ClipboardManager`), Windows (Win32 Clipboard), Linux (Wayland `wl_data_device_manager`,
X11 ICCCM/`INCR`, GTK4, and Qt 6), Web (`navigator.clipboard`), and Flutter.

Every write is validated once in Rust by [`ClipboardRules`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardRules) (embedded NUL rejection, 8-byte
PNG signature and 64 MiB cap, file-list bounds) before reaching any OS leaf or in-process
backend. The full guides live in `packages/modules/clipboard/docs/`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Native View Engine Platform Host Module" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Use [`MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard) for deterministic headless testing, or [`DirectClipboardClient`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=DirectClipboardClient) in
an app bound to a host environment:

```rust
use nativeview_clipboard::{
    ClipboardBackend, ClipboardFormat, MemoryClipboard, RichClipboardPayload,
};

fn main() {
    let clipboard = MemoryClipboard::new();
    clipboard.write_text("Hello, Native View!").unwrap();
    assert!(clipboard.has_text().unwrap());
    assert_eq!(clipboard.read_text().unwrap().as_deref(), Some("Hello, Native View!"));

    clipboard
        .write_rich(RichClipboardPayload {
            plain_text: Some("Bold".into()),
            html: Some("<b>Bold</b>".into()),
            rtf: None,
        })
        .unwrap();
    assert!(clipboard.has_format(ClipboardFormat::Html).unwrap());
    assert!(!clipboard.has_format(ClipboardFormat::Rtf).unwrap());
}
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `spec` | Yes | Core traits ([`ClipboardBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardBackend), [`ClipboardAsyncBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardAsyncBackend)), [`ClipboardService`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardService), [`DirectClipboardClient`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=DirectClipboardClient), [`ClipboardRules`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardRules), [`MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard), [`FallbackClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=FallbackClipboard), and portable [`cf_html`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=cf_html) / [`linux_proto`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=linux_proto) / [`linux_uri_list`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=linux_uri_list) codecs. Links no OS frameworks. |
| `native` | No | Native OS clipboard cores (Apple AppKit/UIKit, Win32, Linux Wayland/X11) and `NativeClipboard` / `NativeDisplayHandle` / `NativeDisplayGuard`. Enable only in host binaries, not in hot-reloaded app `cdylib`s. |

## Key Types & Modules

- [`ClipboardBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardBackend) / [`ClipboardAsyncBackend`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardAsyncBackend) — Sync and async traits implemented by
  [`MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard), [`FallbackClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=FallbackClipboard), [`DirectClipboardClient`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=DirectClipboardClient), and (with `native`)
  `NativeClipboard`.
- [`DirectClipboardClient`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=DirectClipboardClient) / [`ClipboardService`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardService) — Direct-FFI client (`DirectClipboardClient::new()`, `use_direct_host().client::<DirectClipboardClient>()`)
  and `ServiceSlots` service sharing the generated [`spec`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=spec) contract.
- [`ClipboardRules`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=ClipboardRules) / [`contract`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=contract) — Write validators (`validate_clipboard_text`,
  `validate_rich_payload`, `validate_clipboard_png`, `validate_clipboard_files`) and size caps.
- [`cf_html`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=cf_html) — Windows `CF_HTML` (`HTML Format`) header encoder and fragment extractor.
- [`linux_proto`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=linux_proto) / [`linux_uri_list`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=linux_uri_list) — Portable Wayland/X11 MIME negotiation, `INCR` chunk
  assembly, and RFC 2483 `text/uri-list` codec.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
