# `nativeview-example-date-text-showcase`

Standalone interactive showcase colocated inside `packages/modules/date-text/example/`, built on `nativeview-view` (`view!`), `nativeview-ui`, and `nativeview-date-text` (`DateText`, `DateTextMode`, `StackTextBuf`, `write_iso8601_utc`, `DateTextTickHook`).

## What It Exercises

- **All 6 `DateTextMode` variants**:
  - `Timer` — live elapsed stopwatch or unsigned distance to/from `target_epoch_s` (`MM:SS` / `H:MM:SS`).
  - `BoundedCountdown` — countdown clamped to `0:00` once `now >= target_epoch_s` and respecting `start_epoch_s`.
  - `Relative` — compact unsigned relative duration (`45s`, `2m 30s`, `2h 15m`, `3d`).
  - `Offset` — signed relative offset (`+2m 30s`, `-45m`, `now`).
  - `Time` — UTC wall-clock time (`HH:MM`).
  - `Date` — UTC calendar date (`YYYY-MM-DD`, including leap days and negative pre-1970 epochs).
- **Timestamp presets & live epoch controls**:
  - Switch between `+2m 30s` (future countdown), `+2h 15m` (multi-hour offset), `-45m` (past timestamp clamping `BoundedCountdown` to `0:00`), `Stopwatch` (`start_epoch_s` set with `target_epoch_s = 0`), and `Fallback` (unset anchors rendering verbatim escaped fallback text and omitting `<time datetime>`).
  - Switch reference epochs (`2024-02-29 UTC`, `2030-06-21 UTC`, `1969-12-31 UTC`) and nudge the target by `-60s` / `+60s`.
  - Live comparison strip mounting all 6 `DateTextMode` nodes side by side alongside the primary display and ISO-8601 UTC metadata badges.
- **Desktop Skia, Web `<time>`, macOS SwiftUI, Flutter, Qt 6 Widgets, and GTK4 targets**:
  - Desktop Skia binary (`date-text-showcase`): opens an interactive desktop window with `DateTextSkiaSystem` + `DateTextTickHook` at `TickPriority::TIMER`, or runs deterministic CPU-Skia verification via `--headless-smoke` (with optional `--screenshot <path>`).
  - Web WASM (`--features web`): mounts `WebBackend` + `DateTextWebSystem` + `DateTextTickHook` into [`web/index.html`](./web/index.html) via `start_date_text_showcase("app")` and exposes `start_date_text_showcase_pinned` for deterministic browser tests.
  - macOS SwiftUI (`macos/`): standalone SwiftPM package rendering live `nv.date_text` nodes via `NvDateTextPaintComponent` (`NativeViewDateTextSwiftUI`) inside `NvSceneCanvasView` and `NvDateTextView` (`NativeViewDateTextApple`).
  - Flutter (`flutter/`): standalone web-safe Flutter package rendering live `nv.date_text` nodes via `NvDateTextTablePainter` (`nativeview_date_text_flutter`) inside `NvScenePainter`.
  - Qt 6 Widgets (`qt/`): standalone CMake C++20 app rendering the primary `DateText` stage and 6-mode comparison strip via `nv::date_text_qt::paint_date_text` (`QPainter`) and shared [`scenes.hpp`](./scenes.hpp).
  - GTK4 (`gtk/`): standalone CMake C++20 app rendering the primary `DateText` stage and 6-mode comparison strip via `nv::date_text_gtk::render_date_text_to_cairo` (Cairo + Pango) and shared [`scenes.hpp`](./scenes.hpp).

## Build, Run & Verify

