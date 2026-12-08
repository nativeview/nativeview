import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_webview_flutter/web.dart';
import 'package:webview_showcase_flutter/main.dart';

Future<void> _scrollAndTap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  const methodChannel = MethodChannel(nvWebViewFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(methodChannel, null);
  });

  testWidgets(
    'exercises full InMemoryWebViewBackend lifecycle: capabilities, session, loadHtml, navigation, history, bridge, and close',
    (tester) async {
      final controller = WebViewShowcaseController(initialMode: WebViewBackendMode.inMemory);
      addTearDown(controller.dispose);

      await tester.pumpWidget(WebViewShowcaseApp(controller: controller));
      await tester.pumpAndSettle();

      // 1. Capabilities query.
      await _scrollAndTap(tester, find.byKey(const Key('btn-query-caps')));
      expect(controller.capabilities?.supported, isTrue);
      expect(controller.capabilities?.supportsLoadHtml, isTrue);
      expect(find.text('supported: Yes'), findsOneWidget);

      // 2. Create session + load interactive offline HTML.
      await _scrollAndTap(tester, find.byKey(const Key('btn-create-session')));
      expect(controller.sessionId, greaterThan(0));
      final sid = controller.sessionId;

      await _scrollAndTap(tester, find.byKey(const Key('btn-load-html')));
      expect(controller.currentUrl, DemoHtml.defaultBaseUrl);
      expect(controller.events.any((e) => e.kind == LogEventKind.loadStart), isTrue);
      expect(controller.events.any((e) => e.kind == LogEventKind.loadEnd), isTrue);

      // 3. Navigate to about:blank and step Back / Forward through history.
      await _scrollAndTap(tester, find.byKey(const Key('preset-about')));
      expect(controller.currentUrl, 'about:blank');
      expect(controller.navigationState?.canGoBack, isTrue);

      await _scrollAndTap(tester, find.byKey(const Key('btn-go-back')));
      expect(controller.currentUrl, DemoHtml.defaultBaseUrl);
      expect(controller.navigationState?.canGoForward, isTrue);

      await _scrollAndTap(tester, find.byKey(const Key('btn-go-forward')));
      expect(controller.currentUrl, 'about:blank');

      // 4. Disable back/forward policy -> goBack fails with PermissionDenied (-3).
      await _scrollAndTap(tester, find.byKey(const Key('switch-allows-back-forward')));
      expect(controller.allowsBackForward, isFalse);
      await _scrollAndTap(tester, find.byKey(const Key('btn-go-back')));
      expect(controller.lastError, contains('Error (${ModStatus.permissionDenied.code}, PermissionDenied)'));

      // Re-enable back/forward.
      await _scrollAndTap(tester, find.byKey(const Key('switch-allows-back-forward')));
      expect(controller.allowsBackForward, isTrue);

      // 5. Post message, evaluate script, and receive simulated JS -> native message.
      await _scrollAndTap(tester, find.byKey(const Key('btn-load-html')));
      await _scrollAndTap(tester, find.byKey(const Key('btn-post-message')));
      expect(controller.postedMessageCount, 1);

      await _scrollAndTap(tester, find.byKey(const Key('btn-eval-script')));
      expect(controller.lastEvalResult, DemoHtml.interactiveTitle);
      expect(find.byKey(const Key('eval-result-readout')), findsOneWidget);

      await _scrollAndTap(tester, find.byKey(const Key('btn-simulate-js-message')));
      expect(controller.receivedMessageCount, 1);
      expect(controller.lastPageMessage, 'js-ping #1');
      expect(controller.events.any((e) => e.kind == LogEventKind.message), isTrue);

      // 6. Close session cleanly.
      await _scrollAndTap(tester, find.byKey(const Key('btn-close-session')));
      expect(controller.sessionId, 0);
      expect(controller.activeSessionCount, 0);
      expect(controller.lastOperation, 'Closed session #$sid');
    },
  );

  testWidgets(
    'surfaces single-source NvWebviewUrlPolicy rejections without disturbing active page',
    (tester) async {
      final controller = WebViewShowcaseController(initialMode: WebViewBackendMode.inMemory);
      addTearDown(controller.dispose);

      await tester.pumpWidget(WebViewShowcaseApp(controller: controller));
      await tester.pumpAndSettle();

      await _scrollAndTap(tester, find.byKey(const Key('btn-create-session')));
      await _scrollAndTap(tester, find.byKey(const Key('preset-about')));
      final activeSid = controller.sessionId;
      expect(controller.currentUrl, 'about:blank');

      final expectedPrefix = 'Error (${ModStatus.invalidArg.code}, InvalidArg)';
      for (final probe in SecurityProbe.values) {
        await _scrollAndTap(tester, find.byKey(Key(probe.keyName)));
        expect(controller.lastError, isNotNull, reason: 'Expected rejection for ${probe.name}');
        expect(
          controller.lastError,
          contains(expectedPrefix),
          reason: 'Expected InvalidArg for ${probe.name}, got ${controller.lastError}',
        );
      }

      expect(find.byKey(const Key('status-error-banner')), findsOneWidget);
      expect(controller.sessionId, activeSid);
      expect(controller.currentUrl, 'about:blank');
    },
  );

  testWidgets(
    'exercises FlutterWebViewChannelBackend over mocked MethodChannel including inbound callbacks',
    (tester) async {
      final outgoing = <MethodCall>[];
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(methodChannel, (call) async {
        outgoing.add(call);
        switch (call.method) {
          case 'capabilities':
            return <String, Object?>{
              'supported': true,
              'supportsEvaluateScript': true,
              'supportsPostMessage': true,
              'supportsHistoryQuery': true,
              'supportsLoadHtml': true,
            };
          case 'evaluateScript':
            final args = call.arguments as Map<Object?, Object?>;
            if (args['script'] == 'denied()') {
              throw PlatformException(
                code: 'NV_${ModStatus.permissionDenied.code}',
                message: 'JavaScript disabled',
              );
            }
            return 'NativeView Channel Title';
          default:
            return null;
        }
      });

      final backend = FlutterWebViewChannelBackend();
      final controller = WebViewShowcaseController(
        initialMode: WebViewBackendMode.nativeChannel,
        customBackend: backend,
      );
      addTearDown(controller.dispose);

      await tester.pumpWidget(WebViewShowcaseApp(controller: controller));
      await tester.pumpAndSettle();

      await controller.queryCapabilities();
      await tester.pumpAndSettle();
      expect(controller.capabilities?.supported, isTrue);

      final sid = controller.createSession(initialUrl: 'about:blank');
      expect(sid, isNotNull);
      await tester.pump();

      controller.loadDemoHtml();
      controller.postMessage('hello-channel');
      await controller.evaluateScript('document.title');
      expect(controller.lastEvalResult, 'NativeView Channel Title');

      await controller.evaluateScript('denied()');
      expect(controller.lastError, contains('Error (${ModStatus.permissionDenied.code}, PermissionDenied)'));

      // Simulate native push callbacks arriving over MethodChannel.
      const codec = StandardMethodCodec();
      await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        nvWebViewFlutterChannelName,
        codec.encodeMethodCall(
          MethodCall('onNavigationFinished', <String, Object?>{
            'sessionId': sid,
            'url': DemoHtml.defaultBaseUrl,
            'canGoBack': true,
            'canGoForward': false,
          }),
        ),
        (_) {},
      );
      await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        nvWebViewFlutterChannelName,
        codec.encodeMethodCall(
          MethodCall('onScriptMessage', <String, Object?>{
            'sessionId': sid,
            'body': 'native-bridge-reply',
          }),
        ),
        (_) {},
      );
      await tester.pump();

      expect(controller.currentUrl, DemoHtml.defaultBaseUrl);
      expect(controller.navigationState?.canGoBack, isTrue);
      expect(controller.lastPageMessage, 'native-bridge-reply');
      expect(controller.events.any((e) => e.kind == LogEventKind.loadEnd), isTrue);
      expect(controller.events.any((e) => e.kind == LogEventKind.message), isTrue);

      controller.closeSession();
      await tester.pump();
      expect(controller.sessionId, 0);
      expect(
        outgoing.map((c) => c.method),
        containsAll(<String>['capabilities', 'createSession', 'loadHtml', 'postMessage', 'evaluateScript', 'destroySession']),
      );
    },
  );

  testWidgets(
    'swapping controller detaches old stage view and attaches new controller cleanly, updating attached telemetry without lag',
    (tester) async {
      final first = WebViewShowcaseController(initialMode: WebViewBackendMode.inMemory);
      final second = WebViewShowcaseController(initialMode: WebViewBackendMode.inMemory);
      addTearDown(first.dispose);
      addTearDown(second.dispose);

      first.createSession(initialUrl: 'about:blank');
      second.createSession(initialUrl: 'about:blank');

      await tester.pumpWidget(WebViewShowcaseApp(controller: first));
      // Post-frame attachment notify schedules one rebuild frame to reflect attached=true immediately.
      await tester.pumpAndSettle();
      expect(first.navigationState?.attached, isTrue);
      expect(find.textContaining('attached=true'), findsOneWidget);

      await tester.pumpWidget(WebViewShowcaseApp(controller: second));
      await tester.pumpAndSettle();

      expect(first.navigationState?.attached, isFalse);
      expect(second.navigationState?.attached, isTrue);
      expect(find.textContaining('attached=true'), findsOneWidget);
    },
  );

  testWidgets(
    'captures synchronous initial-URL callbacks during createSession and rolls back on failure',
    (tester) async {
      final backend = _RecordingWebViewBackend(emitSyncInitialLoad: true);
      final controller = WebViewShowcaseController(customBackend: backend);
      addTearDown(controller.dispose);

      final firstSid = controller.createSession(initialUrl: 'https://example.com/start');
      expect(firstSid, isNotNull);
      expect(controller.sessionId, firstSid);
      expect(controller.events.any((e) => e.kind == LogEventKind.loadStart), isTrue);
      expect(controller.events.any((e) => e.kind == LogEventKind.loadEnd), isTrue);
      expect(controller.currentUrl, 'https://example.com/start');

      // If a subsequent createSession fails, the previous active session remains intact.
      backend.failNextCreate = true;
      final failedSid = controller.createSession(initialUrl: 'https://example.com/fail');
      expect(failedSid, isNull);
      expect(controller.sessionId, firstSid);
      expect(controller.currentUrl, 'https://example.com/start');
      expect(controller.lastError, contains('createSession'));
    },
  );

  testWidgets(
    'guards queryCapabilities against backend switch/dispose race and cancels superseded/closed/disposed evals',
    (tester) async {
      // 1. Stale refreshCapabilities completion after switchBackendMode / dispose is ignored.
      final capsGate = Completer<Map<String, Object?>>();
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(methodChannel, (call) {
        if (call.method == 'capabilities') {
          return capsGate.future;
        }
        return Future<Object?>.value(null);
      });

      final channelController = WebViewShowcaseController(initialMode: WebViewBackendMode.nativeChannel);
      final capsFuture = channelController.queryCapabilities();
      await channelController.switchBackendMode(WebViewBackendMode.inMemory);
      expect(channelController.capabilities?.supported, isTrue);
      capsGate.complete(<String, Object?>{
        'supported': false,
        'supportsEvaluateScript': false,
        'supportsPostMessage': false,
        'supportsHistoryQuery': false,
        'supportsLoadHtml': false,
      });
      await capsFuture;
      expect(channelController.capabilities?.supported, isTrue);
      channelController.dispose();

      // 2. Pending evaluateScript cancelled on supersession, closeSession, and dispose.
      final backend = _RecordingWebViewBackend();
      final controller = WebViewShowcaseController(customBackend: backend);
      controller.createSession(initialUrl: 'about:blank');

      final eval1 = controller.evaluateScript('first()');
      final req1 = backend.evalCompleters.keys.single;
      final eval2 = controller.evaluateScript('second()');
      expect(backend.cancelledEvalIds, contains(req1));
      final req2 = backend.evalCompleters.keys.where((id) => id != req1).single;

      // Late completion of superseded eval1 must not overwrite state.
      backend.evalCompleters[req1]!.complete('stale-1');
      await eval1;
      expect(controller.lastEvalResult, isNull);
      expect(controller.isEvaluating, isTrue);

      // Closing session cancels active eval2.
      controller.closeSession();
      expect(backend.cancelledEvalIds, contains(req2));
      expect(controller.isEvaluating, isFalse);
      backend.evalCompleters[req2]!.complete('late-2');
      await eval2;
      expect(controller.lastEvalResult, isNull);

      // Disposing controller cancels active eval3.
      controller.createSession(initialUrl: 'about:blank');
      final eval3 = controller.evaluateScript('third()');
      final req3 = backend.evalCompleters.keys.last;
      controller.dispose();
      expect(backend.cancelledEvalIds, contains(req3));
      backend.evalCompleters[req3]!.complete('late-3');
      await eval3;
    },
  );
}

