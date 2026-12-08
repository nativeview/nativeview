# `nativeview_native_component_showcase`

Standalone Flutter showcase exercising `nativeview_native_component_flutter` (`NvNativeComponentFlutterOverlay`, `NvNativeComponentRegistry`, `NvNativeComponentPlaceholder`) over a live `NvCanvasView` + `NvSceneTree`.

## What It Demonstrates

- **Registered `RatingCard` component** matching `../specs/RatingCardNativeComponent.ts`:
  - Decodes `NvBinValue` props (`title`, `rating`, `maxRating`, `interactive`, `variant`, `accentColor`, `highlightOpacity`) from `NativeComponentTable.propsResourceKind` payloads.
  - Emits `onRate` (`{rating, previousRating, source}`) and `onReset` back through `NvNativeComponentEmit` as non-bubbling custom events to the host scene handler, updating scene props and the live event log.
  - Preserves mounted widget `State` across props updates (`didUpdateWidget`) when the component name is unchanged.
- **Unregistered placeholder & live host swapping**:
  - Mounts `LegacyUnregisteredBanner` as an unregistered `nv.native_component` node rendering `NvNativeComponentPlaceholder`.
  - Controls toggle registration of `LegacyUnregisteredBanner` in `NvNativeComponentRegistry` or swap the secondary node's component name between `LegacyUnregisteredBanner` and registered `StatusBanner`.

## Running Locally

```bash
# Ensure generated Dart ABI mirrors are up to date (from repo root)
cargo xtask codegen abi

# Fetch dependencies, analyze, and run widget tests
cd packages/modules/native-component/example/flutter
flutter pub get
flutter analyze
flutter test
```
