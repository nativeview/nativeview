# `nativeview_splash_flutter`

Flutter splash overlay widget (`NvSplashOverlay`) and `FlutterSplashAdapter` implementing `SplashPlatformAdapter` from `nativeview_splash_dart`.

- Wrap your app root in `NvSplashOverlay(adapter: adapter, backgroundColor: ..., image: ..., child: app)`.
- Bind `adapter` to `DartSplashHost(adapter: adapter)` or `NvDirectOsModules(splashAdapter: adapter)`.
- Respects `MediaQuery.disableAnimations` (reduced motion) and measures live `RenderBox` icon geometry for `metrics()`.
