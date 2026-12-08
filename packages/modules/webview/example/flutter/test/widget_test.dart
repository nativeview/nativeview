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
}
