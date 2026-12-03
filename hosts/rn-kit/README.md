# `@nve/react-native` (`hosts/rn-kit`)

Shared React Native Fabric runtime kit for embeddable Native View Engine components (`nve build --target rn-pkg`).
Provides the `NveReactNative` CocoaPod (with `NveRuntime.xcframework`), the `:nve_react-native` Android library (pure ViewGroup, zero Jetpack Compose, with `libnve_android_shell.so`), and allows multiple NVE components to coexist in one RN app with zero symbol collisions.

## Build Runtime & Run Example

1. Build the shared kit runtime (`NveRuntime.xcframework` + `libnve_android_shell.so`):

```bash
cargo run --locked -p nve-cli -- build --kit rn --platforms ios-sim,android-arm64
```

2. Build the thin `embed-card` RN component package:

```bash
cargo run --locked -p nve-cli -- build examples/embed-card --target rn-pkg --platforms ios-sim,android-arm64 --out target/embed-card-rn-pkg
```

3. Install JS dependencies and launch the React Native 0.88 Fabric example:

```bash
cd hosts/rn-kit/example
npm install
npx pod-install ios
npm run ios   # or npm run android
```
