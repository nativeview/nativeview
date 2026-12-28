# `@nativeview/nitro-ui` (`hosts/nitro-ui-kit`)

Shared bare `margelo/nitro-ui` 0.6.1 runtime kit for embeddable Native View Engine components (`nv build --target nitro-ui-pkg`).
Exports `NativeViewHost` + `NativeViewAppleHost` SwiftPM products (backed by dynamic `NvRuntime.xcframework`), registers the shared pure-Android Java host + `libnv_android_shell.so` once on `:runtime`, and provides `openNitroLink` (`nitro-links` 0.6.1 `Linking.openURL`) helpers.

Generated `export_nitro_ui` views integrate with `nitro-ui-renderer` 0.6.1 custom native view measurement (`LayoutNode(measure:)` on iOS preserving exact/zero bounds, zero-alloc `LayoutNode.Measure` on Android) and self-initiated native relayout (`invalidateLayout()` → `NLLayoutIfNeeded`).

## Build Runtime & Run Example

1. Build the shared kit runtime (`NvRuntime.xcframework` + `libnv_android_shell.so`), install kit dev dependencies, and compile the kit TypeScript output:

```bash
cargo run --locked -p nativeview-cli -- build --kit nitro-ui --platforms ios-sim,android-arm64
bun --cwd hosts/nitro-ui-kit install
bun --cwd hosts/nitro-ui-kit run build
```

2. Build the thin `embed-card` Nitro UI package:

```bash
cargo run --locked -p nativeview-cli -- build examples/embed-card --target nitro-ui-pkg --platforms ios-sim,android-arm64 --out target/embed-card-nitro-ui-pkg
```

3. Prepare, test, and run the Nitro UI 0.6.1 example:

```bash
cd hosts/nitro-ui-kit/example
bun install          # builds @nativeview/nitro-ui dist/ and runs `nitro-ui prepare`
bun run typecheck
bun run test         # runs RootProviders.test.tsx
bun run ios          # or `bun run android`
```

## Automated iOS Simulator & Android Emulator E2E

```bash
./hosts/nitro-ui-kit/e2e/run.sh
./hosts/nitro-ui-kit/e2e/run-android.sh
```
