# NativeView for Zed

Zed editor extension wiring Rust buffers to `nativeview-lsp` for utility class completion, diagnostics, hover previews, color swatches, and quick fixes.

## Install as a Dev Extension

1. Build or install `nativeview-lsp` (`cargo build --release -p nativeview-lsp` or `cargo install nativeview-lsp`).
2. In Zed, open the Command Palette and run **zed: install dev extension**.
3. Select `packages/tools/lsp/editors/zed`.

## Server Discovery Order

Zed extensions execute inside a WASI sandbox and resolve executables strictly through Zed's host-bridged APIs:

1. `lsp.nativeview-lsp.binary.path` in Zed `settings.json` (recommended when pointing to a local `target/release/nativeview-lsp` build)
2. `nativeview-lsp` on `PATH` (via `worktree.which`)

## Custom Binary Configuration

```json
{
  "lsp": {
    "nativeview-lsp": {
      "binary": {
        "path": "/path/to/nativeview-lsp",
        "arguments": []
      }
    }
  }
}
```