```bash
# Rust tests (deterministic offscreen Skia pixel verification across all 6 modes, presets, epochs, and nudges)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/date-text/example/Cargo.toml

# Clippy (-D warnings)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo clippy --manifest-path packages/modules/date-text/example/Cargo.toml --all-targets -- -D warnings

# Headless Skia smoke test (with optional --screenshot <path>)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/date-text/example/Cargo.toml -- --headless-smoke

# Interactive Skia desktop window (live wall-clock DateTextTickHook)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo run --manifest-path packages/modules/date-text/example/Cargo.toml

# Web / wasm32-unknown-unknown compile check (WebBackend + DateTextWebSystem)
RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo check --manifest-path packages/modules/date-text/example/Cargo.toml --target wasm32-unknown-unknown --features web

# Build browser WASM bundle for web/index.html
(cd packages/modules/date-text/example && wasm-pack build --target web --out-dir web/pkg -- --features web)

# Live headless-Chrome wasm-bindgen-test verification (<time>, datetime, mode switches, presets, and fallback escaping)
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  RUSTC_WRAPPER= CARGO_INCREMENTAL=0 cargo test --manifest-path packages/modules/date-text/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Apple macOS SwiftUI Showcase (`macos/`)

Standalone SwiftPM package (`packages/modules/date-text/example/macos/`) mounting `NvDateTextPaintComponent` (`NativeViewDateTextSwiftUI`) inside `NvSceneCanvasView` alongside a `SwiftUI DateText` (`NvDateTextView`, `NativeViewDateTextApple`) renderer toggle. Includes controls for all 6 `DateTextMode` variants, 5 timestamp presets (including pre-1970 negative Unix epochs and unset fallback text), 3 UTC reference epochs (`2024-02-29`, `2030-06-21`, `1969-12-31`), `-60s` / `+60s` / `Reset` target nudges, and a 6-mode live comparison strip.

Run `cargo xtask codegen abi` once in a fresh checkout before building Swift or Dart packages so the gitignored `*.generated.*` ABI headers and table mirrors exist.

```bash
# Build (Swift 6, warnings as errors)
swift build --package-path packages/modules/date-text/example/macos -Xswiftc -warnings-as-errors

# Run macOS SwiftUI showcase window
swift run --package-path packages/modules/date-text/example/macos

# Run formatting, offscreen pixel verification, and snapshot borrow safety tests
swift test --package-path packages/modules/date-text/example/macos -Xswiftc -warnings-as-errors
```

## Flutter Showcase (`flutter/`)

Standalone web-safe Flutter package (`packages/modules/date-text/example/flutter/`, zero `dart:ffi` / `dart:io` imports) painting live `nv.date_text` nodes through `NvDateTextTablePainter` (`nativeview_date_text_flutter`) and `NvScenePainter` (`package:nativeview_flutter/web.dart`). Includes interactive controls for all 6 `DateTextMode` variants, 5 timestamp presets, 3 UTC reference epochs (including pre-1970 negative Unix epochs), `-60s` / `+60s` / `Reset` target nudges, and a 6-mode live comparison strip.

```bash
# Fetch dependencies, analyze, and run widget + rasterization tests
(cd packages/modules/date-text/example/flutter && flutter pub get && flutter analyze && flutter test)

# Generate a platform runner (macOS shown; substitute web/ios/android/linux/windows as needed) and launch
(cd packages/modules/date-text/example/flutter && flutter create --platforms=macos . && flutter run -d macos)
```

## Qt 6 Widgets Showcase (`qt/`)

Standalone CMake C++20 showcase (`packages/modules/date-text/example/qt/`) painting the primary `DateText` stage and 6-mode comparison strip via `nv::date_text_qt::paint_date_text` inside a custom `QWidget::paintEvent`. Supports all 6 `DateTextMode` variants, 5 timestamp presets (including unset fallback text and elapsed stopwatch), 3 UTC reference epochs (`2024-02-29`, `2030-06-21`, `1969-12-31`), and `-60s` / `+60s` / `Reset` target nudges.

Run `cargo xtask codegen abi` once in a fresh checkout before configuring CMake so the gitignored `*.generated.*` headers exist.

```bash
# Configure, build (-Wall -Wextra -Werror), and run offscreen self-test
cmake -S packages/modules/date-text/example/qt -B /tmp/nv-date-text-showcase-qt -G Ninja
cmake --build /tmp/nv-date-text-showcase-qt
ctest --test-dir /tmp/nv-date-text-showcase-qt --output-on-failure

# Launch interactive Qt 6 Widgets window
/tmp/nv-date-text-showcase-qt/date_text_qt_showcase
```

## GTK4 Showcase (`gtk/`)

Standalone CMake C++20 showcase (`packages/modules/date-text/example/gtk/`) painting the primary `DateText` stage and 6-mode comparison strip via `nv::date_text_gtk::render_date_text_to_cairo` inside a `GtkDrawingArea`. Supports all 6 `DateTextMode` variants, 5 timestamp presets, 3 UTC reference epochs (including pre-1970 negative Unix epochs), and `-60s` / `+60s` / `Reset` target nudges.

```bash
# Configure, build (-Wall -Wextra -Werror), and run Cairo offscreen self-test
cmake -S packages/modules/date-text/example/gtk -B /tmp/nv-date-text-showcase-gtk -G Ninja
cmake --build /tmp/nv-date-text-showcase-gtk
ctest --test-dir /tmp/nv-date-text-showcase-gtk --output-on-failure

# Launch interactive GTK4 window
/tmp/nv-date-text-showcase-gtk/date_text_gtk_showcase
```
