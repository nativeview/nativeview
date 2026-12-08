# `nativeview-adaptive-paint-example-android`

Standalone zero-AndroidX Android Views showcase for `nativeview-adaptive-paint-android`.

## What It Exercises

- Live Android Light and Dark framework themes (`Theme.DeviceDefault.Light` and `Theme.DeviceDefault`) resolved through `AndroidSystemPalette` implementing `AdaptivePaintResolver.SystemColorLookup` across all 16 non-`NONE` `NvAdaptivePaintTables.Values.SystemColor` roles.
- 4-word sparse `nv.adaptive_paint` row packing via `AdaptivePaintResolver.packRow(...)` and `NvAdaptivePaintTables.AdaptivePaint`.
- Interactive 3-tier precedence resolution (`SystemColor` > explicit Light/Dark pair with `SemanticTone` > fixed RGBA) using `AdaptivePaintResolver.resolveBackground`, `resolveForeground`, and `resolveBorder`.
- NativeView packed `RGBA8888` to Android `ARGB8888` conversion via `Rgba.toArgb(...)`.

## Verification

Run the Robolectric `@GraphicsMode(NATIVE)` test suite and build the debug APK from the repository root:

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon \
  :nativeview-adaptive-paint-example-android:testDebugUnitTest \
  :nativeview-adaptive-paint-example-android:assembleDebug
```
