# macOS Native AppKit Host Shell (`hosts/macos-shell`)

Native macOS AppKit host shell and embeddable `react-native-macos` component view over
**`libnv_runtime`** (`nv::runtime` from `cxx/cmake/NvRuntime.cmake`). The runtime hosts the app
(`nv_get_interface`), reconciles, lays out (native `NSString` text measurement), and pairs; the
shared `packages/backends/apple` backend (`nv::backend_apple`) realizes its zero-copy scene as native views.

## Components

1. **Embeddable AppKit / RN-macOS view (`RCTNvMacComponentView`)**: subclasses
   `RCTViewComponentView` under `-DNV_WITH_RN_FABRIC=1` (else `NSView`), flipped top-left layout,
   realizes `NSTextField` / `NSSecureTextField` / `NvAppleImageView` / `NSScrollView` / container
   views per node from the generated core tables, forwards clicks, text (IME-safe), focus, submit,
   and scroll input, and emits outbound app events.
2. **Multi-window manager (`NvMacWindowManager` in `packages/backends/apple`)**: one runtime surface per window, modal blocking,
   close vetoes, cascading close (wired to `AppleAppSceneHost` via `<nv/os_modules/apple_app_scene_wiring.hpp>`).
3. **Runnable desktop host (`main.mm`)**: `--dylib <path>` (Tier-2 reload keeps state), the built-in
   demo app (`packages/backends/apple/include/nv/apple/demo_app.hpp`), and `--pair-connect <nv://pair?...> [--pair-token]`.
   An `.app` bundle, or `--frame0 <path>`, shows the first frame cached by the last run before the app is loaded.

## Build & Test

```bash
cargo run --locked -p nativeview-cli -- codegen abi
cmake -S hosts/macos-shell -B hosts/macos-shell/build -G Ninja
cmake --build hosts/macos-shell/build        # builds libnv_runtime via cargo on demand
ctest --test-dir hosts/macos-shell/build --output-on-failure

# Real Rust apps (as scripts/check-all.sh runs them):
NV_TEST_KITCHEN_SINK_DYLIB=target/debug/libnativeview_example_kitchen_sink.dylib \
NV_TEST_STUDIO_DYLIB=target/debug/libnativeview_studio_workspace.dylib \
  hosts/macos-shell/build/nv_macos_shell_test

./hosts/macos-shell/build/nv_macos_shell --dylib target/debug/libmy_app.dylib
```