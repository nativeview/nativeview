/// Flutter plugin entry point registering the lazy default [FlutterSplashAdapter] factory on
/// [NvServiceRegistry].
library;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_splash_dart/web.dart';

import 'adapter.dart';

/// Invoked automatically by Flutter's generated plugin registrant before `main()`, so
/// `SplashClient()` works in any fresh Flutter app with zero manual setup.
abstract final class NvSplashFlutterPlugin {
  static FlutterSplashAdapter? _adapter;
  static SplashLocalProvider? _provider;

  /// Returns the shared default [FlutterSplashAdapter] so [NvSplashOverlay] can bind to it.
  static FlutterSplashAdapter get sharedAdapter => _adapter ??= FlutterSplashAdapter();

  static void registerWith() {
    NvServiceRegistry.registerDefaultProviderFactory(
      SplashDirectConstants.serviceId,
      () => _provider ??= sharedAdapter.toLocalProvider(),
    );
  }
}
