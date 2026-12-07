# `@nativeview/rn` (`hosts/rn-kit`)

Shared React Native Fabric runtime kit for embeddable Native View Engine components (`nv build --target rn-pkg`).
Provides the `NativeViewReactNative` CocoaPod (with `NvRuntime.xcframework`), the `:nativeview_rn` Android library (pure ViewGroup, zero Jetpack Compose, with `libnv_android_shell.so`), and allows multiple NV components to coexist in one RN app with zero symbol collisions.

## Build Runtime & Run Example

1. Build the shared kit runtime (`NvRuntime.xcframework` + `libnv_android_shell.so`):

```bash
cargo run --locked -p nativeview-cli -- build --kit rn --platforms ios-sim,android-arm64
```

2. Build the thin `embed-card` RN component package:

```bash
cargo run --locked -p nativeview-cli -- build examples/embed-card --target rn-pkg --platforms ios-sim,android-arm64 --out target/embed-card-rn-pkg
```

3. Install JS dependencies and launch the React Native 0.88 Fabric example:

```bash
cd hosts/rn-kit/example
npm install
(cd ios && pod install)
npm run ios
```

For Android, pass `-PreactNativeArchitectures=arm64-v8a` when only `android-arm64` was built (or include `android-x86_64` in `--platforms` for `x86_64` emulators):

```bash
cd hosts/rn-kit/example/android
./gradlew :app:assembleDebug -PreactNativeArchitectures=arm64-v8a
```

## Automated iOS Simulator & Android Emulator E2E

```bash
./hosts/rn-kit/e2e/run.sh
./hosts/rn-kit/e2e/run-android.sh
```
