import 'dart:async';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';
import 'package:test/test.dart';

final class _RecordedEvent {
  const _RecordedEvent(this.kind, this.surfaceId, this.sessionId, this.fields);

  final String kind;
  final int surfaceId;
  final int sessionId;
  final Map<String, Object?> fields;
}

final class _RecordingSink implements NvWebViewEventSink {
  final List<_RecordedEvent> events = <_RecordedEvent>[];

  @override
  void onLoadStart(NvSurfaceToken surface, int sessionId, String url) =>
      events.add(_RecordedEvent('load_start', surface.surfaceId, sessionId, <String, Object?>{'url': url}));

  @override
  void onLoadEnd(NvSurfaceToken surface, int sessionId, String url, bool canGoBack, bool canGoForward) =>
      events.add(_RecordedEvent('load_end', surface.surfaceId, sessionId, <String, Object?>{
        'url': url,
        'canGoBack': canGoBack,
        'canGoForward': canGoForward,
      }));

  @override
  void onError(NvSurfaceToken surface, int sessionId, int code, String message) =>
      events.add(_RecordedEvent('error', surface.surfaceId, sessionId, <String, Object?>{
        'code': code,
        'message': message,
      }));

  @override
  void onMessage(NvSurfaceToken surface, int sessionId, String body) =>
      events.add(_RecordedEvent('message', surface.surfaceId, sessionId, <String, Object?>{'body': body}));
}

WebViewConfig _cfg({
  String initialUrl = 'https://example.com',
  bool allowsBackForward = true,
  bool javascriptEnabled = true,
  String? userAgent,
  String? dataPartition,
  bool ephemeral = false,
}) =>
    WebViewConfig(
      initialUrl: initialUrl,
      allowsBackForward: allowsBackForward,
      javascriptEnabled: javascriptEnabled,
      userAgent: userAgent,
      dataPartition: dataPartition,
      ephemeral: ephemeral,
    );

final class _StaleHistoryBackend extends InMemoryWebViewBackend {
  int goBackCalls = 0;
  int goForwardCalls = 0;

  @override
  bool canGoBack(int sessionId) => false;

  @override
  bool canGoForward(int sessionId) => false;

  @override
  void goBack(int sessionId) {
    goBackCalls++;
    super.goBack(sessionId);
  }

  @override
  void goForward(int sessionId) {
    goForwardCalls++;
    super.goForward(sessionId);
  }
}

final class _ReentrantClosingSink implements NvWebViewEventSink {
  _ReentrantClosingSink(this.host);

  final NvWebViewHost host;
  int loadStarts = 0;

  @override
  void onLoadStart(NvSurfaceToken surface, int sessionId, String url) {
    loadStarts++;
    host.closeSession(surface, sessionId);
  }

  @override
  void onLoadEnd(NvSurfaceToken surface, int sessionId, String url, bool canGoBack, bool canGoForward) {}

  @override
  void onError(NvSurfaceToken surface, int sessionId, int code, String message) {}

  @override
  void onMessage(NvSurfaceToken surface, int sessionId, String body) {}
}

