# Android Views Backend (`packages/backends/android`)

Module-free pure Android Views backend (`io.github.nativeview:nativeview-backend-android`, Java 11 bytecode) over `io.github.nativeview:nativeview-host-java`. Contains zero Jetpack Compose and zero `packages/modules/*` dependencies.

## Contents

- `NvAndroidViewSurface`, `NvSceneRenderer`, `NvComponentSync`, `NvViewNode`, `NvViewStyle`, `NvTextMeasurer`, `NvOverlayLayer`, `NvBackCloseRequest`, `NvWindowInsetsBridge`
- Pluggable component registry (`NvAndroidComponentRegistry`, `NvAndroidPaintComponent`, `NvAndroidNativeViewComponent`, `NvAndroidPaintView`, `ResourcePaintTableCache`); standard component leaves (`image`, `svg`, `canvas`, `toggle`, `gauge`, `progress`, `date-text`, `charts`) live in `packages/modules/*/android`

## Tests

```bash
packages/backends/compose/gradlew -p packages/backends/android testDebugUnitTest --no-daemon
```