final class _RecordingWebViewBackend implements NvWebViewPlatformBackend {
  _RecordingWebViewBackend({this.emitSyncInitialLoad = false});

  final bool emitSyncInitialLoad;
  bool failNextCreate = false;
  NvWebViewPlatformCallbacks? _callbacks;
  final Map<int, String> _urls = <int, String>{};
  final Map<int, Completer<String>> evalCompleters = <int, Completer<String>>{};
  final List<int> cancelledEvalIds = <int>[];

  @override
  void attachCallbacks(NvWebViewPlatformCallbacks? callbacks) {
    _callbacks = callbacks;
  }

  @override
  WebViewCapabilities capabilities() => const WebViewCapabilities(
        supported: true,
        supportsEvaluateScript: true,
        supportsPostMessage: true,
        supportsHistoryQuery: true,
        supportsLoadHtml: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );

  @override
  void createSession(int sessionId, WebViewConfig config, String? validatedInitialUrl) {
    if (failNextCreate) {
      failNextCreate = false;
      throw DirectException(ModStatus.internalError.code, 'injected create failure');
    }
    _urls[sessionId] = validatedInitialUrl ?? '';
    if (emitSyncInitialLoad && validatedInitialUrl != null && validatedInitialUrl.isNotEmpty) {
      _callbacks?.onNavigationStarted(sessionId, validatedInitialUrl);
      _callbacks?.onNavigationFinished(
        sessionId,
        validatedInitialUrl,
        canGoBack: false,
        canGoForward: false,
      );
    }
  }

