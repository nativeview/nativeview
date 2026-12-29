# NativeView for Neovim

Neovim plugin wiring Rust buffers to `nativeview-lsp` with native Neovim 0.11+ `vim.lsp.config` / `vim.lsp.enable` support and a Neovim 0.10 `vim.lsp.start` fallback.

## Install

### Neovim 0.11+ (`lazy.nvim`)

```lua
{
  dir = "/path/to/native-view-engine/packages/tools/lsp/editors/neovim",
  ft = { "rust" },
  config = function()
    require("nativeview").setup()
  end,
}
```

Or enable the built-in `lsp/nativeview.lua` spec directly once the plugin is on your `runtimepath`:

```lua
vim.lsp.enable("nativeview")
```

### `packer.nvim`

```lua
use({
  "/path/to/native-view-engine/packages/tools/lsp/editors/neovim",
  ft = { "rust" },
  config = function()
    require("nativeview").setup()
  end,
})
```

### Neovim 0.12 `vim.pack`

The Neovim plugin lives in the `packages/tools/lsp/editors/neovim` subdirectory of the repository, so add that subdirectory to `runtimepath` after fetching the repo:

```lua
vim.pack.add({
  { src = "https://github.com/nativeview/nativeview", name = "nativeview" },
})
local repo = vim.fn.stdpath("data") .. "/site/pack/core/opt/nativeview"
vim.opt.rtp:append(repo .. "/packages/tools/lsp/editors/neovim")
vim.lsp.enable("nativeview")
```

## Server Discovery Order

Resolved dynamically per buffer/workspace root (`nativeview.toml`, `Cargo.toml`, or `.git`):

1. `opts.cmd` passed to `require("nativeview").setup({ cmd = { ... } })` or `vim.lsp.config("nativeview", { cmd = ... })`
2. Project `target/release/nativeview-lsp` or `target/debug/nativeview-lsp`
3. `nativeview-lsp` on `PATH`

## Commands

- `:NativeViewLspInfo` — show attached client id, root directory, and resolved command
- `:NativeViewLspRestart` — stop and restart `nativeview-lsp` without clobbering `vim.lsp.config` overrides
