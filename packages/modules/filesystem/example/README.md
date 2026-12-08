# `nativeview-filesystem` Standalone Showcase Examples

Interactive showcases exercising `nativeview-filesystem` across Desktop Skia, Apple SwiftUI (macOS & iOS Simulator), Android, Flutter, Qt 6 Widgets, and GTK4:

- Resolving all six `StandardPathKind` directories (`Data`, `Cache`, `Config`, `Temp`, `Documents`, `Downloads`),
- Opening file, directory, and save pickers (`pick_files` / `pickFiles`, `save_file` / `saveFile`) with extension filter presets and request cancellation,
- Creating, writing, reading, listing, inspecting (`stat`), and deleting files inside an isolated temporary sandbox workspace,
- Running validation probes (embedded NUL bytes, path traversal, empty paths, invalid extension filters, over-cap payloads) with structured error feedback.

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI files exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Desktop Skia window (backed by `MemoryFilesystem` over `DirectFilesystemClient`):

```bash
cargo run --manifest-path packages/modules/filesystem/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
cargo run --manifest-path packages/modules/filesystem/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/filesystem/example/Cargo.toml -- --screenshot /tmp/filesystem.png
cargo test --manifest-path packages/modules/filesystem/example/Cargo.toml
```

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/filesystem/example/macos/` depending on `NativeViewFilesystemApple`. Switch between `Apple Host` (live `NSFileManager` / `NSOpenPanel` / `NSSavePanel`) and `Simulated Picker` in the header bar to test picker flows and cancellation without modal panels.

```bash
swift run --package-path packages/modules/filesystem/example/macos FilesystemShowcaseApp
swift build --package-path packages/modules/filesystem/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/filesystem/example/macos -Xswiftc -warnings-as-errors
```

## Apple iOS Simulator (`ios/`)

Standalone iOS Simulator `.app` bundle in `packages/modules/filesystem/example/ios/` mounting the shared `ShowcaseKit` (`FilesystemShowcaseView`) over `AppleFilesystemHost` (`NSFileManager` / `UIDocumentPickerViewController`). `StandardPathKind.downloads` reports `Unsupported` on iOS; switch between `Apple Host` and `Simulated Picker` in the header to test picker flows and cancellation without presenting a system picker sheet.

```bash
# Build NvFilesystemShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/filesystem/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/filesystem/example/ios/build/NvFilesystemShowcase.app
xcrun simctl launch booted io.github.nativeview.filesystem-showcase
```

## Android

Standalone Gradle Android application in `packages/modules/filesystem/example/android/` depending on `nativeview-filesystem-android` (`AndroidFilesystemHost`) with pure `android.app.Activity` / Android SDK Views (zero AndroidX in `main` source). Exercises all six `StandardPathKind` directories, app-private sandboxed read/write/exists/list/delete operations, Storage Access Framework picker/save intents with `onActivityResult` forwarding, validation probes, and generated wire round-trips.

Run Robolectric unit tests and assemble the debug APK (requires JDK 17+ and Android SDK 36):

```bash
JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
ANDROID_HOME="$HOME/Library/Android/sdk" \
./gradlew -p packages/modules/filesystem/example/android testDebugUnitTest assembleDebug --no-daemon --console=plain
```

## Qt 6 Widgets (`qt/`)

Standalone CMake C++20 Qt 6 Widgets showcase (`packages/modules/filesystem/example/qt/`) wired directly to `nv::filesystem_qt::QtFilesystemHost` (`QStandardPaths` and non-blocking `QFileDialog::open()` with `cancel()`), sharing standard-path descriptors, filter sanitization probes, generated C-ABI/wire checks, and an RAII temporary sandbox round-trip with `gtk/` via `presets.hpp`:

```bash
cmake -S packages/modules/filesystem/example/qt -B packages/modules/filesystem/example/qt/build
cmake --build packages/modules/filesystem/example/qt/build
QT_QPA_PLATFORM=offscreen ctest --test-dir packages/modules/filesystem/example/qt/build --output-on-failure
packages/modules/filesystem/example/qt/build/filesystem_qt_showcase
```

On macOS with Homebrew Qt 6, pass `-DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt` (or `/opt/homebrew/opt/qtbase`) if Qt 6 is not already on `CMAKE_PREFIX_PATH`.

## GTK4 (`gtk/`)

Standalone CMake C++20 GTK4 showcase (`packages/modules/filesystem/example/gtk/`) wired directly to `nv::filesystem_gtk::GtkFilesystemHost` (GLib XDG standard paths and async `GtkFileDialog` with `GCancellable` cancellation):

```bash
cmake -S packages/modules/filesystem/example/gtk -B packages/modules/filesystem/example/gtk/build
cmake --build packages/modules/filesystem/example/gtk/build
ctest --test-dir packages/modules/filesystem/example/gtk/build --output-on-failure
packages/modules/filesystem/example/gtk/build/filesystem_gtk_showcase
```

## Flutter

Standalone Flutter showcase in `packages/modules/filesystem/example/flutter/` depending on `nativeview_filesystem_dart` (`DartFilesystemHost` and an in-memory driver toggle). Because the repository omits generated Flutter platform runner scaffolding, run `flutter create --platforms=macos .` (or your target platform) once locally before `flutter run`:

```bash
cd packages/modules/filesystem/example/flutter
flutter pub get
flutter analyze
flutter test
flutter create --platforms=macos .
flutter run -d macos
```
