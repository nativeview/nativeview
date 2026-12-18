import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';
import 'package:test/test.dart';

final class _MemoryWebViewTransport implements NvServiceTransport {
  _MemoryWebViewTransport(this.host);

  final NvWebViewHost host;
  final _subs = <StreamController<NvRawHostEvent>>[];
  int cancelCount = 0;
  int get activeSubscribers => _subs.length;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != WebViewDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final surf = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final r = WireReader(request);
    final w = WireWriter();
    switch (methodId) {
      case WebViewDirectConstants.methodCapabilities:
        host.capabilities(surf).encodeWire(w);
      case WebViewDirectConstants.methodCreateSession:
        w.putU32(host.createSession(surf, WebViewConfig.decodeWire(r)));
      case WebViewDirectConstants.methodCloseSession:
        host.closeSession(surf, r.readU32());
      case WebViewDirectConstants.methodNavigate:
        host.navigate(surf, r.readU32(), r.readStr());
      case WebViewDirectConstants.methodCurrentUrl:
        return Uint8List.fromList(utf8.encode(host.currentUrl(surf, r.readU32())));
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
    return w.toBytes();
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
    if (methodId == WebViewDirectConstants.methodEvaluateScript) {
      final r = WireReader(request);
      final sid = r.readU32();
      final script = r.readStr();
      final res = await host.evaluateScript(nvSurfaceToken(surfaceId: 1, reloadGen: 1), sid, script);
      return Uint8List.fromList(utf8.encode(res));
    }
    return invokeSync(serviceId, methodId, request);
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onListen: () {
        if (serviceId == WebViewDirectConstants.serviceId) _subs.add(ctrl);
      },
      onCancel: () {
        if (_subs.remove(ctrl)) cancelCount += 1;
      },
    );
    return ctrl.stream;
  }

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: WebViewDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  void emitLoadEnd(int sid, String url) {
    emitRaw(
      WebViewDirectConstants.eventLoadEnd,
      WebViewLoadEndEvent(sessionId: sid, url: url, canGoBack: true, canGoForward: false).encodeWire(),
    );
  }

  void emitMessage(int sid, String body) {
    emitRaw(
      WebViewDirectConstants.eventMessage,
      WebViewMessageEvent(sessionId: sid, body: body).encodeWire(),
    );
  }

  Future<void> closeAll() async {
    for (final c in List<StreamController<NvRawHostEvent>>.of(_subs)) {
      await c.close();
    }
    _subs.clear();
  }
}

void main() {
  test('NvWebViewHost in-process and default registry client', () async {
    final backend = InMemoryWebViewBackend();
    final host = NvWebViewHost(backend: backend);
    host.registerDefault();
    try {
      final client = WebViewClient();
      expect(client.capabilities().supported, isTrue);

      final sid = client.createSession(
        const WebViewConfig(
          initialUrl: 'https://example.com/',
          allowsBackForward: true,
          javascriptEnabled: true,
          userAgent: null,
          dataPartition: null,
          ephemeral: false,
        ),
      );
      client.navigate(sid, 'https://example.com/guide');
      expect(client.currentUrl(sid), 'https://example.com/guide');
      final evalRes = await client.evaluateScript(sid, 'document.title');
      expect(evalRes, isNotEmpty);

      expect(() => client.navigate(sid, 'javascript:alert(1)'), throwsA(isA<DirectException>()));
      client.closeSession(sid);
    } finally {
      NvServiceRegistry.unregisterProvider(WebViewDirectConstants.serviceId);
      host.dispose();
    }
  });

  test('WebViewClient wire transport events: fan-out, pause/resume, cancel, malformed', () async {
    final backend = InMemoryWebViewBackend();
    final host = NvWebViewHost(backend: backend);
    final tx = _MemoryWebViewTransport(host);
    final client = WebViewClient.transport(tx);
    try {
      final sid = client.createSession(
        const WebViewConfig(
          initialUrl: 'https://example.com/',
          allowsBackForward: true,
          javascriptEnabled: true,
          userAgent: null,
          dataPartition: null,
          ephemeral: false,
        ),
      );
      final seenA = <String>[];
      final seenB = <String>[];
      final msgs = <String>[];

      final subA = client.loadEnd.listen((e) => seenA.add(e.url));
      final subB = client.loadEnd.listen((e) => seenB.add(e.url));
      final subM = client.message.listen((e) => msgs.add(e.body));

      subB.pause();
      tx.emitRaw(WebViewDirectConstants.eventLoadEnd, Uint8List.fromList(<int>[0xFF]));
      tx.emitLoadEnd(sid, 'https://example.com/1');
      tx.emitLoadEnd(sid, 'https://example.com/2');
      tx.emitMessage(sid, 'hello');
      await Future<void>.delayed(Duration.zero);

      expect(seenA, <String>['https://example.com/1', 'https://example.com/2']);
      expect(seenB, isEmpty);
      expect(msgs, <String>['hello']);

      await subA.cancel();
      subB.resume();
      await Future<void>.delayed(Duration.zero);
      expect(seenB, <String>['https://example.com/1', 'https://example.com/2']);

      tx.emitLoadEnd(sid, 'https://example.com/3');
      await Future<void>.delayed(Duration.zero);
      expect(seenA.length, 2);
      expect(seenB.length, 3);

      await subB.cancel();
      await subM.cancel();
      expect(tx.activeSubscribers, 0);
      expect(tx.cancelCount, 3);
      client.closeSession(sid);
      await tx.closeAll();
    } finally {
      host.dispose();
    }
  });

  test('WebViewClient delivers events across live libnv_runtime router transport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }

    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = WebViewClient.transport(transport);
    try {
      final seen1 = <String>[];
      final seen2 = <String>[];
      final s1 = client.loadEnd.listen((e) => seen1.add(e.url));
      final s2 = client.loadEnd.listen((e) => seen2.add(e.url));

      session.pushHostEvent(
        WebViewDirectConstants.serviceId,
        WebViewDirectConstants.eventLoadEnd,
        const WebViewLoadEndEvent(
          sessionId: 1,
          url: 'https://example.com/live',
          canGoBack: true,
          canGoForward: false,
        ).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(seen1, <String>['https://example.com/live']);
      expect(seen2, <String>['https://example.com/live']);
      await s1.cancel();
      await s2.cancel();

      var hits = 0;
      for (var i = 0; i < 50; i++) {
        final s = client.message.listen((_) => hits += 1);
        session.pushHostEvent(
          WebViewDirectConstants.serviceId,
          WebViewDirectConstants.eventMessage,
          const WebViewMessageEvent(sessionId: 1, body: 'tick').encodeWire(),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(hits, greaterThanOrEqualTo(50));
    } finally {
      transport.dispose();
      session.dispose();
    }
  });
}
