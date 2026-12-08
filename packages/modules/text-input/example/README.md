# `nativeview-example-text-input-showcase`

Standalone interactive text-input showcase colocated inside `packages/modules/text-input/example/`, built on `nativeview-view` (`view!`), `nativeview-ui` (`TextInput`), and `nativeview-text-input` (`InputKind`, `InputMode`, `AutofillHint`, `TextInputSpans`, `TextInputEvent`, `is_password_input`, `effective_multiline`).

## What It Exercises

- **5 field presets**:
  - `Plain Text` (`InputKind::Text`, `InputMode::Text`, `AutofillHint::Name`)
  - `Email` (`InputKind::Email`, `InputMode::Email`, `AutofillHint::Email`)
  - `Password` (`secure: true`, `multiline: true` — verifies `effective_multiline == false`, bullet masking on Skia, and `<input type="password">` on Web)
  - `Multiline` (`multiline: true` — multi-line editor on Skia and `<textarea>` on Web)
  - `Styled Spans` (inline `TextInputSpans` with bold color, monospace badge highlight, italic underline, and strikethrough)
- **Live toggles & controlled resets**: toggle `Secure`, `Multiline`, `Read Only`, and `Spans`, or trigger `Reset` / `Clear` (incrementing `value_gen` for controlled sync).
- **Live event telemetry**: tracks `TextInputEvent::Change` and `TextInputEvent::Submit` counts, character count, and effective mode.
- **Desktop Skia and Web `<input>` / `<textarea>` targets**:
  - Desktop Skia binary (`text-input-showcase`): opens an interactive window with `TextInputSkiaSystem`, or runs headless CPU-Skia pixel verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `TextInputWebSystem` into [`web/index.html`](./web/index.html) via `start_text_input_showcase("app")`.

## Build, Run & Verify

```bash
# Rust tests (span/preset invariants + CPU-Skia pixel and event verification)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/text-input/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/text-input/example/Cargo.toml --no-deps --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/text-input/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/text-input/example/Cargo.toml

# Web / wasm32-unknown-unknown clippy check (WebBackend + TextInputWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/text-input/example/Cargo.toml --target wasm32-unknown-unknown --features web --no-deps --all-targets -- -D warnings

# Live headless-Chrome wasm-bindgen-test verification
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/text-input/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Qt 6 Widgets Showcase (`qt/`)

Exercises `nv::text_input_qt::make_widget_text_input_component()` mounted inside a live `NvQtWidget` across all 5 presets (`QLineEdit` ↔ `QPlainTextEdit`, `Qt::InputMethodHints`, password masking + span suppression, single-line styled-span painting, multiline `QSyntaxHighlighter`, and controlled `Change`/`Submit` round-trips).

```bash
cmake -S packages/modules/text-input/example/qt -B /tmp/nv-text-input-qt-build -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/nv-text-input-qt-build -j4
ctest --test-dir /tmp/nv-text-input-qt-build --output-on-failure
/tmp/nv-text-input-qt-build/text_input_qt_showcase
```

## GTK4 Showcase (`gtk/`)

Exercises `nv::text_input_gtk::make_text_input_component()` mounted inside a live `NvGtkHost` across all 5 presets (`GtkEntry` ↔ `GtkTextView`, `GtkInputPurpose`, password masking + Pango span suppression, `PangoAttrList` / `GtkTextTag` styled spans, and controlled `Change`/`Submit` round-trips).

```bash
cmake -S packages/modules/text-input/example/gtk -B /tmp/nv-text-input-gtk-build -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/nv-text-input-gtk-build -j4
ctest --test-dir /tmp/nv-text-input-gtk-build --output-on-failure
GDK_BACKEND=none /tmp/nv-text-input-gtk-build/text_input_gtk_showcase --self-test
/tmp/nv-text-input-gtk-build/text_input_gtk_showcase
```

## Flutter Showcase (`flutter/`)

Exercises `NvCanvasView` + `NvTextInputFlutterOverlay` (`EditableText` + `NvRichTextEditingController`) alongside `NvScenePainter` + `NvTextInputTablePainter` across all 5 presets, hints, password masking/span suppression, styled spans, and controlled `Change`/`Submit`.

```bash
cd packages/modules/text-input/example/flutter
flutter pub get
flutter analyze
flutter test
flutter run -d macos
```

## macOS SwiftUI Showcase (`macos/`)

Standalone Swift 6 package exercising `NvSceneCanvasView` + `NvTextInputOverlayComponent` (`NSTextField` / `NSSecureTextField` / `NSTextView`, `NvTextInputSpans`, password masking & a11y, and controlled `Change`/`Submit` event round-trips).

```bash
cd packages/modules/text-input/example/macos
swift build
swift test
swift run TextInputShowcaseApp
```

## Android Views Showcase (`android/`)

Zero-AndroidX standalone Android Views showcase exercising `NvTextInputAndroidComponent`, `NvEditText`, `NvTextInputSpans`, and `NvSceneRenderer` across all 5 presets (`Plain Text`, `Email`, `Password` single-line + span suppression, `Multiline`, `Styled Spans`), live toggles (`Secure`, `Multiline`, `Read Only`, `Styled Spans`), controlled `Reset`/`Clear` (`valueGen`), and `EventRingWriter` `Change`/`Submit` telemetry.

```bash
./scripts/test-android.sh :nativeview-text-input-example-android:testDebugUnitTest :nativeview-text-input-example-android:assembleDebug
```
