<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-lsp`

[![crates.io](https://img.shields.io/crates/v/nativeview-lsp.svg)](https://crates.io/crates/nativeview-lsp)
[![docs.rs](https://docs.rs/nativeview-lsp/badge.svg)](https://docs.rs/nativeview-lsp)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-lsp) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp)

Source analysis shared by the NativeView language server (`nativeview-lsp`) and `nv check`.

## Editor Extensions

Packaged editor integrations live under `editors/` and launch `nativeview-lsp`
over stdio for Rust buffers:

- **VS Code** — [`editors/vscode`](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp/editors/vscode):
  LSP client (`vscode-languageclient`), settings/workspace/PATH discovery, restart/status
  commands, and a TextMate injection grammar for `view!`, `tw!`, `recipe!`, `#[component]`,
  and `#[story]`.
- **Zed** — [`editors/zed`](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp/editors/zed):
  Zed WASI extension (`extension.toml` + `zed_extension_api`) registering `nativeview-lsp` for Rust.
- **Neovim** — [`editors/neovim`](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp/editors/neovim):
  Neovim 0.11+ `lsp/nativeview.lua` spec with dynamic per-root command resolution,
  `require("nativeview").setup()` with 0.10 fallback, and `:NativeViewLspInfo` / `:NativeViewLspRestart` commands.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
