# `@nativeview/nitro-ui` (`hosts/nitro-ui-kit`)

Shared bare `margelo/nitro-ui` 0.3.0 runtime kit for embeddable Native View Engine components (`nv build --target nitro-ui-pkg`).
Exports `NativeViewHost` + `NativeViewAppleHost` SwiftPM products (backed by dynamic `NvRuntime.xcframework`) and registers the shared pure-Android Java host + `libnv_android_shell.so` once on `:runtime`.

## Build Runtime & Run Example

1. Build the shared kit runtime (`NvRuntime.xcframework` + `libnv_android_shell.so`):

```bash
cargo run --locked -p nativeview-cli -- build --kit nitro-ui --platforms ios-sim,android-arm64
```

2. Build the thin `embed-card` Nitro UI package:

```bash
cargo run --locked -p nativeview-cli -- build examples/embed-card --target nitro-ui-pkg --platforms ios-sim,android-arm64 --out target/embed-card-nitro-ui-pkg
```

3. Prepare and run the Nitro UI 0.3.0 example:

```bash
cd hosts/nitro-ui-kit/example
bun install          # runs `nitro-ui prepare` automatically via postinstall
bun run typecheck
bun run ios          # or `bun run android`
```

## Automated iOS Simulator & Android Emulator E2E

```bash
./hosts/nitro-ui-kit/e2e/run.sh
./hosts/nitro-ui-kit/e2e/run-android.sh
```
