# `nativeview-clipboard` Standalone Showcase Example

Interactive cross-platform showcase exercising `nativeview-clipboard` Direct-FFI (`DirectClipboardClient` / `NV_MOD_CLIPBOARD_SERVICE_ID = 0x0010`) across Skia desktop (pure-spec `MemoryClipboard` via `OwnedHostOps<NvModClipboardHostOps>`, keeping OS ObjC/C clipboard cores strictly in host shells) and Web (`WebClipboard` via `OwnedHostBridge` + `WebDirectState` + `WebHostDrainGuard`):

- Writing & reading UTF-8 plain text (preset snippets + incrementing counter payload),
- Writing & reading rich multi-format payloads (HTML + optional RTF + plain-text fallback),
- Asynchronous reads (`read_text_async` / `read_rich_async`) bridging browser `navigator.clipboard.readText()` / `navigator.clipboard.read()`,
- Probing `has_text` and per-format presence (`ClipboardFormat::{PlainText, Html, Rtf, ImagePng, FileList}`),
- Clearing the clipboard and inspecting live status / read-back readouts.

## Run Desktop Skia Window (Direct-FFI `OwnedHostOps`)

```bash
cargo run --manifest-path packages/modules/clipboard/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/clipboard/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/clipboard/example/Cargo.toml -- --screenshot /tmp/clipboard-showcase.png
```

## Run Native Headless & Skia Verification

```bash
cargo test --manifest-path packages/modules/clipboard/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/clipboard/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/clipboard/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/clipboard/example/web/` with any static HTTP server and open `index.html`.
