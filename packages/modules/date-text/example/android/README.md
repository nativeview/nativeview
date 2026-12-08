# `nativeview-date-text-example-android`

Standalone Android Views showcase for `nativeview-date-text-android`, hosting `NvDateTextAndroidComponent` inside `NvSceneRenderer` with zero AndroidX runtime dependencies.

## What It Exercises

- **All 6 `DateTextMode` variants**: switches the primary `nv.date_text` display and renders a live 6-mode comparison strip (`Timer`, `BoundedCountdown`, `Relative`, `Offset`, `Time`, `Date`) through `NvDateTextAndroidComponent` and `DateTextCanvasPainter`.
- **Timestamp presets**: steps across `+2m 30s`, `+2h 15m`, `-45m`, elapsed stopwatch (`target = 0`), and unset fallback (`<no deadline>`).
- **Deterministic UTC reference epochs**: switches between `2024-02-29` (`1709215509`), `2030-06-21` (`1908273600`), and `1969-12-31` (`-1`, exercising pre-1970 negative Unix epoch timestamps).
- **Target nudging and typography inheritance**: adjusts targets by `-60s` / `+60s` / `Reset` and renders primary (`#38BDF8`, 34dp bold) and comparison strip (`#F8FAFC` / active `#38BDF8`, 14dp bold) text via `NvTables.Typography`.

## Run Tests

From the repository root (after generating ABI bindings with `cargo xtask codegen abi` if not already present):

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon :nativeview-date-text-example-android:testDebugUnitTest
```

Or build the standalone debug APK from the repository root:

```bash
./gradlew -p packages/modules/date-text/example/android assembleDebug
```