  @override
  void destroySession(int sessionId) {
    _urls.remove(sessionId);
  }

  @override
  void navigate(int sessionId, String validatedUrl) {
    _urls[sessionId] = validatedUrl;
  }

  @override
  void loadHtml(int sessionId, String html, String? validatedBaseUrl) {
    _urls[sessionId] = validatedBaseUrl ?? 'about:blank';
  }

  @override
  void reload(int sessionId) {}

  @override
  void stopLoading(int sessionId) {}

  @override
  void goBack(int sessionId) {}

  @override
  void goForward(int sessionId) {}

  @override
  void setAllowsBackForward(int sessionId, bool enabled) {}

  @override
  void setScrollable(int sessionId, bool scrollable) {}

  @override
  void postMessage(int sessionId, String message) {}

  @override
  Future<String> evaluateScript(int sessionId, String script, {int requestId = 0}) {
    final completer = Completer<String>();
    evalCompleters[requestId] = completer;
    return completer.future;
  }

  @override
  void cancelEvaluateScript(int requestId) {
    cancelledEvalIds.add(requestId);
  }

  @override
  bool canGoBack(int sessionId) => false;

  @override
  bool canGoForward(int sessionId) => false;

  @override
  String? liveUrl(int sessionId) => _urls[sessionId];

  @override
  void attachView(int sessionId, Object viewToken, {required bool scrollable}) {}

  @override
  void detachView(int sessionId, Object viewToken) {}

  @override
  void dispose() {
    _callbacks = null;
  }
}
