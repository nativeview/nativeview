# `nativeview-charts-example-android`

Standalone Android Views showcase for `nativeview-charts-android`, hosting `NvChartsAndroidComponent` inside `NvSceneRenderer` with zero AndroidX runtime dependencies.

## What It Exercises

- **All 7 `ChartModel.Kind` visualizations**: `Line`, `Area`, `Bar`, `StackedBar`, `Sparkline`, `Treemap`, and `Heatmap`.
- **Y-axis scaling**: toggles between `ChartModel.AxisScale.LINEAR` and `ChartModel.AxisScale.LOG10` on Cartesian kinds (`Line`, `Area`, `Bar`, `StackedBar`) and disables the control on non-Cartesian kinds (`Sparkline`, `Treemap`, `Heatmap`).
- **Palettes**: switches between `Dark`, `Light`, and `Ocean` `nv.res.chart_palette` payloads without re-encoding `nv.res.chart_spec`.
- **Live dataset updates**: deterministic dataset perturbation (`Update Data` / `Reset Data`) updating the `nv.res.chart_spec` resource and repainting `NvAndroidPaintView` via `ChartPainter`.

## Run Tests

From the repository root (after generating ABI bindings with `cargo xtask codegen abi` if not already present):

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon :nativeview-charts-example-android:testDebugUnitTest
```

Or build the standalone debug APK from the repository root:

```bash
./gradlew -p packages/modules/charts/example/android assembleDebug
```
