# `nativeview-widgets-chrono-archive`

Experimental opt-in compiler from `NvSceneView` to Apple `.chrono-timeline` `DisplayList` Protobuf archives.

Strictly opt-in and never linked into App Store widget extension builds (`NativeViewWidgetsProviderApple` and `NativeViewWidgetsHostApple` have zero dependency on this crate).

Enable features as needed when compiling timelines offline or on-device outside `.appex` targets.

## Scope

- Depends on `nativeview-abi` and `nativeview-store`.
- Kept separate from `packages/modules/widgets` so extension binaries stay minimal.
