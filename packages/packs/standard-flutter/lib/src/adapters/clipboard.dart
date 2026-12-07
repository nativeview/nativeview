/// Flutter [ClipboardPlatformAdapter] backed by the native rich clipboard plugin
/// (`dev.nativeview.clipboard` via `nativeview_clipboard_flutter`) with automatic fallback to
/// `package:flutter/services.dart` [services.Clipboard] for text operations when the native plugin
/// is not registered.
library;

import 'dart:typed_data';

import 'package:flutter/services.dart' as services;
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'common.dart';

/// Flutter [ClipboardPlatformAdapter] bridging `dev.nativeview.clipboard` (Darwin Swift & Android
/// Kotlin rich clipboard plugin) with graceful text-only fallback to `services.Clipboard`.
///
/// - When `dev.nativeview.clipboard` is registered, plain text, rich HTML/RTF, `ImagePng`,
///   `FileList`, `hasFormat`, and `clear` execute against the native OS pasteboard/ClipboardManager.
/// - When `dev.nativeview.clipboard` throws [services.MissingPluginException] (e.g. plain widget
///   tests or hosts without the plugin), text/rich/clear fall back to `SystemChannels.platform`
///   (`services.Clipboard`) while `ImagePng`/`FileList` honestly throw [DirectException] with
///   [ModStatus.unsupported].
/// - Synchronous readers (`readTextSync`, `readRichSync`, `readImagePngSync`, `readFilesSync`,
///   `hasTextSync`, `hasFormatSync`) return the epoch-guarded sync mirror once written or primed;
///   otherwise they honestly throw [ModStatus.unsupported].
final class FlutterClipboardAdapter implements ClipboardPlatformAdapter {
  FlutterClipboardAdapter({
    FlutterRichClipboardChannel channel = const FlutterRichClipboardChannel(),
    this.syncReader,
    this.syncHasText,
    this.onAsyncError,
  }) : _channel = channel;

  final FlutterRichClipboardChannel _channel;

  /// Optional synchronous OS pasteboard reader override (e.g. FFI pasteboard hook).
  final String? Function()? syncReader;

  /// Optional synchronous OS pasteboard presence check override.
  final bool Function()? syncHasText;

