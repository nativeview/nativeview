# `nativeview-gauge-example-android`

Standalone Android Views showcase for `nativeview-gauge-android`, hosting `NvGaugeAndroidComponent` inside `NvSceneRenderer` with zero AndroidX runtime dependencies.

## What It Exercises

- **Side-by-side Circular and Linear gauges**: renders `CIRCULAR` / `CIRCULAR_CAPACITY` and `LINEAR` / `LINEAR_CAPACITY` `nv.gauge` nodes through `NvGaugeAndroidComponent` and `GaugeCanvasPainter`.
- **Value stepping**: discrete fill presets across `0%`, `25%`, `50%`, `75%`, and `100%`.
- **Custom numeric range**: toggles between `0..100` (`%`) and `-20..120` (`°C`) bounds normalized via `GaugeModel.normalize`.
- **Explicit vs inherited tint**: switches between `Ocean`, `Emerald`, `Amber`, and `Inherited` (omitting `Gauge.TINT` so foreground fill and track inherit the ancestor `Typography.COLOR`).

## Run Tests

From the repository root (after generating ABI bindings with `cargo xtask codegen abi` if not already present):

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon :nativeview-gauge-example-android:testDebugUnitTest
```

Or build the standalone debug APK from the repository root:

```bash
./gradlew -p packages/modules/gauge/example/android assembleDebug
```
