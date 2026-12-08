# `nativeview-clipboard` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-clipboard` across Desktop Skia, Web WASM, macOS & iOS Simulator SwiftUI, Android, Flutter, Qt 6 Widgets, and GTK4:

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

## Apple iOS Simulator Showcase (`ios/`)

Standalone iOS Simulator `.app` bundle (`packages/modules/clipboard/example/ios/`) mounting the shared `ShowcaseKit` (`ClipboardShowcaseView`) over `AppleClipboardHost` (`UIPasteboard`) and `InMemoryClipboardHost`. Exercises UTF-8 plain text, multi-format rich payloads (plain, HTML, RTF), PNG image write/read with preview, file URI lists, `hasText` / `hasFormat` probes across all 5 `ClipboardFormat` variants, and `NvClipboardPolicy` contract validation rejection probes.

```bash
# Build NvClipboardShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/clipboard/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/clipboard/example/ios/build/NvClipboardShowcase.app
xcrun simctl launch booted io.github.nativeview.clipboard-showcase
```

## Android (`android/`)

Standalone Android application (`packages/modules/clipboard/example/android/`) wired directly to `AndroidClipboardHost` (`ClipboardManager`) and the generated `NvClipboardPolicy` limits, with a zero-AndroidX `ShowcaseFileProvider` (`content://`) for PNG staging. Exercises plain text write/read/clear, rich text (plain + HTML), PNG image write/read, file URI lists, `hasText` / `hasFormat` probes across all 5 `ClipboardFormat` variants, and contract validation rejection probes.

```bash
# Run Robolectric unit tests and assemble the debug APK
./scripts/test-android.sh \
  :nativeview-clipboard-example-android:testDebugUnitTest \
  :nativeview-clipboard-example-android:assembleDebug

# Install on a connected device or emulator
adb install -r packages/modules/clipboard/example/android/build/outputs/apk/debug/nativeview-clipboard-example-android-debug.apk
```

## Qt 6 Widgets (`qt/`)

Standalone CMake C++20 Qt 6 Widgets showcase (`packages/modules/clipboard/example/qt/`) wired directly to `nv::clipboard_qt::QtClipboardHost` (`QClipboard`, `QMimeData`) and generated `NvClipboardPolicy` caps, sharing sample payloads and probes with `gtk/` via `presets.hpp`:

```bash
cmake -S packages/modules/clipboard/example/qt -B packages/modules/clipboard/example/qt/build
cmake --build packages/modules/clipboard/example/qt/build
QT_QPA_PLATFORM=offscreen ctest --test-dir packages/modules/clipboard/example/qt/build --output-on-failure
packages/modules/clipboard/example/qt/build/clipboard_qt_showcase
```

On macOS with Homebrew Qt 6, pass `-DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt` during configure.

## GTK4 (`gtk/`)

Standalone CMake C++20 GTK4 showcase (`packages/modules/clipboard/example/gtk/`) wired directly to `nv::clipboard_gtk::GtkClipboardHost` (`GdkClipboard`) and generated `NvClipboardPolicy` caps:

```bash
cmake -S packages/modules/clipboard/example/gtk -B packages/modules/clipboard/example/gtk/build
cmake --build packages/modules/clipboard/example/gtk/build
ctest --test-dir packages/modules/clipboard/example/gtk/build --output-on-failure
packages/modules/clipboard/example/gtk/build/clipboard_gtk_showcase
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
