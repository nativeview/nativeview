/// Dart Direct-First Hybrid FFI Clipboard host leaf (`HybridClipboardHost`).
library;

import 'dart:async';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'clipboard_hybrid.generated.dart';
import 'nv_clipboard_policy.generated.dart';

/// Platform clipboard backend bound by a Dart/Flutter host (e.g. Flutter `ServicesBinding`).
abstract interface class ClipboardPlatformAdapter {
  /// Synchronously reads UTF-8 clipboard text (`null` when empty).
  String? readTextSync();

  /// Synchronously writes UTF-8 clipboard text.
  void writeTextSync(String text);

  /// Synchronously reports whether the clipboard holds non-empty text.
  bool hasTextSync();

  /// Synchronously clears the clipboard contents.
  void clearSync();

  /// Asynchronously reads UTF-8 clipboard text (`null` when empty).
  Future<String?> readTextAsync();

  /// Asynchronously writes UTF-8 clipboard text, surfacing real platform/permission errors.
  Future<void> writeTextAsync(String text);

  /// Synchronously reads available rich representations (`null` when empty).
  RichClipboardPayload? readRichSync();

  /// Synchronously writes multiple rich representations simultaneously.
  void writeRichSync(RichClipboardPayload payload);

  /// Synchronously reports whether the clipboard currently holds `format`.
  bool hasFormatSync(ClipboardFormat format);

  /// Asynchronously reads available rich representations (`null` when empty).
  Future<RichClipboardPayload?> readRichAsync();

  /// Asynchronously writes multiple rich representations simultaneously.
  Future<void> writeRichAsync(RichClipboardPayload payload);

  /// Synchronously reads raw PNG bytes (`null` when clipboard has no image).
  Uint8List? readImagePngSync();

  /// Synchronously writes validated PNG bytes to the clipboard.
  void writeImagePngSync(Uint8List png);

  /// Asynchronously reads raw PNG bytes (`null` when clipboard has no image).
  Future<Uint8List?> readImagePngAsync();

  /// Asynchronously writes validated PNG bytes to the clipboard.
  Future<void> writeImagePngAsync(Uint8List png);

  /// Synchronously reads clipboard file paths (`null` when clipboard has no files).
  List<String>? readFilesSync();

  /// Synchronously writes clipboard file paths.
  void writeFilesSync(List<String> paths);

  /// Asynchronously reads clipboard file paths (`null` when clipboard has no files).
  Future<List<String>?> readFilesAsync();

  /// Asynchronously writes clipboard file paths.
  Future<void> writeFilesAsync(List<String> paths);
}

/// Validates PNG bytes per the shared NV clipboard contract (8-byte PNG signature & <= 64 MiB).
void validateClipboardPng(Uint8List png) {
  const sig = NvClipboardPolicy.clipboardPngSignature;
  if (png.length < sig.length || png.length > NvClipboardPolicy.clipboardMaxImagePngBytes) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'clipboard PNG must be between 8 bytes and 64 MiB',
    );
  }
  for (var i = 0; i < sig.length; i++) {
    if (png[i] != sig[i]) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'clipboard PNG does not start with valid PNG signature',
      );
    }
  }
}

/// Validates a file-path list per the shared NV clipboard contract (1..=4096 non-empty, no NULs).
void validateClipboardFiles(List<String> paths) {
  const maxFiles = NvClipboardPolicy.clipboardMaxFileListCount;
  if (paths.isEmpty || paths.length > maxFiles) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'clipboard file list must contain 1..=$maxFiles entries',
    );
  }
  for (final p in paths) {
    if (p.isEmpty || p.contains('\u0000')) {
      throw DirectException(
        ModStatus.invalidArg.code,
        'clipboard file path must be non-empty and contain no NUL bytes',
      );
    }
  }
}

/// Validates clipboard UTF-8 text per the shared NV clipboard contract (rejects embedded NULs).
void validateClipboardText(String text) {
  if (text.contains('\u0000')) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'clipboard text must not contain NUL bytes',
    );
  }
}

