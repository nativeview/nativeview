# `nativeview-filesystem` Standalone Showcase Examples

Interactive showcases exercising `nativeview-filesystem` across Desktop Skia, Apple SwiftUI (macOS), and Flutter:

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
