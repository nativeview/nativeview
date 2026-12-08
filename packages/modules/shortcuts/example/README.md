# `nativeview-example-shortcuts-showcase`

Standalone interactive keyboard shortcuts showcase colocated inside `packages/modules/shortcuts/example/`, built on `nativeview-view` (`view!`), `nativeview-ui` (`ShortcutProvider`, `ShortcutScope`, `use_shortcut`, `ShortcutHint`, `TextInput`), `nativeview-shortcuts` (`ShortcutSpec`, `ModFlags`, `PhysicalKeyCode`, `NamedShortcutKey`, `PlatformKeyStyle`, `Shortcuts`, `ShortcutBindings`), and `nativeview-shortcuts-web` (`install_shortcuts_web`).

## What It Exercises

- **Root `ShortcutProvider` publishing `nv.shortcuts` + `ShortcutBindings`**:
  - `Primary+K` (`⌘K` / `Ctrl+K`, `.allow_in_text_input()`): toggles the Command Palette modal scope.
  - `Primary+S` (`⌘S` / `Ctrl+S`, `.allow_in_text_input()`): increments the Save counter and suppresses browser Save Page synchronously via `install_shortcuts_web` (`preventDefault()`).
  - `J` / `K` (single-key navigation, suppressed while typing inside a `TextInput`): moves the active selection across 4 workspace items.
  - `Shift+/` (`?`): toggles the shortcut reference legend.
- **High-priority modal barrier `ShortcutScope(priority: 100, active: palette_open, blocks_lower_scopes: true)`**:
  - Blocks lower-scope `J` / `K` navigation while the Command Palette is open.
  - Binds `Escape` (close palette) and `Primary+Enter` (execute selected command).
- **Platform key hint formatting**: displays live `Apple` (`⌘K`, `⌘S`, `⌘↵`) and `Standard` (`Ctrl+K`, `Ctrl+S`, `Ctrl+Enter`) badges.
- **Desktop Skia & Web/WASM targets**:
  - Desktop Skia binary (`shortcuts-showcase`): opens a live window or runs `--headless-smoke` (with optional `--screenshot <path>`) verifying CPU-Skia pixels, `KeyDown` dispatch, modal barrier blocking, and `ShortcutsRuntimeInterceptor` `prevent_default`.
  - Web WASM (`--features web`): mounts `WebBackend` + `install_shortcuts_web` + `TextInputWebSystem` into [`web/index.html`](./web/index.html).

## Build, Run & Verify

```bash
# Rust tests (shortcut specs + CPU-Skia pixel, KeyDown, barrier, and runtime interceptor tests)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/shortcuts/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/shortcuts/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/shortcuts/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/shortcuts/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/shortcuts/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Live headless-Chrome wasm-bindgen-test verification (synchronous preventDefault + modal barrier)
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/shortcuts/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
