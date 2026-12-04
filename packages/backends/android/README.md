# Android Views Backend (`packages/backends/android`)

Module-free pure Android Views backend (`dev.nve:nve-backend-android`, Java 11 bytecode) over `dev.nve:nve-host-java`. Contains zero Jetpack Compose and zero `packages/modules/*` dependencies.

## Contents

- `NveAndroidViewSurface`, `NveSceneRenderer`, `NveComponentSync`, `NveViewNode`, `NveViewStyle`, `NveTextMeasurer`, `NveTextInputs`, `NveEditText`, `NveOverlayLayer`, `NveBackCloseRequest`, `NveWindowInsetsBridge`
- Pluggable component registry (`NveAndroidComponentRegistry`, `NveAndroidPaintComponent`, `NveAndroidNativeViewComponent`, `NveAndroidPaintView`, `ResourcePaintTableCache`); standard component leaves (`image`, `svg`, `canvas`, `toggle`, `gauge`, `progress`, `date-text`, `charts`) live in `packages/modules/*/android`

## Tests

```bash
packages/backends/compose/gradlew -p packages/backends/android testDebugUnitTest --no-daemon
```
