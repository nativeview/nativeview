-- Neovim 0.11+ native `vim.lsp.config` specification for `nativeview-lsp`.
-- Enable with: `vim.lsp.enable("nativeview")`

local ok, nativeview = pcall(require, "nativeview")
local cmd = ok and nativeview.make_cmd() or { "nativeview-lsp" }

return {
  cmd = cmd,
  filetypes = { "rust" },
  root_markers = { "nativeview.toml", "Cargo.toml", ".git" },
  workspace_required = false,
}
