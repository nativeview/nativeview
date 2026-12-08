# `nativeview-clipboard` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-clipboard` across Desktop Skia, Web WASM, macOS SwiftUI, and Flutter:

- Writing, reading, and clearing UTF-8 plain text (preset snippets, custom input, and `has_text` / `hasText`),
- Writing and reading multi-format rich payloads (plain text, HTML, and RTF) and probing format presence (`ClipboardFormat`),
- Writing and reading PNG images and file lists validated against `NvClipboardPolicy` caps (8-byte PNG signature, 64 MiB PNG cap, 4096 file-entry cap, and NUL rejection),
- Displaying validation and contract rejection feedback without modifying prior clipboard contents.

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI and policy files exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (backed by `MemoryClipboard` over `OwnedHostOps<NvModClipboardHostOps>`):

```bash
cargo run --manifest-path packages/modules/clipboard/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
cargo run --manifest-path packages/modules/clipboard/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/clipboard/example/Cargo.toml -- --screenshot /tmp/clipboard-showcase.png
cargo test --manifest-path packages/modules/clipboard/example/Cargo.toml
```

## Web WASM (Rust)

Run browser verification and build the Web bundle backed by `WebClipboard`:

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/clipboard/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser

wasm-pack build packages/modules/clipboard/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/clipboard/example/web/` with any static HTTP server and open `index.html`.

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/clipboard/example/macos/` depending on `NativeViewClipboardApple`. Switch between `Apple Pasteboard` and `In-Memory Driver` in the header segmented control; `swift test` runs against the in-memory driver and an isolated named pasteboard without modifying the system general pasteboard.

```bash
swift run --package-path packages/modules/clipboard/example/macos ClipboardShowcaseApp
swift build --package-path packages/modules/clipboard/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/clipboard/example/macos -Xswiftc -warnings-as-errors
```

## Flutter

Standalone Flutter showcase in `packages/modules/clipboard/example/flutter/` depending on `nativeview_clipboard_flutter` and `nativeview_clipboard_dart`. Because the repository omits generated Flutter platform runner scaffolding, run `flutter create --platforms=macos .` (or your target platform) once locally before `flutter run`:

```bash
cd packages/modules/clipboard/example/flutter
flutter pub get
flutter analyze
flutter test
flutter create --platforms=macos .
flutter run -d macos
```
