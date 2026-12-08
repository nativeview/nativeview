/// Native-only `dart:ffi` Direct-First Hybrid FFI Share host leaf (`HybridShareHost`).
library;

import 'dart:async';

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';
import 'share_hybrid.generated.dart';

export 'adapter.dart';

/// Dart Direct-FFI [HybridShareHost] with `requestId`-tracked async cancellation.
class DartShareHost extends HybridShareHost {
  DartShareHost({SharePlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedShareAdapter();

  static const int _maxCancelTombstones = 256;

  SharePlatformAdapter _adapter;
  final Map<int, Completer<ShareResult>> _pending = <int, Completer<ShareResult>>{};
  final Set<int> _cancelledTombstones = <int>{};

  SharePlatformAdapter get adapter => _adapter;

  set adapter(SharePlatformAdapter value) {
    _adapter = value;
  }

  /// Number of currently in-flight async share requests tracked by `requestId`.
  int get pendingRequestCount => _pending.length;

  @override
  bool canShare(NvSurfaceToken surface) => _adapter.canShareSync();

  @override
  Future<ShareResult> share(
    NvSurfaceToken surface,
    SharePayload payload, {
    int requestId = 0,
  }) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<ShareResult>.error(
        DirectException(ModStatus.cancelled.code, 'share request cancelled'),
      );
    }
    try {
      validateSharePayload(payload);
    } on Object catch (err, st) {
      return Future<ShareResult>.error(err, st);
    }

    final completer = Completer<ShareResult>();
    if (requestId != 0) {
      final prior = _pending.remove(requestId);
      if (prior != null && !prior.isCompleted) {
        prior.completeError(
          DirectException(ModStatus.cancelled.code, 'superseded share request'),
        );
      }
      _pending[requestId] = completer;
    }

    final Future<ShareResult> underlying;
    try {
      underlying = _adapter.shareAsync(payload);
    } on Object catch (err, st) {
      if (requestId != 0 && identical(_pending[requestId], completer)) {
        _pending.remove(requestId);
      }
      if (!completer.isCompleted) {
        completer.completeError(err, st);
      }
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
    if (requestId == 0) return;
    final active = _pending.remove(requestId);
    if (active != null) {
      if (!active.isCompleted) {
        active.completeError(
          DirectException(ModStatus.cancelled.code, 'share request cancelled'),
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

/// Ergonomic in-memory [HybridShareHost] for deterministic Dart tests and headless runs.
final class MemoryShareHost extends DartShareHost {
  MemoryShareHost({
    bool canShare = true,
    ShareResult? nextResult,
    Future<ShareResult> Function(SharePayload payload)? asyncShareHook,
  }) : this._(
          InMemoryShareAdapter(
            canShare: canShare,
            nextResult: nextResult,
            asyncShareHook: asyncShareHook,
          ),
        );

  MemoryShareHost._(this.memory) : super(adapter: memory);

  final InMemoryShareAdapter memory;

  List<SharePayload> get sharedPayloads => memory.sharedPayloads;
}

/// Typed Dart client facade over a [HybridShareHost] bound to a surface token.
final class ShareClient {
  ShareClient(this.host, {NvSurfaceToken? surface}) : _surface = surface;

  final HybridShareHost host;
  final NvSurfaceToken? _surface;

  NvSurfaceToken get _effectiveSurface => _surface ?? nvSurfaceToken();

  bool canShare() => host.canShare(_effectiveSurface);

  Future<ShareResult> share(SharePayload payload, {int requestId = 0}) =>
      host.share(_effectiveSurface, payload, requestId: requestId);

  void cancel(int requestId) => host.cancel(requestId);
}
