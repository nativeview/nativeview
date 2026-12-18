import 'dart:async';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart';

/// Minimal standalone [NvServiceTransport] for running without a live runtime handle.
/// In a runtime-hosted app, pass `session.routerTransport()` (`NvRuntimeRouterTransport`).
final class _ExampleSystemEnvTransport implements NvServiceTransport {
  final _ctrl = StreamController<NvRawHostEvent>.broadcast();

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) =>
      throw DirectException(ModStatus.unsupported.code, 'use in-process host');

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => _ctrl.stream;

  void pushTheme(RawThemeSnapshot snapshot) {
    _ctrl.add(
      NvRawHostEvent(
        serviceId: SystemEnvDirectConstants.serviceId,
        eventId: SystemEnvDirectConstants.eventThemeChanged,
        flags: nvDirectEventFlagRetained,
        payload: SystemEnvThemeChangedEvent(snapshot: snapshot).encodeWire(),
      ),
    );
  }

  Future<void> close() => _ctrl.close();
}

Future<void> main() async {
  // 1. In-process Dart host reads theme & platform locale with zero FFI hop.
  final local = DartSystemEnvHost().toClient();
  final locale = local.getLocale();
  assert(locale.language.isNotEmpty);

  // 2. Subscribe to `themeChanged` as a Dart `Stream`.
  final transport = _ExampleSystemEnvTransport();
  final client = SystemEnvClient.transport(transport);
  final nextTheme = client.themeChanged.first;

  transport.pushTheme(
    const RawThemeSnapshot(
      colorScheme: RawColorScheme.dark,
      contrast: RawContrastLevel.high,
      reducedMotion: true,
      reducedTransparency: false,
      accentRgba: 0x007AFFFF,
      fontScaleX1000: 1200,
      scaleFactorX100: 200,
    ),
  );
  final event = await nextTheme;
  assert(event.snapshot.colorScheme == RawColorScheme.dark);
  await transport.close();

  print('Dart SystemEnvClient example passed: locale=${locale.tag}');
}
