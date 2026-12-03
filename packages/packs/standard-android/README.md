# Standard Android Pack (`packages/packs/standard-android`)

Standalone Android Compose pack (`dev.nve:nve-standard-android`) composing the module-free `packages/backends/android` and `packages/backends/compose` backends with the 7 standard Direct-FFI Android OS-module leaves (`app-scene`, `clipboard`, `filesystem`, `haptics`, `linking`, `secure-store`, `system-env`).

## Contents

- `NveAndroidDirectHosts`: Activity-scoped process singleton wiring the Direct-FFI OS leaves into `libnve_runtime`.
- `NveHostActivity`: reusable Compose `ComponentActivity` for bundled `libnve_app.so`, hot-reload, or `nve pair` sessions.

## Tests

```bash
packages/backends/compose/gradlew -p packages/packs/standard-android testDebugUnitTest --no-daemon
```
