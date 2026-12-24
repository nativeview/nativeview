# nativeview_glass_dart

Pure-Dart core of `nv.glass` (`packages/modules/glass`):

- Generated `GlassTable` and `NvGlassVariant` specs and the shared `NvGlassPolicy` and `NvGlassOpticsPolicy` constants.
- `GlassProps`: resolves a table row into the optical parameters the painters use.

It uses neither `dart:ffi` nor `dart:io`, so it runs on the Dart VM and on the web. Widgets are in `nativeview_glass_flutter`.
