/// Thin Flutter [ClipboardPlatformAdapter] bridging `package:flutter/services.dart` [services.Clipboard].
library;

import 'package:flutter/services.dart' as services;
import 'package:nve_clipboard_dart/nve_clipboard_dart.dart';
import 'package:nve_host/nve_host.dart';

import 'common.dart';

/// Flutter [ClipboardPlatformAdapter] backed by `package:flutter/services.dart` [services.Clipboard].
///
/// - In headless VM environments without [services.ServicesBinding], every operation throws
///   [DirectException] with [ModStatus.unsupported].
/// - `readTextAsync()` invokes `services.Clipboard.getData(Clipboard.kTextPlain)` directly and
///   refreshes the internal sync mirror unless a newer `writeTextSync()` / `clearSync()` ran
///   while `getData` was awaiting (tracked via `_mutationEpoch`).
/// - `writeTextSync()` / `clearSync()` update the mirror immediately and dispatch
///   `services.Clipboard.setData(...)` over `SystemChannels.platform`.
/// - `readTextSync()` / `hasTextSync()` return the synced mirror once written or primed via
///   [primeCache]; otherwise they honestly throw [ModStatus.unsupported] instead of faking data.
final class FlutterClipboardAdapter implements ClipboardPlatformAdapter {
  FlutterClipboardAdapter({
    this.syncReader,
    this.syncHasText,
    this.onAsyncError,
  });

  /// Optional synchronous OS pasteboard reader override (e.g. FFI pasteboard hook).
  final String? Function()? syncReader;

  /// Optional synchronous OS pasteboard presence check override.
  final bool Function()? syncHasText;

  /// Optional callback invoked if a fire-and-forget `Clipboard.setData` call fails asynchronously.
  final DirectAdapterAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingWrites = <Future<void>>{};
  String? _cachedText;
  bool _cacheValid = false;
  bool _cleared = false;
  int _mutationEpoch = 0;

  void _requireBinding() {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter ServicesBinding is not initialized',
      );
    }
  }

  /// Hydrates the synchronous mirror from the OS clipboard via `Clipboard.getData`.
  Future<String?> primeCache() => readTextAsync();

  /// Waits for all in-flight asynchronous `Clipboard.setData` calls to settle (useful in tests).
  Future<void> flushPending() => drainPendingAdapterOps(_pendingWrites);

  @override
  String? readTextSync() {
    final override = syncReader;
    if (override != null) {
      return override();
    }
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter Clipboard.getData is asynchronous; use read_text_async or call primeCache() first',
      );
    }
    return _cachedText;
  }

  @override
  void writeTextSync(String text) {
    _requireBinding();
    _mutationEpoch++;
    _cachedText = text;
    _cacheValid = true;
    _cleared = false;
    trackPendingAdapterOp(
      _pendingWrites,
      services.Clipboard.setData(services.ClipboardData(text: text)),
      onAsyncError,
    );
  }

  @override
  bool hasTextSync() {
    final override = syncHasText;
    if (override != null) {
      return override();
    }
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Flutter Clipboard.hasStrings is asynchronous; use read_text_async or call primeCache() first',
      );
    }
    final value = _cachedText;
    return value != null && value.isNotEmpty;
  }

  @override
  void clearSync() {
    _requireBinding();
    _mutationEpoch++;
    _cachedText = null;
    _cacheValid = true;
    _cleared = true;
    trackPendingAdapterOp(
      _pendingWrites,
      services.Clipboard.setData(const services.ClipboardData(text: '')),
      onAsyncError,
    );
  }

  @override
  Future<String?> readTextAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    try {
      final data = await services.Clipboard.getData(services.Clipboard.kTextPlain);
      if (_mutationEpoch != epochAtStart) {
        // A newer writeTextSync/clearSync superseded this older getData response; keep the newer mirror.
        return _cachedText;
      }
      final raw = data?.text;
      final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
      _cachedText = normalized;
      _cacheValid = true;
      if (normalized != null && normalized.isNotEmpty) {
        _cleared = false;
      }
      return normalized;
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'clipboard channel unsupported');
    } on services.PlatformException catch (e) {
      throw DirectException(ModStatus.ioError.code, e.message ?? e.code);
    }
  }
}
