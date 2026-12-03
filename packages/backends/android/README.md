# Android Views Backend (`packages/backends/android`)

Module-free pure Android Views backend (`dev.nve:nve-backend-android`, Java 11 bytecode) over `dev.nve:nve-host-java`. Contains zero Jetpack Compose and zero `packages/modules/*` dependencies.

## Contents

- `NveAndroidViewSurface`, `NveSceneRenderer`, `NveViewNode`, `NveViewStyle`, `NveTextMeasurer`, `NveTextInputs`, `NveEditText`, `NveOverlayLayer`, `NveBackCloseRequest`, `NveWindowInsetsBridge`
- `NveBitmapCache`, `NveNativeImageCache`, `NveResourceViews` (X9 `NveImageCache` bridge)
- Transitional `NveCanvasView` and `NveSvgView` (evicted to `packages/modules/{canvas,svg}/android` in M4-2)

## Tests

```bash
packages/backends/compose/gradlew -p packages/backends/android testDebugUnitTest --no-daemon
```
