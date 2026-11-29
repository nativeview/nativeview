/// Dart Direct-First Hybrid FFI Clipboard host leaf (`HybridClipboardHost`).
library;

import 'dart:async';

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart' show NveSurfaceToken;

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
}

/// Opt-in in-memory clipboard adapter for deterministic headless VM tests (never a default fallback).
final class InMemoryClipboardAdapter implements ClipboardPlatformAdapter {
  InMemoryClipboardAdapter({
    String? initialText,
    this.asyncReadHook,
  }) : _text = initialText;

  String? _text;

  /// Optional test hook overriding [readTextAsync] (e.g. to inject latency for cancellation tests).
  Future<String?> Function(String? currentText)? asyncReadHook;

  @override
  String? readTextSync() => _text;

  @override
  void writeTextSync(String text) {
    _text = text;
  }

  @override
  bool hasTextSync() {
    final value = _text;
    return value != null && value.isNotEmpty;
  }

  @override
  void clearSync() {
    _text = null;
  }

  @override
  Future<String?> readTextAsync() {
    final hook = asyncReadHook;
    if (hook != null) {
      return hook(_text);
    }
    return Future<String?>.value(_text);
  }
}

/// Dart Direct-FFI [HybridClipboardHost] with `requestId`-tracked async cancellation.
final class DartClipboardHost extends HybridClipboardHost {
  DartClipboardHost({ClipboardPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedClipboardAdapter();

  static const int _maxCancelTombstones = 256;

  ClipboardPlatformAdapter _adapter;
  final Map<int, Completer<String?>> _pending = <int, Completer<String?>>{};
  final Set<int> _cancelledTombstones = <int>{};

  ClipboardPlatformAdapter get adapter => _adapter;

  /// Replaces the underlying platform adapter (e.g. when binding or detaching a host).
  set adapter(ClipboardPlatformAdapter value) {
    _adapter = value;
  }

  /// Number of currently in-flight async `readTextAsync` requests tracked by `requestId`.
  int get pendingRequestCount => _pending.length;

  @override
  String? readText(NveSurfaceToken surface) => _adapter.readTextSync();

  @override
  void writeText(NveSurfaceToken surface, String text) => _adapter.writeTextSync(text);

  @override
  bool hasText(NveSurfaceToken surface) => _adapter.hasTextSync();

  @override
  void clear(NveSurfaceToken surface) => _adapter.clearSync();

  @override
  Future<String?> readTextAsync(NveSurfaceToken surface, {int requestId = 0}) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<String?>.error(
        DirectException(ModStatus.cancelled.code, 'clipboard read cancelled'),
      );
    }
    final completer = Completer<String?>();
    if (requestId != 0) {
      final prior = _pending.remove(requestId);
      if (prior != null && !prior.isCompleted) {
        prior.completeError(
          DirectException(ModStatus.cancelled.code, 'superseded clipboard read'),
        );
      }
      _pending[requestId] = completer;
    }

    final Future<String?> underlying;
    try {
      underlying = _adapter.readTextAsync();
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
  void cancel(int requestId) {
    if (requestId == 0) {
      return;
    }
    final active = _pending.remove(requestId);
    if (active != null) {
      if (!active.isCompleted) {
        active.completeError(
          DirectException(ModStatus.cancelled.code, 'clipboard read cancelled'),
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
