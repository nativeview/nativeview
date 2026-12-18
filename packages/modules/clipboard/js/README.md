# `@nativeview/clipboard`

Browser side of the NativeView Clipboard module (`0x0010`, `impl = "host"`), generated from
`packages/modules/clipboard/src/spec.rs` and backed by `@nativeview/host`:

- **Types** (`.`, `./web`): `HybridClipboardHost` and `CreateClipboardHost`, the contract a browser
  host implements for the Rust `export_clipboard_web_host!` binding (ADR-018).
- **Implementation** (`./host`, also re-exported from `./web`): `createClipboardHost`, the checked
  browser host (shadow buffer, DOM `copy` / `cut` / `paste` listeners, `navigator.clipboard`) the Rust
  web leaf ships as a `wasm-bindgen` snippet, reusable by JS embedders.

`impl = "rust"` modules publish `<Pascal>Client.fromWasm(...)` (JS calls Rust wasm exports) and `<Pascal>Client.fromTransport(...)` instead.
