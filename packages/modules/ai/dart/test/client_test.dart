import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_ai_dart/nativeview_ai_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

final class _SlowAiAdapter implements AiPlatformAdapter {
  final Completer<AiGenerationResponse> pending = Completer<AiGenerationResponse>();

  @override
  AiAvailability availabilitySync() => AiAvailability.available;

  @override
  AiCapabilities capabilitiesSync() => const AiCapabilities(
        onDevice: true,
        supportsRemote: false,
        supportsTextGeneration: true,
        supportsSmartReply: false,
        supportsStreaming: false,
        backendName: 'dart-slow-ai',
      );

  @override
  Future<AiGenerationResponse> generateTextAsync(AiGenerationRequest request) => pending.future;

  @override
  Future<List<SmartReplySuggestion>> suggestRepliesAsync(SmartReplyRequest request) async =>
      const <SmartReplySuggestion>[];
}

final class _WireAiTransport implements NvServiceTransport {
  final InMemoryAiAdapter adapter = InMemoryAiAdapter(
    cannedResponse: 'wire-reply',
    cannedReplies: const [SmartReplySuggestion(text: 'Sounds good!', confidence: 0.9)],
  );

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != AiDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'wrong service');
    }
    final w = WireWriter();
    switch (methodId) {
      case AiDirectConstants.methodAvailability:
        w.putU8(adapter.availabilitySync().rawValue);
        return w.toBytes();
      case AiDirectConstants.methodCapabilities:
        adapter.capabilitiesSync().encodeWire(w);
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown sync method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    if (cancelToken?.isCancelled ?? false) {
      throw DirectException(ModStatus.cancelled.code, 'cancelled');
    }
    final r = WireReader(request);
    final w = WireWriter();
    switch (methodId) {
      case AiDirectConstants.methodGenerateText:
        final req = AiGenerationRequest.decodeWire(r);
        r.requireEnd();
        final resp = await adapter.generateTextAsync(req);
        resp.encodeWire(w);
        return w.toBytes();
      case AiDirectConstants.methodSuggestReplies:
        final req = SmartReplyRequest.decodeWire(r);
        r.requireEnd();
        final list = await adapter.suggestRepliesAsync(req);
        w.putU32(list.length);
        for (final item in list) {
          item.encodeWire(w);
        }
        return w.toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown async method');
    }
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('AiClient in-process, default registry, and cancellation', () async {
    NvServiceRegistry.clear();
    expect(() => AiClient().availability(), throwsA(isA<DirectException>()));

    final host = DartAiHost(
      adapter: InMemoryAiAdapter(
        cannedResponse: 'Hello from Dart AI',
        cannedReplies: const [
          SmartReplySuggestion(text: 'Sounds good!', confidence: 0.9),
          SmartReplySuggestion(text: 'On my way.', confidence: 0.8),
        ],
      ),
    );
    host.registerDefault();

    final client = AiClient();
    expect(client.availability(), AiAvailability.available);
    expect(client.capabilities().supportsTextGeneration, isTrue);

    final gen = await client.generateText(
      const AiGenerationRequest(
        messages: [AiMessage(role: AiMessageRole.user, content: 'Hi')],
      ),
    );
    expect(gen.text, 'Hello from Dart AI');

    final replies = await client.suggestReplies(
      const SmartReplyRequest(
        entries: [
          SmartReplyEntry(senderId: 'sam', text: 'Lunch?', isSelf: false, sentAtUnixMs: 1),
        ],
        maxSuggestions: 2,
      ),
    );
    expect(replies.map((r) => r.text).toList(), ['Sounds good!', 'On my way.']);

    // Cancel token routes to DartAiHost.cancel.
    final slowHost = DartAiHost(adapter: _SlowAiAdapter());
    final slowClient = slowHost.toClient();
    final cancelToken = NvCancelToken();
    final pendingFuture = slowClient.generateText(
      const AiGenerationRequest(
        messages: [AiMessage(role: AiMessageRole.user, content: 'Wait')],
      ),
      cancelToken: cancelToken,
    );
    cancelToken.cancel();
    await expectLater(
      pendingFuture,
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code),
      ),
    );
  });

  test('AiClient wire transport round-trip', () async {
    final tx = _WireAiTransport();
    final client = AiClient.transport(tx);

    expect(client.availability(), AiAvailability.available);
    final gen = await client.generateText(
      const AiGenerationRequest(
        messages: [AiMessage(role: AiMessageRole.user, content: 'Wire')],
      ),
    );
    expect(gen.text, 'wire-reply');

    final replies = await client.suggestReplies(
      const SmartReplyRequest(
        entries: [
          SmartReplyEntry(senderId: 'u1', text: 'Ping?', isSelf: false, sentAtUnixMs: 1),
        ],
        maxSuggestions: 1,
      ),
    );
    expect(replies.map((r) => r.text).toList(), ['Sounds good!']);
  });

  test('AiClient round-trips through live libnv_runtime router transport', () {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final adapter = InMemoryAiAdapter(cannedResponse: 'live-dart-ai');
    final invokeCallable = ffi.NativeCallable<NvHostInvokeNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> hostCtx,
        int serviceId,
        int methodId,
        int requestId,
        NvBufferSlice request,
        ffi.Pointer<ffi.Uint8> outBuf,
        int outCap,
        ffi.Pointer<ffi.Size> outLen,
      ) {
        if (outLen.address != 0) outLen.value = 0;
        if (serviceId != AiDirectConstants.serviceId) return HostStatus.unsupported.code;
        final w = WireWriter();
        switch (methodId) {
          case AiDirectConstants.methodAvailability:
            w.putU8(adapter.availabilitySync().rawValue);
          case AiDirectConstants.methodCapabilities:
            adapter.capabilitiesSync().encodeWire(w);
          default:
            return HostStatus.unsupported.code;
        }
        final reply = w.toBytes();
        if (outLen.address != 0) outLen.value = reply.length;
        if (reply.length > outCap) return HostStatus.bufferTooSmall.code;
        if (reply.isNotEmpty && outBuf.address != 0) {
          outBuf.asTypedList(reply.length).setAll(0, reply);
        }
        return HostStatus.ok.code;
      },
      exceptionalReturn: -8,
    );
    final hcb = NativeHeap.zeroed<NvHostCallbacks>(ffi.sizeOf<NvHostCallbacks>());
    final transport = session.routerTransport();
    try {
      hcb.ref
        ..hostCtx = ffi.nullptr
        ..invoke = invokeCallable.nativeFunction
        ..channelPublish = ffi.nullptr;
      session.setHostCallbacks(hcb);

      final client = AiClient.transport(transport);
      expect(client.availability(), AiAvailability.available);
      expect(client.capabilities().backendName, 'dart-memory-ai');
    } finally {
      transport.dispose();
      session.setHostCallbacks(ffi.nullptr);
      session.dispose();
      NativeHeap.free(hcb);
      invokeCallable.close();
    }
  });
}
