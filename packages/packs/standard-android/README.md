# Standard Android Pack (`packages/packs/standard-android`)

Standalone Android Compose pack (`io.github.nativeview:nativeview-standard-android`) composing the module-free `packages/backends/android` and `packages/backends/compose` backends with the 7 standard Direct-FFI Android OS-module leaves (`app-scene`, `clipboard`, `filesystem`, `haptics`, `linking`, `secure-store`, `system-env`).

## Contents

- `NvAndroidDirectHosts`: Activity-scoped process singleton wiring the Direct-FFI OS leaves into `libnv_runtime`.
- `NvHostActivity`: reusable Compose `ComponentActivity` for bundled `libnv_app.so`, hot-reload, or `nv pair` sessions.

## Tests

```bash
packages/backends/compose/gradlew -p packages/packs/standard-android testDebugUnitTest --no-daemon
```