void main() {
  group('NvWebViewHost control plane', () {
    test('navigation, history, progress, main-frame error filtering, and back/forward policy', () {
      final backend = InMemoryWebViewBackend(autoCompleteNavigation: false);
      final sink = _RecordingSink();
      final host = NvWebViewHost(backend: backend, eventSink: sink);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final caps = host.capabilities(s1);
      expect(caps.supported, isTrue);
      expect(caps.supportsEvaluateScript, isTrue);

      final sid = host.createSession(s1, _cfg(initialUrl: 'https://a.example'));
      expect(sid, greaterThan(0));
      expect(host.currentUrl(s1, sid), 'https://a.example');
      expect(host.navigationState(s1, sid).isLoading, isTrue);
      expect(host.navigationState(s1, sid).progressBps, 0);

      backend.simulateProgress(sid, 4500);
      expect(host.navigationState(s1, sid).progressBps, 4500);
      backend.simulateProgress(sid, 99999);
      expect(host.navigationState(s1, sid).progressBps, 10000);

      backend.simulateLoadEnd(sid, 'https://a.example');
      expect(host.navigationState(s1, sid).isLoading, isFalse);
      expect(host.navigationState(s1, sid).progressBps, 10000);

      // Navigate to second page, test back/forward history.
      host.navigate(s1, sid, '  HTTPS://b.example/p');
      expect(host.currentUrl(s1, sid), 'HTTPS://b.example/p');
      backend.simulateLoadEnd(sid, 'HTTPS://b.example/p');
      expect(host.navigationState(s1, sid).canGoBack, isTrue);
      expect(host.navigationState(s1, sid).canGoForward, isFalse);

      host.goBack(s1, sid);
      backend.simulateLoadEnd(sid, 'https://a.example');
      expect(host.currentUrl(s1, sid), 'https://a.example');
      expect(host.navigationState(s1, sid).canGoBack, isFalse);
      expect(host.navigationState(s1, sid).canGoForward, isTrue);

      // Disable back/forward -> queries return false and goForward throws PERMISSION_DENIED.
      host.setAllowsBackForward(s1, sid, false);
      expect(host.navigationState(s1, sid).canGoForward, isFalse);
      expect(
        () => host.goForward(s1, sid),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
      );
      host.setAllowsBackForward(s1, sid, true);
      host.goForward(s1, sid);
      backend.simulateLoadEnd(sid, 'HTTPS://b.example/p');
      expect(host.currentUrl(s1, sid), 'HTTPS://b.example/p');

      // Sub-frame error is ignored; main-frame error stops loading and emits error event.
      host.reload(s1, sid);
      expect(host.navigationState(s1, sid).isLoading, isTrue);
      backend.simulateError(sid, 404, 'subframe missing', isMainFrame: false);
      expect(host.navigationState(s1, sid).isLoading, isTrue);
      expect(sink.events.where((e) => e.kind == 'error'), isEmpty);

      backend.simulateError(sid, -2, 'DNS lookup failed', isMainFrame: true);
      expect(host.navigationState(s1, sid).isLoading, isFalse);
      final errEv = sink.events.where((e) => e.kind == 'error').single;
      expect(errEv.fields['code'], -2);
      expect(errEv.fields['message'], 'DNS lookup failed');

      // Link/redirect navigation policy callback blocks javascript: and allows https://.
      expect(backend.simulateNavigationRequest(sid, 'javascript:alert(1)'), isFalse);
      expect(backend.simulateNavigationRequest(sid, 'https://safe.example'), isTrue);

      // loadHtml with null and validated baseUrl.
      host.loadHtml(s1, sid, '<h1>Hi</h1>', null);
      expect(host.currentUrl(s1, sid), 'about:blank');
      host.loadHtml(s1, sid, '<h1>Hi</h1>', 'https://base.example');
      expect(host.currentUrl(s1, sid), 'https://base.example');
      expect(
        () => host.loadHtml(s1, sid, '<h1>x</h1>', 'javascript:alert(1)'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // stopLoading clears loading flag.
      host.stopLoading(s1, sid);
      expect(host.navigationState(s1, sid).isLoading, isFalse);
    });

    test('enforces anti-oracle NOT_FOUND cross-surface ownership and onSurfaceTeardown', () {
      final backend = InMemoryWebViewBackend();
      final host = NvWebViewHost(backend: backend);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final s1Reload = nvSurfaceToken(surfaceId: 1, reloadGen: 2);
      final s2 = nvSurfaceToken(surfaceId: 2, reloadGen: 1);

      final sid1 = host.createSession(s1, _cfg(allowsBackForward: false, javascriptEnabled: false));
      final sid2 = host.createSession(s2, _cfg(initialUrl: 'https://s2.example'));

      void expectNotFound(void Function() fn) {
        expect(
          fn,
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
        );
      }

      // Cross-surface and stale-reloadGen calls ALWAYS fail with NOT_FOUND (even with invalid args
      // or disabled permissions) so foreign surfaces cannot probe session existence or config.
      for (final foreign in <NvSurfaceToken>[s2, s1Reload]) {
        expectNotFound(() => host.navigate(foreign, sid1, 'javascript:alert(1)'));
        expectNotFound(() => host.loadHtml(foreign, sid1, '<p/>', 'javascript:alert(1)'));
        expectNotFound(() => host.reload(foreign, sid1));
        expectNotFound(() => host.stopLoading(foreign, sid1));
        expectNotFound(() => host.goBack(foreign, sid1));
        expectNotFound(() => host.goForward(foreign, sid1));
        expectNotFound(() => host.setAllowsBackForward(foreign, sid1, true));
        expectNotFound(() => host.navigationState(foreign, sid1));
        expectNotFound(() => host.currentUrl(foreign, sid1));
        expectNotFound(() => host.postMessage(foreign, sid1, 'x' * (NvWebviewPolicy.webviewMaxMessageBytes + 1)));
        expectNotFound(() => host.closeSession(foreign, sid1));
      }

      // onSurfaceTeardown reaps only s1 sessions, leaving s2 intact.
      host.onSurfaceTeardown(s1);
      expect(host.sessionCount, 1);
      expectNotFound(() => host.currentUrl(s1, sid1));
      expect(host.currentUrl(s2, sid2), 'https://s2.example');
    });

    test('postMessage validates size/JS-enabled and inbound messages clamp on UTF-8 boundaries', () {
      final backend = InMemoryWebViewBackend();
      final sink = _RecordingSink();
      final host = NvWebViewHost(backend: backend, eventSink: sink);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final jsOff = host.createSession(s1, _cfg(javascriptEnabled: false));
      expect(
        () => host.postMessage(s1, jsOff, 'hello'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
      );
      // Inbound message ignored when JS is disabled.
      backend.simulatePageMessage(jsOff, 'secret');
      expect(sink.events.where((e) => e.kind == 'message'), isEmpty);

      final jsOn = host.createSession(s1, _cfg(javascriptEnabled: true));
      host.postMessage(s1, jsOn, 'ping');
      expect(backend.sessionOf(jsOn)!.postedMessages, <String>['ping']);

      final oversized = 'a' * (NvWebviewPolicy.webviewMaxMessageBytes + 1);
      expect(
        () => host.postMessage(s1, jsOn, oversized),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // Oversized inbound page message is clamped cleanly to <= maxMessageBytes.
      final hugeEmoji = '😀' * ((NvWebviewPolicy.webviewMaxMessageBytes ~/ 4) + 10);
      backend.simulatePageMessage(jsOn, hugeEmoji);
      final msgEv = sink.events.where((e) => e.kind == 'message').single;
      final body = msgEv.fields['body']! as String;
      expect(utf8EncodedLength(body), NvWebviewPolicy.webviewMaxMessageBytes);
    });

    test('evaluateScript handles async completion, mid-flight cancel, pre-cancel tombstones, and close cancellation',
        () async {
      final completers = <int, Completer<String>>{};
      final backend = InMemoryWebViewBackend(
        scriptEvaluator: (sid, script, reqId) {
          final c = Completer<String>();
          completers[reqId] = c;
          return c.future;
        },
      );
      final host = NvWebViewHost(backend: backend);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final s2 = nvSurfaceToken(surfaceId: 2, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(javascriptEnabled: true));

      // Cross-surface evaluateScript fails with NOT_FOUND.
      await expectLater(
        host.evaluateScript(s2, sid, '1+1', requestId: 1),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.notFound.code)),
      );

      // Normal async completion.
      final f10 = host.evaluateScript(s1, sid, '1+1', requestId: 10);
      completers[10]!.complete('2');
      expect(await f10, '2');

      // Mid-flight cancel rejects immediately and suppresses late backend result.
      final f20 = host.evaluateScript(s1, sid, 'slow()', requestId: 20);
      host.cancel(20);
      await expectLater(
        f20,
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
      );
      expect(backend.cancelledRequestIds, contains(20));
      completers[20]!.complete('late-ignored');

      // Pre-arrival cancel tombstone rejects future evaluateScript with matching requestId.
      host.cancel(30);
      await expectLater(
        host.evaluateScript(s1, sid, 'never()', requestId: 30),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
      );
      expect(completers.containsKey(30), isFalse);

      // Closing session cancels all in-flight evals for that session.
      final f40 = host.evaluateScript(s1, sid, 'pending()', requestId: 40);
      host.closeSession(s1, sid);
      await expectLater(
        f40,
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
      );
      completers[40]!.complete('after-close');
    });

    test('1-to-1 view attachment lock and scrollability updates', () {
      final backend = InMemoryWebViewBackend();
      final host = NvWebViewHost(backend: backend);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg());
      final v1 = Object();
      final v2 = Object();

      expect(host.navigationState(s1, sid).attached, isFalse);
      expect(host.attachSessionView(sid, v1, scrollable: true), isTrue);
      expect(host.navigationState(s1, sid).attached, isTrue);
      expect(host.attachSessionView(sid, v2, scrollable: false), isFalse);

      host.setSessionScrollable(sid, v1, false);
      expect(backend.sessionOf(sid)!.scrollable, isFalse);

      host.detachSessionView(sid, v2); // Non-owner detach is ignored.
      expect(host.navigationState(s1, sid).attached, isTrue);

      host.detachSessionView(sid, v1);
      expect(host.navigationState(s1, sid).attached, isFalse);
      expect(host.attachSessionView(sid, v2, scrollable: true), isTrue);
      expect(host.navigationState(s1, sid).attached, isTrue);
    });

    test('forwards goBack/goForward unconditionally even when cached canGoBack/canGoForward is stale', () {
      final backend = _StaleHistoryBackend();
      final host = NvWebViewHost(backend: backend);
      addTearDown(host.dispose);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(initialUrl: 'https://a.example'));
      host.navigate(s1, sid, 'https://b.example');

      // Even though backend reports stale false for canGoBack/canGoForward, host forwards both.
      host.goBack(s1, sid);
      expect(backend.goBackCalls, 1);
      expect(host.currentUrl(s1, sid), 'https://a.example');

      host.goForward(s1, sid);
      expect(backend.goForwardCalls, 1);
      expect(host.currentUrl(s1, sid), 'https://b.example');
    });

    test('deduplicates cancel tombstones, cancels superseded evals on backend, and guards backend setter', () async {
      final completers = <int, Completer<String>>{};
      final backend = InMemoryWebViewBackend(
        scriptEvaluator: (sid, script, reqId) {
          final c = Completer<String>();
          completers[reqId] = c;
          return c.future;
        },
      );
      final host = NvWebViewHost(backend: backend);
      addTearDown(host.dispose);

      // Replacing backend while idle succeeds.
      final nextBackend = InMemoryWebViewBackend(
        scriptEvaluator: (sid, script, reqId) {
          final c = Completer<String>();
          completers[reqId] = c;
          return c.future;
        },
      );
      host.backend = nextBackend;
      expect(identical(host.backend, nextBackend), isTrue);

      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
      final sid = host.createSession(s1, _cfg(javascriptEnabled: true));

      // Replacing backend while sessions are active throws StateError.
      expect(() => host.backend = backend, throwsStateError);

      // Superseding an in-flight requestId cancels it on the backend too.
      final first = host.evaluateScript(s1, sid, 'first()', requestId: 99);
      final second = host.evaluateScript(s1, sid, 'second()', requestId: 99);
      await expectLater(
        first,
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
      );
      expect(nextBackend.cancelledRequestIds, contains(99));
      completers[99]!.complete('second-ok');
      expect(await second, 'second-ok');

      // Duplicate cancel(1) calls must not bloat tombstones or evict valid entries.
      for (var i = 0; i < 300; i++) {
        host.cancel(1);
      }
      for (var id = 2; id <= NvWebViewHost.maxCancelTombstones; id++) {
        host.cancel(id);
      }
      // Request 1 should still be present because 1..256 fit exactly in maxCancelTombstones.
      await expectLater(
        host.evaluateScript(s1, sid, 'nope()', requestId: 1),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
      );

      // Re-entrant close inside eventSink does not crash or leak.
      final reentrantSink = _ReentrantClosingSink(host);
      host.setEventSink(reentrantSink);
      host.navigate(s1, sid, 'https://reentrant.example');
      expect(reentrantSink.loadStarts, 1);
      expect(host.sessionCount, 0);

      // Dispose guards backend setter and cancel().
      host.dispose();
      host.cancel(500);
      expect(() => host.backend = backend, throwsStateError);
    });

    test('validates dataPartition and forwards dataPartition and ephemeral to backend', () {
      final backend = InMemoryWebViewBackend();
      final host = NvWebViewHost(backend: backend);
      addTearDown(host.dispose);
      final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);

      for (final bad in <String>['', '.', '..', 'a..b', 'a/b', r'a\b', 'bad id', 'x' * 129]) {
        expect(
          () => host.createSession(s1, _cfg(dataPartition: bad)),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
          reason: 'invalid dataPartition $bad must fail with INVALID_ARG',
        );
      }
      expect(host.sessionCount, 0);

      final sidPart = host.createSession(s1, _cfg(dataPartition: 'tenant_a.v1', ephemeral: false));
      expect(backend.sessionOf(sidPart)!.dataPartition, 'tenant_a.v1');
      expect(backend.sessionOf(sidPart)!.ephemeral, isFalse);

      final sidEph = host.createSession(s1, _cfg(dataPartition: null, ephemeral: true));
      expect(backend.sessionOf(sidEph)!.dataPartition, isNull);
      expect(backend.sessionOf(sidEph)!.ephemeral, isTrue);
    });
  });
}
