<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-share`

[![crates.io](https://img.shields.io/crates/v/nativeview-share.svg)](https://crates.io/crates/nativeview-share)
[![docs.rs](https://docs.rs/nativeview-share/badge.svg)](https://docs.rs/nativeview-share)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/share) · [API Reference](https://docs.rs/nativeview-share) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/share)

Cross-platform native OS share sheet and Web Share API capability module (`SLOT_SHARE`).

`nativeview-share` provides a single Direct-FFI specification ([`spec`](https://docs.rs/nativeview-share/latest/nativeview_share/?search=spec)), shared payload
validation ([`contract`](https://docs.rs/nativeview-share/latest/nativeview_share/?search=contract)), a deterministic [`MemoryShare`](https://docs.rs/nativeview-share/latest/nativeview_share/?search=MemoryShare) backend for headless tests,
[`SharePayload`](https://docs.rs/nativeview-share/latest/nativeview_share/?search=SharePayload) builders, [`ShareError`](https://docs.rs/nativeview-share/latest/nativeview_share/?search=ShareError) mappings, and opt-in native OS backends behind the
`native` Cargo feature (`NativeShare`):

- **iOS**: `UIActivityViewController` on the top-most view controller (iPad popover centered).
- **macOS**: `NSSharingServicePicker` anchored to the active key or main window.
- **Android**: Pure Android SDK `Intent.ACTION_SEND` / `Intent.ACTION_SEND_MULTIPLE` via
  `Intent.createChooser` (zero AndroidX; `content://` URIs for files on API 24+).
- **Windows**: Win32 `IDataTransferManagerInterop::ShowShareUIForWindow` (`combase.dll`) with
  `ShellExecuteW` `mailto:` fallback.
- **Linux**: XDG Desktop Portal (`org.freedesktop.portal.OpenURI`) over GIO with `xdg-email`
  and `xdg-open` fallbacks.
- **Web**: Browser Web Share API (`navigator.share` / `navigator.canShare`) via
  `nativeview-share-web`.

See `packages/modules/share/docs/` for the full app-developer guides.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
