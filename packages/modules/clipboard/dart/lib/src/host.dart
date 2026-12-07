/// Dart Direct-First Hybrid FFI Clipboard host leaf (`HybridClipboardHost`).
library;

import 'dart:async';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;

import 'clipboard_hybrid.generated.dart';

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
  }

  @override
  bool hasTextSync() => hasFormatSync(ClipboardFormat.plainText);

  @override
  void clearSync() {
    _payload = null;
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
    return Future<void>.value();
  }

  @override
  RichClipboardPayload? readRichSync() => _payload;

  @override
  void writeRichSync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _payload = payload;
  }

  @override
  bool hasFormatSync(ClipboardFormat format) {
    final p = _payload;
    if (p == null) return false;
    return switch (format) {
      ClipboardFormat.plainText => p.plainText != null && p.plainText!.isNotEmpty,
      ClipboardFormat.html => p.html != null && p.html!.isNotEmpty,
      ClipboardFormat.rtf => p.rtf != null && p.rtf!.isNotEmpty,
    };
  }

  @override
  Future<RichClipboardPayload?> readRichAsync() => Future<RichClipboardPayload?>.value(_payload);

  @override
  Future<void> writeRichAsync(RichClipboardPayload payload) {
    validateRichClipboardPayload(payload);
    _payload = payload;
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
