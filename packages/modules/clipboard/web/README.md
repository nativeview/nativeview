<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-clipboard-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-clipboard-web.svg)](https://crates.io/crates/nativeview-clipboard-web)
[![docs.rs](https://docs.rs/nativeview-clipboard-web/badge.svg)](https://docs.rs/nativeview-clipboard-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-clipboard-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/clipboard/web)

Browser leaf of `nativeview-clipboard` (`NV_MOD_CLIPBOARD_SERVICE_ID`): the generated
`export_clipboard_web_host!` binding (ADR-018) over `js/host.js`, whose shadow buffer,
DOM `copy` / `cut` / `paste` listeners and `navigator.clipboard` calls implement
`ClipboardProvider`.

[`WebClipboard`](https://docs.rs/nativeview-clipboard-web/latest/nativeview_clipboard_web/?search=WebClipboard) is `WebClipboardHost` on `wasm32` and the shared in-memory
[`nativeview_clipboard::MemoryClipboard`](https://docs.rs/nativeview-clipboard/latest/nativeview_clipboard/?search=MemoryClipboard) elsewhere (native tests of web hosts), so hosts name one
type and box it with [`web_clipboard_host_ops`](https://docs.rs/nativeview-clipboard-web/latest/nativeview_clipboard_web/?search=web_clipboard_host_ops).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
