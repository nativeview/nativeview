/// Native-only `dart:ffi` Direct-First Hybrid FFI AI host leaf (`HybridAiHost`).
library;

import 'dart:async';

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken, nvSurfaceToken;
import 'package:nativeview_host/nativeview_host.dart';

import 'adapter.dart';
import 'ai_hybrid.generated.dart';

export 'adapter.dart';

/// Dart Direct-FFI [HybridAiHost] with `requestId`-tracked async cancellation.
class DartAiHost extends HybridAiHost {
  DartAiHost({AiPlatformAdapter? adapter})
      : _adapter = adapter ?? const UnsupportedAiAdapter();

  AiPlatformAdapter _adapter;
  final Map<int, Completer<Object?>> _pending = <int, Completer<Object?>>{};

  AiPlatformAdapter get adapter => _adapter;

  set adapter(AiPlatformAdapter value) {
    _adapter = value;
  }

  @override
  AiAvailability availability(NvSurfaceToken surface) => _adapter.availabilitySync();

  @override
  AiCapabilities capabilities(NvSurfaceToken surface) => _adapter.capabilitiesSync();

  @override
  Future<AiGenerationResponse> generateText(
    NvSurfaceToken surface,
    AiGenerationRequest request, {
    int requestId = 0,
  }) =>
      _track(requestId, () => _adapter.generateTextAsync(request));

  @override
  Future<List<SmartReplySuggestion>> suggestReplies(
    NvSurfaceToken surface,
    SmartReplyRequest request, {
    int requestId = 0,
  }) =>
      _track(requestId, () => _adapter.suggestRepliesAsync(request));

  @override
  void cancel(int requestId) {
    if (requestId == 0) return;
    final active = _pending.remove(requestId);
    if (active != null && !active.isCompleted) {
      active.completeError(
        DirectException(ModStatus.cancelled.code, 'AI request cancelled'),
      );
    }
  }

  Future<T> _track<T>(int requestId, Future<T> Function() start) {
    final completer = Completer<T>();
    if (requestId != 0) {
      final prior = _pending.remove(requestId);
      if (prior != null && !prior.isCompleted) {
        prior.completeError(
          DirectException(ModStatus.cancelled.code, 'superseded AI request'),
        );
      }
      _pending[requestId] = completer;
    }

    unawaited(
      start().then(
        (value) {
          if (requestId != 0 && identical(_pending[requestId], completer)) {
            _pending.remove(requestId);
          }
          if (!completer.isCompleted) completer.complete(value);
        },
        onError: (Object err, StackTrace st) {
          if (requestId != 0 && identical(_pending[requestId], completer)) {
            _pending.remove(requestId);
          }
          if (!completer.isCompleted) completer.completeError(err, st);
        },
      ),
    );
    return completer.future;
  }
}

/// Typed Dart client facade over a [HybridAiHost] bound to a surface token.
final class AiClient {
  AiClient(this.host, {NvSurfaceToken? surface}) : _surface = surface;

  final HybridAiHost host;
  final NvSurfaceToken? _surface;

  NvSurfaceToken get _effectiveSurface => _surface ?? nvSurfaceToken();

  AiAvailability availability() => host.availability(_effectiveSurface);

  AiCapabilities capabilities() => host.capabilities(_effectiveSurface);

  Future<AiGenerationResponse> generateText(AiGenerationRequest request) =>
      host.generateText(_effectiveSurface, request);

  Future<List<SmartReplySuggestion>> suggestReplies(SmartReplyRequest request) =>
      host.suggestReplies(_effectiveSurface, request);
}
