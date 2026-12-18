/// Flutter plugin entry point registering the lazy default [FlutterSystemEnvAdapter] and
/// [NvLocalEventHub] on [NvServiceRegistry].
library;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_system_env_dart/web.dart';

import 'observer.dart';

/// Invoked automatically by Flutter's generated plugin registrant before `main()`, so
/// `SystemEnvClient()` (both methods and `themeChanged` / `localeChanged` streams) works in
/// any fresh Flutter app with zero manual setup.
abstract final class NvSystemEnvFlutterPlugin {
  static FlutterSystemEnvAdapter? _adapter;
  static NvLocalEventHub? _hub;

  static FlutterSystemEnvAdapter _ensureAdapter() => _adapter ??= FlutterSystemEnvAdapter();

  static NvLocalEventHub _ensureHub() {
    final existing = _hub;
    if (existing != null) return existing;
    final hub = NvLocalEventHub();
    _ensureAdapter().startObservingHub(hub);
    _hub = hub;
    return hub;
  }

  static void registerWith() {
    NvServiceRegistry.registerDefaultProviderFactory(
      SystemEnvDirectConstants.serviceId,
      _ensureAdapter,
    );
    NvServiceRegistry.registerDefaultEventTransportFactory(
      SystemEnvDirectConstants.serviceId,
      _ensureHub,
    );
  }
}
