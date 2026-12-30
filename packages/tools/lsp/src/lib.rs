//! Source analysis shared by the NativeView language server (`nativeview-lsp`) and `nv check`.
//!
//! ## Editor Extensions
//!
//! Packaged editor integrations live under `editors/` and launch `nativeview-lsp`
//! over stdio for Rust buffers:
//!
//! - **VS Code** — [`editors/vscode`](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp/editors/vscode):
//!   LSP client (`vscode-languageclient`), settings/workspace/PATH discovery, restart/status
//!   commands, and a TextMate injection grammar for `view!`, `tw!`, `recipe!`, `#[component]`,
//!   and `#[story]`.
//! - **Zed** — [`editors/zed`](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp/editors/zed):
//!   Zed WASI extension (`extension.toml` + `zed_extension_api`) registering `nativeview-lsp` for Rust.
//! - **Neovim** — [`editors/neovim`](https://github.com/nativeview/nativeview/tree/main/packages/tools/lsp/editors/neovim):
//!   Neovim 0.11+ `lsp/nativeview.lua` spec with dynamic per-root command resolution,
//!   `require("nativeview").setup()` with 0.10 fallback, and `:NativeViewLspInfo` / `:NativeViewLspRestart` commands.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod source;
pub use source::*;

#[cfg(feature = "server")]
mod classes;
#[cfg(feature = "server")]
mod index;
#[cfg(feature = "server")]
mod preview;
#[cfg(feature = "server")]
mod rope;
#[cfg(feature = "server")]
mod server;
#[cfg(feature = "server")]
mod stdio;
#[cfg(feature = "server")]
mod text;
#[cfg(feature = "server")]
mod uri;

#[cfg(feature = "server")]
pub use stdio::{read_frame, run_stdio, serve_stream, write_frame};