/// Validates a [RichClipboardPayload] per the shared NV clipboard contract.
void validateRichClipboardPayload(RichClipboardPayload payload) {
  if (payload.plainText == null && payload.html == null && payload.rtf == null) {
    throw DirectException(
      ModStatus.invalidArg.code,
      'rich clipboard payload must contain at least one representation',
    );
  }
  if (payload.plainText case final p?) validateClipboardText(p);
  if (payload.html case final h?) validateClipboardText(h);
  if (payload.rtf case final r?) validateClipboardText(r);
}

/// Honest default adapter when no OS/Flutter clipboard backend is bound.
final class UnsupportedClipboardAdapter implements ClipboardPlatformAdapter {
  const UnsupportedClipboardAdapter();

  Never _unsupported() => throw DirectException(
        ModStatus.unsupported.code,
        'no OS clipboard adapter bound',
      );

  @override
  String? readTextSync() => _unsupported();

  @override
  void writeTextSync(String text) => _unsupported();

  @override
  bool hasTextSync() => _unsupported();

  @override
  void clearSync() => _unsupported();

  @override
  Future<String?> readTextAsync() => Future<String?>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  Future<void> writeTextAsync(String text) => Future<void>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  RichClipboardPayload? readRichSync() => _unsupported();

  @override
  void writeRichSync(RichClipboardPayload payload) => _unsupported();

  @override
  bool hasFormatSync(ClipboardFormat format) => _unsupported();

  @override
  Future<RichClipboardPayload?> readRichAsync() => Future<RichClipboardPayload?>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) => Future<void>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  Uint8List? readImagePngSync() => _unsupported();

  @override
  void writeImagePngSync(Uint8List png) => _unsupported();

  @override
  Future<Uint8List?> readImagePngAsync() => Future<Uint8List?>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  Future<void> writeImagePngAsync(Uint8List png) => Future<void>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  List<String>? readFilesSync() => _unsupported();

  @override
  void writeFilesSync(List<String> paths) => _unsupported();

  @override
  Future<List<String>?> readFilesAsync() => Future<List<String>?>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );

  @override
  Future<void> writeFilesAsync(List<String> paths) => Future<void>.error(
        DirectException(ModStatus.unsupported.code, 'no OS clipboard adapter bound'),
      );
}

/// Reusable mixin for adapters backed by text-only OS/framework APIs (e.g. Flutter `services.Clipboard`).
mixin UnsupportedBinaryClipboardMixin implements ClipboardPlatformAdapter {
  Never _unsupportedBinary(String op) => throw DirectException(
        ModStatus.unsupported.code,
        'clipboard adapter only supports text formats ($op unavailable)',
      );

  @override
  Uint8List? readImagePngSync() => _unsupportedBinary('read_image_png');

  @override
  void writeImagePngSync(Uint8List png) {
    validateClipboardPng(png);
    _unsupportedBinary('write_image_png');
  }

  @override
  Future<Uint8List?> readImagePngAsync() => Future<Uint8List?>.error(
        DirectException(
          ModStatus.unsupported.code,
          'clipboard adapter only supports text formats (read_image_png_async unavailable)',
        ),
      );

  @override
  Future<void> writeImagePngAsync(Uint8List png) {
    validateClipboardPng(png);
    return Future<void>.error(
      DirectException(
        ModStatus.unsupported.code,
        'clipboard adapter only supports text formats (write_image_png_async unavailable)',
      ),
    );
  }

  @override
  List<String>? readFilesSync() => _unsupportedBinary('read_files');

  @override
  void writeFilesSync(List<String> paths) {
    validateClipboardFiles(paths);
    _unsupportedBinary('write_files');
  }

  @override
  Future<List<String>?> readFilesAsync() => Future<List<String>?>.error(
        DirectException(
          ModStatus.unsupported.code,
          'clipboard adapter only supports text formats (read_files_async unavailable)',
        ),
      );

  @override
  Future<void> writeFilesAsync(List<String> paths) {
    validateClipboardFiles(paths);
    return Future<void>.error(
      DirectException(
        ModStatus.unsupported.code,
        'clipboard adapter only supports text formats (write_files_async unavailable)',
      ),
    );
  }
}

