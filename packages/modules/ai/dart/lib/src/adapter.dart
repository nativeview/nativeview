/// Pure-Dart AI platform adapter contracts (web-safe, zero `dart:ffi`).
library;

import 'package:nativeview_host/nativeview_host.dart';

import 'ai_hybrid_types.generated.dart';

/// Platform adapter backing [DartAiHost].
abstract interface class AiPlatformAdapter {
  AiAvailability availabilitySync();
  AiCapabilities capabilitiesSync();
  Future<AiGenerationResponse> generateTextAsync(AiGenerationRequest request);
  Future<List<SmartReplySuggestion>> suggestRepliesAsync(SmartReplyRequest request);
}

/// Default adapter reporting [AiAvailability.unavailable] on runtimes without an OS AI engine.
final class UnsupportedAiAdapter implements AiPlatformAdapter {
  const UnsupportedAiAdapter();

  @override
  AiAvailability availabilitySync() => AiAvailability.unavailable;

  @override
  AiCapabilities capabilitiesSync() => const AiCapabilities(
        onDevice: false,
        supportsRemote: false,
        supportsTextGeneration: false,
        supportsSmartReply: false,
        supportsStreaming: false,
        backendName: 'dart-unsupported',
      );

  @override
  Future<AiGenerationResponse> generateTextAsync(AiGenerationRequest request) =>
      Future<AiGenerationResponse>.error(
        DirectException(ModStatus.unsupported.code, 'AI text generation is unsupported'),
      );

  @override
  Future<List<SmartReplySuggestion>> suggestRepliesAsync(SmartReplyRequest request) =>
      Future<List<SmartReplySuggestion>>.error(
        DirectException(ModStatus.unsupported.code, 'AI smart replies are unsupported'),
      );
}

/// Deterministic in-memory adapter for Dart tests and headless runs.
final class InMemoryAiAdapter implements AiPlatformAdapter {
  InMemoryAiAdapter({
    this.availability = AiAvailability.available,
    this.backendName = 'dart-memory-ai',
    this.cannedResponse = 'ok',
    this.cannedReplies = const <SmartReplySuggestion>[],
  });

  final AiAvailability availability;
  final String backendName;
  final String cannedResponse;
  final List<SmartReplySuggestion> cannedReplies;

  final List<AiGenerationRequest> generationRequests = <AiGenerationRequest>[];
  final List<SmartReplyRequest> smartReplyRequests = <SmartReplyRequest>[];

  @override
  AiAvailability availabilitySync() => availability;

  @override
  AiCapabilities capabilitiesSync() => AiCapabilities(
        onDevice: true,
        supportsRemote: false,
        supportsTextGeneration: availability == AiAvailability.available,
        supportsSmartReply: availability == AiAvailability.available,
        supportsStreaming: false,
        backendName: backendName,
      );

  @override
  Future<AiGenerationResponse> generateTextAsync(AiGenerationRequest request) async {
    generationRequests.add(request);
    if (availability != AiAvailability.available) {
      throw DirectException(ModStatus.notFound.code, 'memory AI unavailable');
    }
    return AiGenerationResponse(
      text: cannedResponse,
      model: backendName,
      finishReason: 'stop',
    );
  }

  @override
  Future<List<SmartReplySuggestion>> suggestRepliesAsync(SmartReplyRequest request) async {
    smartReplyRequests.add(request);
    if (availability != AiAvailability.available) {
      throw DirectException(ModStatus.notFound.code, 'memory AI unavailable');
    }
    final limit = request.maxSuggestions <= 0 ? 3 : request.maxSuggestions;
    return cannedReplies.take(limit).toList(growable: false);
  }
}
