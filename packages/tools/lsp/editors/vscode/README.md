# NativeView for Visual Studio Code

VS Code extension connecting Rust files to `nativeview-lsp` for utility class completion, diagnostics, quick fixes, hover previews, color swatches, and TextMate syntax injection for `view!`, `tw!`, `recipe!`, `#[component]`, and `#[story]`.

## Installation & Build

```bash
cd packages/tools/lsp/editors/vscode
npm install
npm run compile
```

To test locally in VS Code, open this folder and press **F5** (Extension Development Host), or package a `.vsix` with `npx @vscode/vsce package`.

## Server Discovery Order

1. `nativeview.lsp.path` setting (explicit absolute/workspace-relative path or executable name on `PATH`)
2. Workspace `target/release/nativeview-lsp` or `target/debug/nativeview-lsp`
3. `nativeview-lsp` on `PATH`

## Settings

| Setting | Default | Purpose |
| :--- | :--- | :--- |
| `nativeview.lsp.enable` | `true` | Enable or disable `nativeview-lsp` |
| `nativeview.lsp.path` | `""` | Explicit path to the `nativeview-lsp` binary |
| `nativeview.lsp.args` | `[]` | Extra CLI arguments passed to the server |
| `nativeview.lsp.trace.server` | `"off"` | Protocol trace level (`off`, `messages`, `verbose`) |

## Commands

- **NativeView: Restart Language Server** (`nativeview.lsp.restart`)
- **NativeView: Show Language Server Status** (`nativeview.lsp.status`)