/// Opt-in in-memory clipboard adapter for deterministic headless VM tests (never a default fallback).
final class InMemoryClipboardAdapter implements ClipboardPlatformAdapter {
  InMemoryClipboardAdapter({
    String? initialText,
    this.asyncReadHook,
    this.asyncWriteHook,
  }) : _payload = initialText == null
            ? null
            : RichClipboardPayload(plainText: initialText, html: null, rtf: null);

  RichClipboardPayload? _payload;
  Uint8List? _png;
  List<String>? _files;

  /// Optional test hook overriding [readTextAsync] (e.g. to inject latency for cancellation tests).
  Future<String?> Function(String? currentText)? asyncReadHook;

  /// Optional test hook overriding [writeTextAsync] (e.g. to inject latency or errors).
  Future<void> Function(String text)? asyncWriteHook;

  @override
  String? readTextSync() => _payload?.plainText;

  @override
  void writeTextSync(String text) {
    validateClipboardText(text);
    _payload = RichClipboardPayload(plainText: text, html: null, rtf: null);
    _png = null;
    _files = null;
  }

  @override
  bool hasTextSync() => hasFormatSync(ClipboardFormat.plainText);

  @override
  void clearSync() {
    _payload = null;
    _png = null;
    _files = null;
  }

  @override
  Future<String?> readTextAsync() {
    final hook = asyncReadHook;
    if (hook != null) {
      return hook(_payload?.plainText);
    }
    return Future<String?>.value(_payload?.plainText);
  }

  @override
  Future<void> writeTextAsync(String text) {
    validateClipboardText(text);
    final hook = asyncWriteHook;
    if (hook != null) {
      return hook(text);
    }
    _payload = RichClipboardPayload(plainText: text, html: null, rtf: null);
    _png = null;
    _files = null;
    return Future<void>.value();
  }

  @override
  RichClipboardPayload? readRichSync() => _payload;

  @override
  void writeRichSync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _payload = payload;
    _png = null;
    _files = null;
  }

  @override
  bool hasFormatSync(ClipboardFormat format) => switch (format) {
        ClipboardFormat.plainText =>
          _payload?.plainText != null && _payload!.plainText!.isNotEmpty,
        ClipboardFormat.html => _payload?.html != null && _payload!.html!.isNotEmpty,
        ClipboardFormat.rtf => _payload?.rtf != null && _payload!.rtf!.isNotEmpty,
        ClipboardFormat.imagePng =>
          _png != null && _png!.length >= NvClipboardPolicy.clipboardPngSignature.length,
        ClipboardFormat.fileList => _files != null && _files!.isNotEmpty,
      };

  @override
  Future<RichClipboardPayload?> readRichAsync() => Future<RichClipboardPayload?>.value(_payload);

  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _payload = payload;
    _png = null;
    _files = null;
    return Future<void>.value();
  }

  @override
  Uint8List? readImagePngSync() => _png == null ? null : Uint8List.fromList(_png!);

  @override
  void writeImagePngSync(Uint8List png) {
    validateClipboardPng(png);
    _payload = null;
    _files = null;
    _png = Uint8List.fromList(png);
  }

  @override
  Future<Uint8List?> readImagePngAsync() => Future<Uint8List?>.value(readImagePngSync());

  @override
  Future<void> writeImagePngAsync(Uint8List png) {
    writeImagePngSync(png);
    return Future<void>.value();
  }

  @override
  List<String>? readFilesSync() => _files == null ? null : List<String>.of(_files!);

  @override
  void writeFilesSync(List<String> paths) {
    validateClipboardFiles(paths);
    _payload = null;
    _png = null;
    _files = List<String>.of(paths);
  }

  @override
  Future<List<String>?> readFilesAsync() => Future<List<String>?>.value(readFilesSync());

  @override
  Future<void> writeFilesAsync(List<String> paths) {
    writeFilesSync(paths);
    return Future<void>.value();
  }
}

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
