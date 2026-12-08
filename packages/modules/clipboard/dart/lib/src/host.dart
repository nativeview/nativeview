/// Dart Direct-FFI Clipboard host leaf (`HybridClipboardHost`).
library;

import 'dart:async';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'adapter.dart';
import 'clipboard_hybrid.generated.dart';

/// Dart Direct-FFI [HybridClipboardHost] with `requestId`-tracked async cancellation.
final class DartClipboardHost extends HybridClipboardHost {
  DartClipboardHost({ClipboardPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedClipboardAdapter();

  static const int _maxCancelTombstones = 256;

  ClipboardPlatformAdapter _adapter;
  final Map<int, Completer<Object?>> _pending = <int, Completer<Object?>>{};
  final Set<int> _cancelledTombstones = <int>{};

  ClipboardPlatformAdapter get adapter => _adapter;

  /// Replaces the underlying platform adapter (e.g. when binding or detaching a host).
  set adapter(ClipboardPlatformAdapter value) {
    _adapter = value;
  }

  /// Number of currently in-flight async clipboard requests tracked by `requestId`.
  int get pendingRequestCount => _pending.length;

  @override
  String? readText(NvSurfaceToken surface) => _adapter.readTextSync();

  @override
  void writeText(NvSurfaceToken surface, String text) {
    validateClipboardText(text);
    _adapter.writeTextSync(text);
  }

  @override
  bool hasText(NvSurfaceToken surface) => _adapter.hasTextSync();

  @override
  void clear(NvSurfaceToken surface) => _adapter.clearSync();

  Future<T> _runCancellable<T>(int requestId, Future<T> Function() start) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<T>.error(
        DirectException(ModStatus.cancelled.code, 'clipboard operation cancelled'),
      );
    }
    final completer = Completer<T>();
    if (requestId != 0) {
      final prior = _pending.remove(requestId);
      if (prior != null && !prior.isCompleted) {
        prior.completeError(
          DirectException(ModStatus.cancelled.code, 'superseded clipboard operation'),
        );
      }
      _pending[requestId] = completer;
    }

    final Future<T> underlying;
    try {
      underlying = start();
    } on Object catch (err, st) {
      if (requestId != 0) {
        _pending.remove(requestId);
      }
      completer.completeError(err, st);
      return completer.future;
    }

    unawaited(
      underlying.then(
        (value) {
          if (requestId != 0 && identical(_pending[requestId], completer)) {
            _pending.remove(requestId);
          }
          if (!completer.isCompleted) {
            completer.complete(value);
          }
        },
        onError: (Object err, StackTrace st) {
          if (requestId != 0 && identical(_pending[requestId], completer)) {
            _pending.remove(requestId);
          }
          if (!completer.isCompleted) {
            completer.completeError(err, st);
          }
        },
      ),
    );
    return completer.future;
  }

  @override
  Future<String?> readTextAsync(NvSurfaceToken surface, {int requestId = 0}) =>
      _runCancellable<String?>(requestId, _adapter.readTextAsync);

  @override
  Future<void> writeTextAsync(NvSurfaceToken surface, String text, {int requestId = 0}) =>
      _runCancellable<void>(requestId, () {
        validateClipboardText(text);
        return _adapter.writeTextAsync(text);
      });

  @override
  RichClipboardPayload? readRich(NvSurfaceToken surface) => _adapter.readRichSync();

  @override
  void writeRich(NvSurfaceToken surface, RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _adapter.writeRichSync(payload);
  }

  @override
  bool hasFormat(NvSurfaceToken surface, ClipboardFormat format) => _adapter.hasFormatSync(format);

  @override
  Future<RichClipboardPayload?> readRichAsync(NvSurfaceToken surface, {int requestId = 0}) =>
      _runCancellable<RichClipboardPayload?>(requestId, _adapter.readRichAsync);

  @override
  Future<void> writeRichAsync(
    NvSurfaceToken surface,
    RichClipboardPayload payload, {
    int requestId = 0,
  }) =>
      _runCancellable<void>(requestId, () {
        validateRichClipboardPayload(payload);
        return _adapter.writeRichAsync(payload);
      });

  @override
  Uint8List? readImagePng(NvSurfaceToken surface) => _adapter.readImagePngSync();

  @override
  void writeImagePng(NvSurfaceToken surface, Uint8List png) {
    validateClipboardPng(png);
    _adapter.writeImagePngSync(png);
  }

  @override
  Future<Uint8List?> readImagePngAsync(NvSurfaceToken surface, {int requestId = 0}) =>
      _runCancellable<Uint8List?>(requestId, _adapter.readImagePngAsync);

  @override
  Future<void> writeImagePngAsync(
    NvSurfaceToken surface,
    Uint8List png, {
    int requestId = 0,
  }) =>
      _runCancellable<void>(requestId, () {
        validateClipboardPng(png);
        return _adapter.writeImagePngAsync(png);
      });

  @override
  List<String>? readFiles(NvSurfaceToken surface) => _adapter.readFilesSync();

  @override
  void writeFiles(NvSurfaceToken surface, List<String> paths) {
    validateClipboardFiles(paths);
    _adapter.writeFilesSync(paths);
  }

  @override
  Future<List<String>?> readFilesAsync(NvSurfaceToken surface, {int requestId = 0}) =>
      _runCancellable<List<String>?>(requestId, _adapter.readFilesAsync);

  @override
  Future<void> writeFilesAsync(
    NvSurfaceToken surface,
    List<String> paths, {
    int requestId = 0,
  }) =>
      _runCancellable<void>(requestId, () {
        validateClipboardFiles(paths);
        return _adapter.writeFilesAsync(paths);
      });

  @override
  void cancel(int requestId) {
    if (requestId == 0) {
      return;
    }
    final active = _pending.remove(requestId);
    if (active != null) {
      if (!active.isCompleted) {
        active.completeError(
          DirectException(ModStatus.cancelled.code, 'clipboard operation cancelled'),
        );
      }
      return;
    }
    if (_cancelledTombstones.length >= _maxCancelTombstones) {
      _cancelledTombstones.remove(_cancelledTombstones.first);
    }
    _cancelledTombstones.add(requestId);
  }
}
