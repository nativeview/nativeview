# `nativeview-native-component-example-android`

Standalone Android Views showcase for `nativeview-native-component-android`, hosting `NvNativeComponentAndroidComponent` and `NvNativeComponentRegistry` inside `NvSceneRenderer` with zero AndroidX runtime dependencies.

## What It Exercises

- **`RatingCard` native factory (`specs/RatingCardNativeComponent.ts`)**: registers a real Android `View` factory (`RatingCardFactory`) in `NvNativeComponentRegistry` that decodes `NvBinValue` props (`title`, `rating`, `maxRating`, `interactive`, `variant`, `accentColor`, `highlightOpacity`) and updates the existing `RatingCardView` in place without recreating it.
- **Structured custom events (`onRate` / `onReset`)**: tapping stars or `Reset` inside `RatingCardView` emits non-bubbling custom events through `NvNativeComponentFactory.Emitter` -> `EventRingWriter` -> `FrameHost.send` -> `EventRingReader`, decoding `{rating, previousRating, source}` into live state and telemetry.
- **Unregistered placeholder fallback**: mounts an unregistered `LegacyUnregisteredBanner` node in the same `NvSceneView` frame so `NvNativeComponentAndroidComponent` renders the shared placeholder from `NvNativeComponentSupport`.
- **Interactive prop controls**: toggles `interactive` (with opacity feedback), cycles `variant` (`detailed` / `compact`), cycles `title`, and updates `accentColor` (`Amber`, `Emerald`, `Sky`).

## Run Tests and Build APK

From the repository root (after generating ABI bindings with `cargo xtask codegen abi` if not already present):

```bash
./scripts/test-android.sh --max-workers=2 --no-daemon \
  :nativeview-native-component-example-android:testDebugUnitTest \
  :nativeview-native-component-example-android:assembleDebug
```