  /// Optional callback invoked if a fire-and-forget write/clear call fails asynchronously.
  final DirectAdapterAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingWrites = <Future<void>>{};
  RichClipboardPayload? _cachedRich;
  Uint8List? _cachedPng;
  List<String>? _cachedFiles;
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
    _cachedPng = null;
    _cachedFiles = null;
    _cacheValid = true;
    _cleared = cleared;
  }

  void _setMirror(String? text, {bool cleared = false}) => _setRichMirror(
        text == null ? null : RichClipboardPayload(plainText: text, html: null, rtf: null),
        cleared: cleared,
      );

  void _setPngMirror(Uint8List? png) {
    _cachedPng = png == null ? null : Uint8List.fromList(png);
    _cachedRich = null;
    _cachedFiles = null;
    _cacheValid = true;
    _cleared = false;
  }

  void _setFilesMirror(List<String>? files) {
    _cachedFiles = files == null ? null : List<String>.of(files);
    _cachedRich = null;
    _cachedPng = null;
    _cacheValid = true;
    _cleared = false;
  }

  Future<T> _runPlatform<T>(Future<T> Function() op) async {
    try {
      return await op();
    } on services.MissingPluginException catch (e) {
      throw DirectException(ModStatus.unsupported.code, e.message ?? 'clipboard channel unsupported');
    } on services.PlatformException catch (e) {
      throw DirectException(ModStatus.ioError.code, e.message ?? e.code);
    }
  }

  Future<T> _runRichOrFallback<T>(
    Future<T> Function() richOp,
    Future<T> Function() fallbackOp,
  ) async {
    try {
      return await richOp();
    } on ClipboardPluginUnavailableException {
      return _runPlatform(fallbackOp);
    }
  }

  /// Hydrates the synchronous text mirror from the OS clipboard.
  Future<String?> primeCache() => readTextAsync();

  /// Queries whether the OS clipboard currently holds non-empty plain text.
  Future<bool> hasTextAsync() async {
    _requireBinding();
    try {
      return await _channel.hasText();
    } on ClipboardPluginUnavailableException {
      final text = await readTextAsync();
      return text != null && text.isNotEmpty;
    }
  }

  /// Queries whether the OS clipboard currently advertises [format].
  Future<bool> hasFormatAsync(ClipboardFormat format) async {
    _requireBinding();
    try {
      return await _channel.hasFormat(format);
    } on ClipboardPluginUnavailableException {
      if (format == ClipboardFormat.plainText) {
        final text = await readTextAsync();
        return text != null && text.isNotEmpty;
      }
      rethrow;
    }
  }

  /// Clears the OS clipboard asynchronously and updates the synchronous mirror.
  Future<void> clearAsync() async {
    _requireBinding();
    final epochAtStart = ++_mutationEpoch;
    await _runRichOrFallback(
      _channel.clear,
      () => services.Clipboard.setData(const services.ClipboardData(text: '')),
    );
    if (_mutationEpoch == epochAtStart) {
      _setRichMirror(null, cleared: true);
    }
  }

  /// Waits for all in-flight asynchronous clipboard channel calls to settle (useful in tests).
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
    trackPendingAdapterOp(
      _pendingWrites,
      _runRichOrFallback(
        () => _channel.writeText(text),
        () => services.Clipboard.setData(services.ClipboardData(text: text)),
      ),
      onAsyncError,
    );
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
    trackPendingAdapterOp(
      _pendingWrites,
      _runRichOrFallback(
        _channel.clear,
        () => services.Clipboard.setData(const services.ClipboardData(text: '')),
      ),
      onAsyncError,
    );
  }

  @override
  Future<String?> readTextAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    try {
      final raw = await _channel.readText();
      if (_mutationEpoch != epochAtStart) return _cachedRich?.plainText;
      if (raw == null) {
        _setMirror(null, cleared: true);
        return null;
      }
      final existing = _cachedRich;
      if (existing != null && existing.plainText == raw) {
        _cacheValid = true;
        _cleared = false;
      } else {
        _setMirror(raw, cleared: false);
      }
      return raw;
    } on ClipboardPluginUnavailableException {
      final data = await _runPlatform(() => services.Clipboard.getData(services.Clipboard.kTextPlain));
      if (_mutationEpoch != epochAtStart) return _cachedRich?.plainText;
      final raw = data?.text;
      final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
      _setMirror(normalized, cleared: _cleared && (normalized == null || normalized.isEmpty));
      return normalized;
    }
  }

  @override
  Future<void> writeTextAsync(String text) async {
    validateClipboardText(text);
    _requireBinding();
    final epochAtStart = ++_mutationEpoch;
    await _runRichOrFallback(
      () => _channel.writeText(text),
      () => services.Clipboard.setData(services.ClipboardData(text: text)),
    );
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
    trackPendingAdapterOp(
      _pendingWrites,
      _runRichOrFallback(
        () => _channel.writeRich(payload),
        () => services.Clipboard.setData(services.ClipboardData(text: plain)),
      ),
      onAsyncError,
    );
  }

  @override
  bool hasFormatSync(ClipboardFormat format) {
    if (format == ClipboardFormat.plainText) return hasTextSync();
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.hasStrings is async; call read_rich_async/primeCache');
    }
    return switch (format) {
      ClipboardFormat.plainText => _cachedRich?.plainText != null && _cachedRich!.plainText!.isNotEmpty,
      ClipboardFormat.html => _cachedRich?.html != null && _cachedRich!.html!.isNotEmpty,
      ClipboardFormat.rtf => _cachedRich?.rtf != null && _cachedRich!.rtf!.isNotEmpty,
      ClipboardFormat.imagePng =>
        _cachedPng != null && _cachedPng!.length >= NvClipboardPolicy.clipboardPngSignature.length,
      ClipboardFormat.fileList => _cachedFiles != null && _cachedFiles!.isNotEmpty,
    };
  }

  @override
  Future<RichClipboardPayload?> readRichAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    try {
      final payload = await _channel.readRich();
      if (_mutationEpoch != epochAtStart) return _cachedRich;
      _setRichMirror(payload, cleared: payload == null);
      return payload;
    } on ClipboardPluginUnavailableException {
      final data = await _runPlatform(() => services.Clipboard.getData(services.Clipboard.kTextPlain));
      if (_mutationEpoch != epochAtStart) return _cachedRich;
      final raw = data?.text;
      final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
      if (normalized == null) {
        _setRichMirror(null, cleared: _cleared);
        return null;
      }
      final existing = _cachedRich;
      final merged = existing?.plainText == normalized
          ? existing!
          : RichClipboardPayload(plainText: normalized, html: null, rtf: null);
      _setRichMirror(merged, cleared: false);
      return merged;
    }
  }

  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) async {
    validateRichClipboardPayload(payload);
    _requireBinding();
    final epochAtStart = ++_mutationEpoch;
    final plain = payload.plainText ?? payload.html ?? payload.rtf ?? '';
    await _runRichOrFallback(
      () => _channel.writeRich(payload),
      () => services.Clipboard.setData(services.ClipboardData(text: plain)),
    );
    if (_mutationEpoch == epochAtStart) _setRichMirror(payload);
  }

  @override
  Uint8List? readImagePngSync() {
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Clipboard read_image_png is async; call read_image_png_async first',
      );
    }
    return _cachedPng == null ? null : Uint8List.fromList(_cachedPng!);
  }

  @override
  void writeImagePngSync(Uint8List png) {
    validateClipboardPng(png);
    _requireBinding();
    final copy = Uint8List.fromList(png);
    final epochAtStart = ++_mutationEpoch;
    _setPngMirror(copy);
    trackPendingAdapterOp(
      _pendingWrites,
      _channel.writeImagePng(copy).catchError((Object err, StackTrace st) {
        if (_mutationEpoch == epochAtStart) {
          _cachedPng = null;
        }
        Error.throwWithStackTrace(err, st);
      }),
      onAsyncError,
    );
  }

  @override
  Future<Uint8List?> readImagePngAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    final bytes = await _channel.readImagePng();
    if (_mutationEpoch != epochAtStart) {
      return _cachedPng == null ? null : Uint8List.fromList(_cachedPng!);
    }
    if (bytes != null) {
      _setPngMirror(bytes);
    } else {
      _cachedPng = null;
      _cacheValid = true;
    }
    return bytes;
  }

  @override
  Future<void> writeImagePngAsync(Uint8List png) async {
    validateClipboardPng(png);
    _requireBinding();
    final copy = Uint8List.fromList(png);
    final epochAtStart = ++_mutationEpoch;
    await _channel.writeImagePng(copy);
    if (_mutationEpoch == epochAtStart) _setPngMirror(copy);
  }

  @override
  List<String>? readFilesSync() {
    _requireBinding();
    if (!_cacheValid) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Clipboard read_files is async; call read_files_async first',
      );
    }
    return _cachedFiles == null ? null : List<String>.of(_cachedFiles!);
  }

  @override
  void writeFilesSync(List<String> paths) {
    validateClipboardFiles(paths);
    _requireBinding();
    final copy = List<String>.of(paths);
    final epochAtStart = ++_mutationEpoch;
    _setFilesMirror(copy);
    trackPendingAdapterOp(
      _pendingWrites,
      _channel.writeFiles(copy).catchError((Object err, StackTrace st) {
        if (_mutationEpoch == epochAtStart) {
          _cachedFiles = null;
        }
        Error.throwWithStackTrace(err, st);
      }),
      onAsyncError,
    );
  }

  @override
  Future<List<String>?> readFilesAsync() async {
    _requireBinding();
    final epochAtStart = _mutationEpoch;
    final files = await _channel.readFiles();
    if (_mutationEpoch != epochAtStart) {
      return _cachedFiles == null ? null : List<String>.of(_cachedFiles!);
    }
    if (files != null) {
      _setFilesMirror(files);
    } else {
      _cachedFiles = null;
      _cacheValid = true;
    }
    return files;
  }

  @override
  Future<void> writeFilesAsync(List<String> paths) async {
    validateClipboardFiles(paths);
    _requireBinding();
    final copy = List<String>.of(paths);
    final epochAtStart = ++_mutationEpoch;
    await _channel.writeFiles(copy);
    if (_mutationEpoch == epochAtStart) _setFilesMirror(copy);
  }
}
