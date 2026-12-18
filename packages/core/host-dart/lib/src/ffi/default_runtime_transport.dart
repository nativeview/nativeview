/// Isolate-wide headless [NvRuntimeRouterTransport] helper for standalone `impl = "rust"` Dart
/// modules (`StorageClient()`, `HttpClient()`, ...) used without a UI [RuntimeSession].
library;

import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

import '../runtime/api.dart';
import '../runtime/router_transport.dart';
import '../runtime/service_transport.dart';
import '../runtime/session.dart';

/// Lazily attaches one shared headless `libnv_runtime` router transport when an `impl = "rust"`
/// module is used in a fresh app that has not created a UI [RuntimeSession].
abstract final class NvDefaultRuntimeTransport {
  static RuntimeSession? _headlessSession;
  static NvRuntimeRouterTransport? _headlessTransport;
  static final Set<String> _loadedLibs = <String>{};

  /// Lazily opens a per-module `impl = "rust"` native library (`lib<libStem>.{dylib,so,dll}`) and
  /// ensures a default runtime transport is attached. Respects [NvServiceRegistry.clear].
  static bool ensureRustModuleLoaded({
    required String libStem,
    required String envVar,
    String? probeSymbol,
  }) {
    if (NvServiceRegistry.isDefaultsCleared) return false;
    if (!_loadedLibs.contains(libStem)) {
      var loaded = false;
      if (probeSymbol != null && ffi.DynamicLibrary.process().providesSymbol(probeSymbol)) {
        loaded = true;
      }
      if (!loaded) {
        final candidates = <String>[
          if ((Platform.environment[envVar] ?? '').isNotEmpty) Platform.environment[envVar]!,
          if (Platform.isMacOS || Platform.isIOS) 'lib$libStem.dylib',
          if (Platform.isAndroid || Platform.isLinux) 'lib$libStem.so',
          if (Platform.isWindows) '$libStem.dll',
        ];
        for (final path in candidates) {
          try {
            ffi.DynamicLibrary.open(path);
            loaded = true;
            break;
          } on Object {
            // Try next candidate.
          }
        }
      }
      if (loaded) _loadedLibs.add(libStem);
    }
    return ensureAttached() != null;
  }

  /// Returns [NvServiceRegistry.defaultTransport] if set; otherwise creates one shared headless
  /// [RuntimeSession] on `libnv_runtime` (checking `NV_RUNTIME_LIB`, then platform default).
  static NvServiceTransport? ensureAttached({String? runtimeLibraryPath}) {
    final existing = NvServiceRegistry.defaultTransport;
    if (existing != null) return existing;
    final cached = _headlessTransport;
    if (cached != null && _headlessSession != null && !_headlessSession!.isDisposed) {
      NvServiceRegistry.setDefaultTransport(cached);
      return cached;
    }
    final envPath = Platform.environment['NV_RUNTIME_LIB'];
    final path = (runtimeLibraryPath != null && runtimeLibraryPath.isNotEmpty)
        ? runtimeLibraryPath
        : (envPath != null && envPath.isNotEmpty ? envPath : null);
    try {
      final api = RuntimeApi.open(path);
      final session = RuntimeSession(api, surfaceId: 0, width: 1, height: 1, scaleFactor: 1);
      final tx = session.routerTransport();
      _headlessSession = session;
      _headlessTransport = tx;
      NvServiceRegistry.setDefaultTransport(tx);
      return tx;
    } on Object {
      return null;
    }
  }
}
