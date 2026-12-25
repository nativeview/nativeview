<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-filesystem-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-filesystem-web.svg)](https://crates.io/crates/nativeview-filesystem-web)
[![docs.rs](https://docs.rs/nativeview-filesystem-web/badge.svg)](https://docs.rs/nativeview-filesystem-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-filesystem-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/filesystem/web)

Browser leaf of `nativeview-filesystem`: generated `export_filesystem_web_host!` binding
(ADR-018) over `js/host.js` (+ `js/opfs.js`, `js/grants.js`, `js/pickers.js`), which bridges OPFS
(`navigator.storage.getDirectory()`), File System Access API pickers with DOM `<input>` and
`<a download>` fallbacks, URI-based file I/O, and IndexedDB handle persistence.

[`WebFilesystem`](https://docs.rs/nativeview-filesystem-web/latest/nativeview_filesystem_web/?search=WebFilesystem) is `WebFilesystemHost` on `wasm32` and aliases
[`nativeview_filesystem::MemoryFilesystem`](https://docs.rs/nativeview-filesystem/latest/nativeview_filesystem/?search=MemoryFilesystem) elsewhere so cross-platform hosts name one type and
box it with [`web_filesystem_host_ops`](https://docs.rs/nativeview-filesystem-web/latest/nativeview_filesystem_web/?search=web_filesystem_host_ops).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
