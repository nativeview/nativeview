/// Thin Flutter [ClipboardPlatformAdapter] bridging `package:flutter/services.dart` [services.Clipboard].
library;

import 'package:flutter/services.dart' as services;
import 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'common.dart';

/// Flutter [ClipboardPlatformAdapter] backed by `package:flutter/services.dart` [services.Clipboard].
///
/// - In headless VM environments without [services.ServicesBinding], every operation throws
///   [DirectException] with [ModStatus.unsupported].
/// - `readTextAsync()` invokes `services.Clipboard.getData(Clipboard.kTextPlain)` directly and
///   refreshes the internal sync mirror unless a newer write/clear ran while `getData` was
///   awaiting (tracked via `_mutationEpoch`).
/// - `writeTextAsync()` awaits `services.Clipboard.setData(...)` and surfaces
///   [services.MissingPluginException] / [services.PlatformException] honestly.
/// - `writeTextSync()` / `clearSync()` update the mirror immediately and dispatch
///   `services.Clipboard.setData(...)` over `SystemChannels.platform`.
/// - `readTextSync()` / `hasTextSync()` return the synced mirror once written or primed via
///   [primeCache]; otherwise they honestly throw [ModStatus.unsupported] instead of faking data.
final class FlutterClipboardAdapter with UnsupportedBinaryClipboardMixin implements ClipboardPlatformAdapter {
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
  RichClipboardPayload? _cachedRich;
  bool _cacheValid = false;
  bool _cleared = false;
  int _mutationEpoch = 0;

  void _requireBinding() {
    if (!isFlutterServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
  }

  void _setRichMirror(RichClipboardPayload? payload, {bool cleared = false}) {
    _cachedRich = payload;
    _cacheValid = true;
    _cleared = cleared;
  }

  void _setMirror(String? text, {bool cleared = false}) => _setRichMirror(
        text == null ? null : RichClipboardPayload(plainText: text, html: null, rtf: null),
        cleared: cleared,
      );

  Future<T> _runPlatform<T>(Future<T> Function() op) async {
    try {
      return await op();
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'clipboard channel unsupported');
    } on services.PlatformException catch (e) {
      throw DirectException(ModStatus.ioError.code, e.message ?? e.code);
    }
  }

  /// Hydrates the synchronous mirror from the OS clipboard via `Clipboard.getData`.
  Future<String?> primeCache() => readTextAsync();

  /// Waits for all in-flight asynchronous `Clipboard.setData` calls to settle (useful in tests).
  Future<void> flushPending() => drainPendingAdapterOps(_pendingWrites);

  @override
  String? readTextSync() {
    if (syncReader case final override?) return override();
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.getData is async; call read_text_async/primeCache');
    }
    return _cachedRich?.plainText;
  }

  @override
  void writeTextSync(String text) {
    validateClipboardText(text);
    _requireBinding();
    _mutationEpoch++;
    _setMirror(text);
    trackPendingAdapterOp(_pendingWrites, services.Clipboard.setData(services.ClipboardData(text: text)), onAsyncError);
  }

  @override
  bool hasTextSync() {
    if (syncHasText case final override?) return override();
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.hasStrings is async; call read_text_async/primeCache');
    }
    return _cachedRich?.plainText?.isNotEmpty ?? false;
  }

  @override
  void clearSync() {
    _requireBinding();
    _mutationEpoch++;
    _setRichMirror(null, cleared: true);
    trackPendingAdapterOp(_pendingWrites, services.Clipboard.setData(const services.ClipboardData(text: '')), onAsyncError);
  }

  @override
  Future<String?> readTextAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    final data = await _runPlatform(() => services.Clipboard.getData(services.Clipboard.kTextPlain));
    if (_mutationEpoch != epochAtStart) return _cachedRich?.plainText;
    final raw = data?.text;
    final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
    _setMirror(normalized, cleared: _cleared && (normalized == null || normalized.isEmpty));
    return normalized;
  }

  @override
  Future<void> writeTextAsync(String text) async {
    validateClipboardText(text);
    _requireBinding();
    final epochAtStart = ++_mutationEpoch;
    await _runPlatform(() => services.Clipboard.setData(services.ClipboardData(text: text)));
    if (_mutationEpoch == epochAtStart) _setMirror(text);
  }

  @override
  RichClipboardPayload? readRichSync() {
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.getData is async; call read_rich_async/primeCache');
    }
    return _cachedRich;
  }

  @override
  void writeRichSync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _requireBinding();
    _mutationEpoch++;
    _setRichMirror(payload);
    final plain = payload.plainText ?? payload.html ?? payload.rtf ?? '';
    trackPendingAdapterOp(_pendingWrites, services.Clipboard.setData(services.ClipboardData(text: plain)), onAsyncError);
  }

  @override
  bool hasFormatSync(ClipboardFormat format) {
    if (format == ClipboardFormat.plainText) return hasTextSync();
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.hasStrings is async; call read_rich_async/primeCache');
    }
    final p = _cachedRich;
    if (p == null) return false;
    return switch (format) {
      ClipboardFormat.plainText => p.plainText != null && p.plainText!.isNotEmpty,
      ClipboardFormat.html => p.html != null && p.html!.isNotEmpty,
      ClipboardFormat.rtf => p.rtf != null && p.rtf!.isNotEmpty,
      ClipboardFormat.imagePng || ClipboardFormat.fileList => false,
    };
  }

  @override
  Future<RichClipboardPayload?> readRichAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    final data = await _runPlatform(() => services.Clipboard.getData(services.Clipboard.kTextPlain));
    if (_mutationEpoch != epochAtStart) return _cachedRich;
    final raw = data?.text;
    final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
    if (normalized == null) {
      _setRichMirror(null, cleared: _cleared);
      return null;
    }
    final existing = _cachedRich;
    final merged = existing?.plainText == normalized ? existing! : RichClipboardPayload(plainText: normalized, html: null, rtf: null);
    _setRichMirror(merged, cleared: false);
    return merged;
  }

  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) async {
    validateRichClipboardPayload(payload);
    _requireBinding();
    final epochAtStart = ++_mutationEpoch;
    final plain = payload.plainText ?? payload.html ?? payload.rtf ?? '';
    await _runPlatform(() => services.Clipboard.setData(services.ClipboardData(text: plain)));
    if (_mutationEpoch == epochAtStart) _setRichMirror(payload);
  }
}
