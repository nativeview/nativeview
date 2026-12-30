# Examples

## Runnable

- **[`kitchen-sink`](kitchen-sink/)** (`nativeview-example-kitchen-sink`) — Flagship interactive component gallery showcasing every `nativeview-ui` widget, Dark/Light theming, `Compact`/`Comfortable`/`Spacious` `UiDensity`, live `nativeview-i18n` locales & RTL, overlays, 1k `VirtualList`, `NV_DRAW1` Canvas, `UiErrorBoundary` recovery, and versioned binary state snapshots (`rlib` + `cdylib` for native hosts & Tier-2 hot-swap).
- **[`crm`](crm/)** (`nativeview-example-crm`) — The small CRM of the demos as an app of its own. Its tasks, deals, companies and people are lists, a board and galleries made of `CollectionView`. The parts stand in a bar on a phone and in a sidebar on a computer.
- **[`studio-workspace`](studio-workspace/)** (`nativeview-studio-workspace`) — Flagship **Aether Workspace** (local-first issue board, `# engineering` / `# design-sync` channels, live layout/frame stress metrics) paired with a docked, toggleable **NV Studio** meta-workbench (live accent/radius/density self-patching, X-Ray Flexbox HUD, deterministic time-travel scrubber, and Tier-2 `cdylib` state preservation).
- **[`widgets` example](../packages/modules/widgets/example/)** (`nativeview-example-widgets-demo`) — Colocated cross-platform OS widgets reference app (`todos`, `focus`, `status` exercising `nativeview-widgets`, `nativeview-toggle`, `nativeview-progress`, `nativeview-date-text`, `nativeview-gauge`, `nativeview-svg`) with runnable iOS Simulator `.app` + WidgetKit `.appex` (`ios/build-simulator.sh`), zero-AndroidX Android Emulator APK (`android/build-apk.sh`), and Windows 11 Adaptive Cards 1.5 / MSIX provider (`windows/build.ps1`).

```bash
# Kitchen Sink component gallery example
cargo build -p nativeview-example-kitchen-sink
cargo test -p nativeview-example-kitchen-sink-app
cargo nv dev --package nativeview-example-kitchen-sink --watch examples/kitchen-sink/src

# The CRM, on an iPhone simulator, an Android emulator or this computer
cargo nv run -p nativeview-example-crm -t ios-sim
cargo nv run -p nativeview-example-crm -t android
cargo build -p nativeview-example-crm && cargo run -p nativeview-skia-shell -- target/debug/libnativeview_example_crm.dylib --no-ws

# Studio Workspace flagship example (single cdylib across every native host)
cargo build -p nativeview-studio-workspace
cargo test -p nativeview-studio-workspace-app

# Launch on native macOS AppKit host
./hosts/macos-shell/build/nv_macos_shell --dylib target/debug/libnativeview_studio_workspace.dylib

# Launch on native Qt 6 host
./hosts/qt-shell/build/nv_qt_shell --dylib target/debug/libnativeview_studio_workspace.dylib --width 960 --height 640

# Launch on Skia Desktop shell (with live hot-reload support)
cargo run -p nativeview-skia-shell -- target/debug/libnativeview_studio_workspace.dylib --no-ws
```

## Flagship Vision

### Local-First Workspace & Messaging Suite

Linear × Notion × Slack in one ~15 MB binary: `<50 ms` cold start, `<40 MB` RAM, 120fps 100k-item views, and real native OS text, IME, and accessibility across macOS, Windows, Linux, iOS, and Android — paired with instant zero-install Web WASM share links and native-speed `nv_get_interface` user plugins.

### NV Studio (Meta Workbench)

The self-hosting workbench used to build it: side-by-side live native surfaces (AppKit, WinUI, Qt 6, GTK4, iOS/Android Fabric, WASM), live Taffy/Yoga + X-Ray HUD toggle, Cmd-click Tier-1 (`<2 ms`) / Tier-2 (`<300 ms`) self-editing hot-reload, deterministic `CommandBuffer` time-travel replay, and ~10 KB/s binary delta live pairing.
