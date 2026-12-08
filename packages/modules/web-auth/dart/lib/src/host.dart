/// Native-only `dart:ffi` Direct-First Hybrid FFI WebAuth host leaf (`HybridWebAuthHost`).
library;

import 'dart:async';

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';
import 'web_auth_hybrid.generated.dart';

export 'adapter.dart';

/// Dart Direct-FFI [HybridWebAuthHost] enforcing single-active-session and `requestId` cancellation.
class DartWebAuthHost extends HybridWebAuthHost {
  DartWebAuthHost({WebAuthPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedWebAuthAdapter();

  static const int _maxCancelTombstones = 256;

  WebAuthPlatformAdapter _adapter;
  int? _activeRequestId;
  Completer<WebAuthResult>? _activeCompleter;
  final Set<int> _cancelledTombstones = <int>{};

  WebAuthPlatformAdapter get adapter => _adapter;

  set adapter(WebAuthPlatformAdapter value) {
    _adapter = value;
  }

  bool get hasActiveSession => _activeCompleter != null;

  @override
  bool canAuthenticate(NvSurfaceToken surface) => _adapter.canAuthenticateSync();

  @override
  Future<WebAuthResult> authenticate(
    NvSurfaceToken surface,
    WebAuthRequest request, {
    int requestId = 0,
  }) {
    if (requestId != 0 && _cancelledTombstones.remove(requestId)) {
      return Future<WebAuthResult>.error(
        DirectException(ModStatus.cancelled.code, 'web-auth request cancelled'),
      );
    }
    try {
      validateWebAuthRequest(request);
    } on Object catch (err, st) {
      return Future<WebAuthResult>.error(err, st);
    }
    if (_activeCompleter != null) {
      return Future<WebAuthResult>.error(
        DirectException(ModStatus.invalidArg.code, 'another web-auth session is already active'),
      );
    }

    final completer = Completer<WebAuthResult>();
    _activeRequestId = requestId;
    _activeCompleter = completer;

    final Future<WebAuthResult> underlying;
    try {
      underlying = _adapter.authenticateAsync(request);
    } on Object catch (err, st) {
      if (identical(_activeCompleter, completer)) {
        _activeCompleter = null;
        _activeRequestId = null;
      }
      if (!completer.isCompleted) {
        completer.completeError(err, st);
      }
      return completer.future;
    }

    unawaited(
      underlying.then(
        (value) {
          if (identical(_activeCompleter, completer)) {
            _activeCompleter = null;
            _activeRequestId = null;
          }
          if (!completer.isCompleted) {
            completer.complete(value);
          }
        },
        onError: (Object err, StackTrace st) {
          if (identical(_activeCompleter, completer)) {
            _activeCompleter = null;
            _activeRequestId = null;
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
  void cancelSession(NvSurfaceToken surface) {
    final active = _activeCompleter;
    _activeCompleter = null;
    _activeRequestId = null;
    _adapter.cancelSessionSync();
    if (active != null && !active.isCompleted) {
      active.complete(WebAuthResult(outcome: WebAuthOutcome.cancelled, callbackUrl: null));
    }
  }

  @override
  void cancel(int requestId) {
    if (requestId == 0) return;
    if (_activeCompleter != null && _activeRequestId == requestId) {
      final active = _activeCompleter!;
      _activeCompleter = null;
      _activeRequestId = null;
      _adapter.cancelSessionSync();
      if (!active.isCompleted) {
        active.completeError(
          DirectException(ModStatus.cancelled.code, 'web-auth request cancelled'),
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

/// Typed Dart client facade over a [HybridWebAuthHost] bound to a surface token.
final class WebAuthClient {
  WebAuthClient(this.host, {NvSurfaceToken? surface}) : _surface = surface;

  final HybridWebAuthHost host;
  final NvSurfaceToken? _surface;

  NvSurfaceToken get _effectiveSurface => _surface ?? nvSurfaceToken();

  bool canAuthenticate() => host.canAuthenticate(_effectiveSurface);

  Future<WebAuthResult> authenticate(WebAuthRequest request, {int requestId = 0}) =>
      host.authenticate(_effectiveSurface, request, requestId: requestId);

  void cancelSession() => host.cancelSession(_effectiveSurface);

  void cancel(int requestId) => host.cancel(requestId);
}
