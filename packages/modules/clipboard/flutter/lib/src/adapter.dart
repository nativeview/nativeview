/// Flutter [ClipboardPlatformAdapter] backed by the native rich clipboard plugin
/// (`io.github.nativeview.clipboard/flutter` via `nativeview_clipboard_flutter`) with automatic
/// fallback to `package:flutter/services.dart` [services.Clipboard] for text operations when the
/// native plugin is not registered.
library;

import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/services.dart' as services;
import 'package:nativeview_clipboard_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'channel.dart';

/// Callback observing asynchronous clipboard channel errors without leaking unhandled zone exceptions.
typedef ClipboardAsyncErrorHandler = void Function(Object error, StackTrace stackTrace);

bool _isServicesBindingInitialized() {
  try {
    services.ServicesBinding.instance;
    return true;
  } on Object catch (_) {
    return false;
  }
}

/// Flutter [ClipboardPlatformAdapter] bridging `io.github.nativeview.clipboard/flutter` (Darwin
/// Swift & Android Kotlin rich clipboard plugin) with graceful text-only fallback to
/// `services.Clipboard`.
///
/// - When `io.github.nativeview.clipboard/flutter` is registered, plain text, rich HTML/RTF,
///   `ImagePng`, `FileList`, `hasFormat`, and `clear` execute against the native OS
///   pasteboard/ClipboardManager.
/// - When `io.github.nativeview.clipboard/flutter` throws [services.MissingPluginException] (e.g.
///   plain widget tests or desktop/web hosts without the plugin), text/rich/clear fall back to
///   `SystemChannels.platform` (`services.Clipboard`) while `ImagePng`/`FileList` honestly throw
///   [DirectException] with [ModStatus.unsupported].
/// - Synchronous readers (`readTextSync`, `readRichSync`, `readImagePngSync`, `readFilesSync`,
///   `hasTextSync`, `hasFormatSync`) track per-slot priming state (`_textPrimed`, `_richPrimed`,
///   `_pngPrimed`, `_filesPrimed`) and throw [ModStatus.unsupported] when the requested slot has
///   not been primed or written.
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
  final ClipboardAsyncErrorHandler? onAsyncError;

  final Set<Future<void>> _pendingWrites = <Future<void>>{};
  String? _cachedPlainText;
  RichClipboardPayload? _cachedRich;
  Uint8List? _cachedPng;
  List<String>? _cachedFiles;
  bool _textPrimed = false;
  bool _richPrimed = false;
  bool _pngPrimed = false;
  bool _filesPrimed = false;
  bool _cleared = false;
  int _writeStartSeq = 0;
  int _commitEpoch = 0;

  void _requireBinding() {
    if (!_isServicesBindingInitialized()) {
      throw DirectException(ModStatus.unsupported.code, 'Flutter ServicesBinding is not initialized');
    }
  }

  void _invalidateAllSlots() {
    _cachedPlainText = null;
    _cachedRich = null;
    _cachedPng = null;
    _cachedFiles = null;
    _textPrimed = false;
    _richPrimed = false;
    _pngPrimed = false;
    _filesPrimed = false;
    _cleared = false;
  }

  void _commitFullText(String text) {
    _cachedPlainText = text;
    _cachedRich = RichClipboardPayload(plainText: text, html: null, rtf: null);
    _cachedPng = null;
    _cachedFiles = null;
    _textPrimed = true;
    _richPrimed = true;
    _pngPrimed = true;
    _filesPrimed = true;
    _cleared = false;
  }

  void _commitFullRich(RichClipboardPayload payload) {
    _cachedPlainText = payload.plainText;
    _cachedRich = payload;
    _cachedPng = null;
    _cachedFiles = null;
    _textPrimed = true;
    _richPrimed = true;
    _pngPrimed = true;
    _filesPrimed = true;
    _cleared = false;
  }

  void _commitFullPng(Uint8List ownedUnmodifiablePng) {
    _cachedPlainText = null;
    _cachedRich = null;
    _cachedPng = ownedUnmodifiablePng;
    _cachedFiles = null;
    _textPrimed = true;
    _richPrimed = true;
    _pngPrimed = true;
    _filesPrimed = true;
    _cleared = false;
  }

  void _commitFullFiles(List<String> ownedFiles) {
    _cachedPlainText = null;
    _cachedRich = null;
    _cachedPng = null;
    _cachedFiles = ownedFiles;
    _textPrimed = true;
    _richPrimed = true;
    _pngPrimed = true;
    _filesPrimed = true;
    _cleared = false;
  }

  void _commitClear() {
    _cachedPlainText = null;
    _cachedRich = null;
    _cachedPng = null;
    _cachedFiles = null;
    _textPrimed = true;
    _richPrimed = true;
    _pngPrimed = true;
    _filesPrimed = true;
    _cleared = true;
  }

  void _commitReadText(String? text, {required bool cleared}) {
    _cachedPlainText = text;
    _textPrimed = true;
    // Plain-text reads do not inspect HTML/RTF; never retain stale rich formats or clobber PNG/files.
    _cachedRich = null;
    _richPrimed = false;
    _cleared = cleared;
  }

  void _commitReadRich(RichClipboardPayload? payload, {required bool cleared}) {
    _cachedRich = payload;
    _cachedPlainText = payload?.plainText;
    _richPrimed = true;
    _textPrimed = true;
    _cleared = cleared;
  }

  void _commitReadPng(Uint8List? bytes) {
    _cachedPng = bytes?.asUnmodifiableView();
    _pngPrimed = true;
    if (bytes != null) _cleared = false;
  }

  void _commitReadFiles(List<String>? files) {
    _cachedFiles = files == null ? null : List<String>.unmodifiable(files);
    _filesPrimed = true;
    if (files != null) _cleared = false;
  }

  void _dispatchSyncWrite(int mySeq, Future<void> op) {
    late final Future<void> tracked;
    tracked = op.then<void>(
      (_) {
        _pendingWrites.remove(tracked);
      },
      onError: (Object err, StackTrace st) {
        _pendingWrites.remove(tracked);
        if (_writeStartSeq == mySeq) {
          _invalidateAllSlots();
        }
        onAsyncError?.call(err, st);
      },
    );
    _pendingWrites.add(tracked);
    unawaited(tracked);
  }

  Future<void> _runAsyncWrite(Future<void> Function() op, void Function() commitMirror) async {
    final mySeq = ++_writeStartSeq;
    try {
      await op();
    } catch (_) {
      if (_writeStartSeq == mySeq) {
        _invalidateAllSlots();
      }
      rethrow;
    }
    if (_writeStartSeq == mySeq) {
      _commitEpoch++;
      commitMirror();
    }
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

  Future<String?> _readTextFallbackAsync(int commitAtStart) async {
    final data = await _runPlatform(() => services.Clipboard.getData(services.Clipboard.kTextPlain));
    if (_commitEpoch != commitAtStart) {
      return _textPrimed ? _cachedPlainText : data?.text;
    }
    final raw = data?.text;
    final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
    _commitReadText(normalized, cleared: _cleared && (normalized == null || normalized.isEmpty));
    return normalized;
  }

  /// Hydrates the synchronous plain-text mirror from the OS clipboard.
  Future<String?> primeCache() => readTextAsync();

  /// Queries whether the OS clipboard currently holds non-empty plain text.
  Future<bool> hasTextAsync() async {
    _requireBinding();
    final commitAtStart = _commitEpoch;
    try {
      return await _channel.hasText();
    } on ClipboardPluginUnavailableException {
      final text = await _readTextFallbackAsync(commitAtStart);
      return text != null && text.isNotEmpty;
    }
  }

  /// Queries whether the OS clipboard currently advertises [format].
  Future<bool> hasFormatAsync(ClipboardFormat format) async {
    _requireBinding();
    final commitAtStart = _commitEpoch;
    try {
      return await _channel.hasFormat(format);
    } on ClipboardPluginUnavailableException {
      if (format == ClipboardFormat.plainText) {
        final text = await _readTextFallbackAsync(commitAtStart);
        return text != null && text.isNotEmpty;
      }
      rethrow;
    }
  }

  /// Clears the OS clipboard asynchronously and updates the synchronous mirror.
  Future<void> clearAsync() async {
    _requireBinding();
    await _runAsyncWrite(
      () => _runRichOrFallback(
        _channel.clear,
        () => services.Clipboard.setData(const services.ClipboardData(text: '')),
      ),
      _commitClear,
    );
  }

  /// Waits for all in-flight asynchronous clipboard channel calls to settle (useful in tests).
  Future<void> flushPending() async {
    while (_pendingWrites.isNotEmpty) {
      await Future.wait<void>(List<Future<void>>.of(_pendingWrites));
    }
  }

  @override
  String? readTextSync() {
    if (syncReader case final override?) return override();
    _requireBinding();
    if (!_textPrimed) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.getData is async; call read_text_async/primeCache');
    }
    return _cachedPlainText;
  }

  @override
  void writeTextSync(String text) {
    validateClipboardText(text);
    _requireBinding();
    final mySeq = ++_writeStartSeq;
    _commitEpoch++;
    _commitFullText(text);
    _dispatchSyncWrite(
      mySeq,
      _runRichOrFallback(
        () => _channel.writeText(text),
        () => services.Clipboard.setData(services.ClipboardData(text: text)),
      ),
    );
  }

  @override
  bool hasTextSync() {
    if (syncHasText case final override?) return override();
    _requireBinding();
    if (!_textPrimed) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard.hasStrings is async; call read_text_async/primeCache');
    }
    return _cachedPlainText?.isNotEmpty ?? false;
  }

  @override
  void clearSync() {
    _requireBinding();
    final mySeq = ++_writeStartSeq;
    _commitEpoch++;
    _commitClear();
    _dispatchSyncWrite(
      mySeq,
      _runRichOrFallback(
        _channel.clear,
        () => services.Clipboard.setData(const services.ClipboardData(text: '')),
      ),
    );
  }

  @override
  Future<String?> readTextAsync() async {
    _requireBinding();
    final commitAtStart = _commitEpoch;
    try {
      final raw = await _channel.readText();
      if (_commitEpoch != commitAtStart) {
        return _textPrimed ? _cachedPlainText : raw;
      }
      _commitReadText(raw, cleared: raw == null && _cleared);
      return raw;
    } on ClipboardPluginUnavailableException {
      return _readTextFallbackAsync(commitAtStart);
    }
  }

  @override
  Future<void> writeTextAsync(String text) async {
    validateClipboardText(text);
    _requireBinding();
    await _runAsyncWrite(
      () => _runRichOrFallback(
        () => _channel.writeText(text),
        () => services.Clipboard.setData(services.ClipboardData(text: text)),
      ),
      () => _commitFullText(text),
    );
  }

  @override
  RichClipboardPayload? readRichSync() {
    _requireBinding();
    if (!_richPrimed) {
      throw DirectException(ModStatus.unsupported.code, 'Clipboard read_rich is async; call read_rich_async first');
    }
    return _cachedRich;
  }

  @override
  void writeRichSync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _requireBinding();
    final mySeq = ++_writeStartSeq;
    _commitEpoch++;
    _commitFullRich(payload);
    final plain = payload.plainText ?? payload.html ?? payload.rtf ?? '';
    _dispatchSyncWrite(
      mySeq,
      _runRichOrFallback(
        () => _channel.writeRich(payload),
        () => services.Clipboard.setData(services.ClipboardData(text: plain)),
      ),
    );
  }

  @override
  bool hasFormatSync(ClipboardFormat format) {
    if (format == ClipboardFormat.plainText) return hasTextSync();
    _requireBinding();
    switch (format) {
      case ClipboardFormat.plainText:
        return hasTextSync();
      case ClipboardFormat.html:
        if (!_richPrimed) {
          throw DirectException(ModStatus.unsupported.code, 'Clipboard html format is unprimed; call read_rich_async first');
        }
        return _cachedRich?.html != null && _cachedRich!.html!.isNotEmpty;
      case ClipboardFormat.rtf:
        if (!_richPrimed) {
          throw DirectException(ModStatus.unsupported.code, 'Clipboard rtf format is unprimed; call read_rich_async first');
        }
        return _cachedRich?.rtf != null && _cachedRich!.rtf!.isNotEmpty;
      case ClipboardFormat.imagePng:
        if (!_pngPrimed) {
          throw DirectException(
            ModStatus.unsupported.code,
            'Clipboard imagePng format is unprimed; call read_image_png_async first',
          );
        }
        return _cachedPng != null && _cachedPng!.length >= NvClipboardPolicy.clipboardPngSignature.length;
      case ClipboardFormat.fileList:
        if (!_filesPrimed) {
          throw DirectException(
            ModStatus.unsupported.code,
            'Clipboard fileList format is unprimed; call read_files_async first',
          );
        }
        return _cachedFiles != null && _cachedFiles!.isNotEmpty;
    }
  }

  @override
  Future<RichClipboardPayload?> readRichAsync() async {
    _requireBinding();
    final commitAtStart = _commitEpoch;
    try {
      final payload = await _channel.readRich();
      if (_commitEpoch != commitAtStart) {
        return _richPrimed ? _cachedRich : payload;
      }
      _commitReadRich(payload, cleared: payload == null && _cleared);
      return payload;
    } on ClipboardPluginUnavailableException {
      final data = await _runPlatform(() => services.Clipboard.getData(services.Clipboard.kTextPlain));
      final raw = data?.text;
      if (_commitEpoch != commitAtStart) {
        if (_richPrimed) return _cachedRich;
        return raw == null ? null : RichClipboardPayload(plainText: raw, html: null, rtf: null);
      }
      final normalized = (raw == null || (_cleared && raw.isEmpty)) ? null : raw;
      if (normalized == null) {
        _commitReadRich(null, cleared: _cleared);
        return null;
      }
      final existing = _richPrimed ? _cachedRich : null;
      final merged = existing?.plainText == normalized
          ? existing!
          : RichClipboardPayload(plainText: normalized, html: null, rtf: null);
      _commitReadRich(merged, cleared: false);
      return merged;
    }
  }

  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) async {
    validateRichClipboardPayload(payload);
    _requireBinding();
    final plain = payload.plainText ?? payload.html ?? payload.rtf ?? '';
    await _runAsyncWrite(
      () => _runRichOrFallback(
        () => _channel.writeRich(payload),
        () => services.Clipboard.setData(services.ClipboardData(text: plain)),
      ),
      () => _commitFullRich(payload),
    );
  }

  @override
  Uint8List? readImagePngSync() {
    _requireBinding();
    if (!_pngPrimed) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Clipboard read_image_png is async; call read_image_png_async first',
      );
    }
    return _cachedPng;
  }

  @override
  void writeImagePngSync(Uint8List png) {
    validateClipboardPng(png);
    _requireBinding();
    final alreadyUnmodifiable = identical(png.asUnmodifiableView(), png);
    final snapshot = alreadyUnmodifiable ? png : Uint8List.fromList(png);
    final cached = snapshot.asUnmodifiableView();
    final mySeq = ++_writeStartSeq;
    _commitEpoch++;
    _commitFullPng(cached);
    _dispatchSyncWrite(mySeq, _channel.writeImagePng(snapshot));
  }

  @override
  Future<Uint8List?> readImagePngAsync() async {
    _requireBinding();
    final commitAtStart = _commitEpoch;
    final bytes = await _channel.readImagePng();
    if (_commitEpoch != commitAtStart) {
      if (_pngPrimed) {
        return _cachedPng;
      }
      return bytes?.asUnmodifiableView();
    }
    _commitReadPng(bytes);
    return _cachedPng;
  }

  @override
  Future<void> writeImagePngAsync(Uint8List png) async {
    validateClipboardPng(png);
    _requireBinding();
    final alreadyUnmodifiable = identical(png.asUnmodifiableView(), png);
    final snapshot = alreadyUnmodifiable ? png : Uint8List.fromList(png);
    final cached = snapshot.asUnmodifiableView();
    await _runAsyncWrite(
      () => _channel.writeImagePng(snapshot),
      () => _commitFullPng(cached),
    );
  }

  @override
  List<String>? readFilesSync() {
    _requireBinding();
    if (!_filesPrimed) {
      throw DirectException(
        ModStatus.unsupported.code,
        'Clipboard read_files is async; call read_files_async first',
      );
    }
    return _cachedFiles;
  }

  @override
  void writeFilesSync(List<String> paths) {
    validateClipboardFiles(paths);
    _requireBinding();
    final owned = List<String>.unmodifiable(paths);
    final mySeq = ++_writeStartSeq;
    _commitEpoch++;
    _commitFullFiles(owned);
    _dispatchSyncWrite(mySeq, _channel.writeFiles(owned));
  }

  @override
  Future<List<String>?> readFilesAsync() async {
    _requireBinding();
    final commitAtStart = _commitEpoch;
    final files = await _channel.readFiles();
    if (_commitEpoch != commitAtStart) {
      if (_filesPrimed) {
        return _cachedFiles;
      }
      return files == null ? null : List<String>.unmodifiable(files);
    }
    _commitReadFiles(files);
    return _cachedFiles;
  }

  @override
  Future<void> writeFilesAsync(List<String> paths) async {
    validateClipboardFiles(paths);
    _requireBinding();
    final owned = List<String>.unmodifiable(paths);
    await _runAsyncWrite(
      () => _channel.writeFiles(owned),
      () => _commitFullFiles(owned),
    );
  }
}
