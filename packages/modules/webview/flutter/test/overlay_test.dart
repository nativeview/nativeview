import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_webview_flutter/nativeview_webview_flutter.dart';

final class _FailOnceNavigateBackend extends InMemoryWebViewBackend {
  bool failNextNavigate = false;
  int navigateAttempts = 0;

  @override
  void navigate(int sessionId, String validatedUrl) {
    navigateAttempts++;
    if (failNextNavigate) {
      failNextNavigate = false;
      throw DirectException(ModStatus.ioError.code, 'transient navigate failure');
    }
    super.navigate(sessionId, validatedUrl);
  }
}

final class _RecordingWebViewSink implements NvWebViewEventSink {
  final List<(int code, String message)> errors = <(int, String)>[];

  @override
  void onLoadStart(NvSurfaceToken surface, int sessionId, String url) {}

  @override
  void onLoadEnd(NvSurfaceToken surface, int sessionId, String url, bool canGoBack, bool canGoForward) {}

  @override
  void onError(NvSurfaceToken surface, int sessionId, int code, String message) => errors.add((code, message));

  @override
  void onMessage(NvSurfaceToken surface, int sessionId, String body) {}
}

final _webViewShape = TableShape(
  WebViewTable.key,
  WebViewTable.words,
  !WebViewTable.dense,
  WebViewTable.defaults,
);

SceneReader _webViewScene({
  int sessionId = 0,
  bool scrollable = true,
  String initialUrl = '',
  Rect rect = const Rect.fromLTWH(20, 30, 220, 120),
  Rect? clipParentRect,
  bool hidden = false,
  bool disabled = false,
  double? scaleX,
  int frameId = 1,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 320, 240));
  var parent = root;
  if (clipParentRect != null) {
    parent = b.node(clipParentRect, parent: root);
    b.bits(visualShape, parent, VisualTable.overflowX, NvOverflow.hidden);
    b.bits(visualShape, parent, VisualTable.overflowY, NvOverflow.hidden);
  }
  final n = b.node(rect, parent: parent);
  b
    ..bits(_webViewShape, n, WebViewTable.sessionId, sessionId)
    ..bits(_webViewShape, n, WebViewTable.scrollable, scrollable ? 1 : 0)
    ..str(_webViewShape, n, WebViewTable.initialUrl, initialUrl);
  if (hidden) {
    b.bits(visualShape, n, VisualTable.visibility, NvVisibility.hidden);
  }
  if (disabled) {
    b.bits(interactionShape, n, InteractionTable.disabled, 1);
  }
  if (scaleX != null) {
    b.f32(transformShape, n, TransformTable.scaleX, scaleX);
  }
  return b.build(frameId: Key64(frameId, 0));
}

Widget _wrapCanvas(
  FakeNvCanvasController controller,
  NvWebViewHost host, {
  NvWebViewWidgetBuilder? viewBuilder,
  TargetPlatform? platformOverride,
}) =>
    Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 320,
        height: 240,
        child: NvCanvasView(
          controller: controller,
          overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[
            NvWebViewTableOverlay(
              host: host,
              viewBuilder: viewBuilder,
              platformOverride: platformOverride,
            ),
          ],
        ),
      ),
    );

void main() {
  testWidgets('positions, clips, transforms, disables, and hides WebView overlay nodes', (tester) async {
    final backend = InMemoryWebViewBackend();
    final host = NvWebViewHost(backend: backend);
    addTearDown(host.dispose);

    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid = host.createSession(
      s1,
      const WebViewConfig(
        initialUrl: 'https://example.com',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: null,
        dataPartition: null,
        ephemeral: false,
      ),
    );

    final specs = <NvWebViewPlatformViewSpec>[];
    final controller = FakeNvCanvasController(
      _webViewScene(
        sessionId: sid,
        rect: const Rect.fromLTWH(24, 36, 180, 90),
        clipParentRect: const Rect.fromLTWH(10, 10, 120, 100),
        disabled: true,
        scaleX: 1.25,
      ),
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      _wrapCanvas(
        controller,
        host,
        viewBuilder: (context, spec) {
          specs.add(spec);
          return ColoredBox(key: ValueKey<int>(spec.sessionId), color: const Color(0xFF112233));
        },
      ),
    );
    await tester.pump();

    expect(specs.last.sessionId, sid);
    expect(specs.last.disabled, isTrue);
    expect(host.isSessionAttached(sid), isTrue);
    expect(find.byType(ClipRect), findsOneWidget);
    expect(find.byType(Transform), findsOneWidget);
    final ignore = tester.widget<IgnorePointer>(find.descendant(
      of: find.byType(NvCanvasView),
      matching: find.byType(IgnorePointer),
    ));
    expect(ignore.ignoring, isTrue);

    // Hiding the node unmounts the overlay and detaches (without closing) the host-owned session.
    controller.publish(_webViewScene(sessionId: sid, hidden: true, frameId: 2));
    await tester.pump();
    expect(find.byKey(ValueKey<int>(sid)), findsNothing);
    expect(host.isSessionAttached(sid), isFalse);
    expect(host.sessionCount, 1);
  });

  testWidgets('SSR initial_url bootstrap creates, updates, swaps to managed handle, and cleans up on dispose',
      (tester) async {
    final backend = InMemoryWebViewBackend();
    final host = NvWebViewHost(backend: backend);
    addTearDown(host.dispose);

    final specs = <NvWebViewPlatformViewSpec>[];
    final controller = FakeNvCanvasController(
      _webViewScene(sessionId: 0, initialUrl: 'javascript:alert(1)', frameId: 1),
    );
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      _wrapCanvas(
        controller,
        host,
        viewBuilder: (context, spec) {
          specs.add(spec);
          return SizedBox.expand(key: ValueKey<String>('wv-${spec.sessionId}'));
        },
      ),
    );
    await tester.pump();

    // Blocked initial_url creates zero sessions and never leaks into creationParams.
    expect(host.sessionCount, 0);
    expect(specs.last.sessionId, 0);
    expect(specs.last.initialUrl, '');
    expect(specs.last.creationParams['initialUrl'], '');

    // Safe initial_url creates and attaches a bootstrap session.
    controller.publish(_webViewScene(sessionId: 0, initialUrl: 'https://ssr.example/1', scrollable: false, frameId: 2));
    await tester.pump();
    expect(host.sessionCount, 1);
    final bootSid = specs.last.sessionId;
    expect(bootSid, greaterThan(0));
    expect(host.currentUrl(nvSurfaceToken(), bootSid), 'https://ssr.example/1');
    expect(backend.sessionOf(bootSid)!.scrollable, isFalse);

    // Updating initial_url navigates the existing bootstrap session without recreating it.
    controller.publish(_webViewScene(sessionId: 0, initialUrl: 'https://ssr.example/2', scrollable: true, frameId: 3));
    await tester.pump();
    expect(host.sessionCount, 1);
    expect(specs.last.sessionId, bootSid);
    expect(host.currentUrl(nvSurfaceToken(), bootSid), 'https://ssr.example/2');
    expect(backend.sessionOf(bootSid)!.scrollable, isTrue);

    // Rebinding to a host-owned managed session closes the bootstrap session and attaches managed.
    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final managed1 = host.createSession(
      s1,
      const WebViewConfig(
        initialUrl: 'https://managed1.example',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: null,
        dataPartition: null,
        ephemeral: false,
      ),
    );
    final managed2 = host.createSession(
      s1,
      const WebViewConfig(
        initialUrl: 'https://managed2.example',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: null,
        dataPartition: null,
        ephemeral: false,
      ),
    );

    controller.publish(_webViewScene(sessionId: managed1, frameId: 4));
    await tester.pump();
    expect(host.sessionCount, 2, reason: 'bootstrap session closed; both managed sessions remain');
    expect(host.isSessionAttached(managed1), isTrue);
    expect(host.isSessionAttached(managed2), isFalse);

    // Dynamic handle swap detaches managed1 (without closing) and attaches managed2.
    controller.publish(_webViewScene(sessionId: managed2, frameId: 5));
    await tester.pump();
    expect(host.sessionCount, 2);
    expect(host.isSessionAttached(managed1), isFalse);
    expect(host.isSessionAttached(managed2), isTrue);

    // Disposing the widget tree detaches managed2 without closing it.
    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 2);
    expect(host.isSessionAttached(managed2), isFalse);

    // Verify bootstrap cleanup on dispose directly.
    final bootController = FakeNvCanvasController(
      _webViewScene(sessionId: 0, initialUrl: 'https://disposed-boot.example', frameId: 6),
    );
    addTearDown(bootController.dispose);
    await tester.pumpWidget(
      _wrapCanvas(bootController, host, viewBuilder: (_, spec) => const SizedBox.expand()),
    );
    await tester.pump();
    expect(host.sessionCount, 3);
    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 2, reason: 'SSR bootstrap session is closed automatically on dispose');
  });

  testWidgets('SSR bootstrap navigate failure preserves previous URL for retry and unbound renders SizedBox.shrink',
      (tester) async {
    final backend = _FailOnceNavigateBackend();
    final host = NvWebViewHost(backend: backend);
    addTearDown(host.dispose);

    // Unbound node (sessionId == 0, blocked initialUrl) mounts SizedBox.shrink, zero PlatformViews.
    final unboundCtrl = FakeNvCanvasController(
      _webViewScene(sessionId: 0, initialUrl: 'javascript:alert(1)', frameId: 1),
    );
    addTearDown(unboundCtrl.dispose);
    await tester.pumpWidget(_wrapCanvas(unboundCtrl, host, platformOverride: TargetPlatform.iOS));
    await tester.pump();
    expect(find.byType(UiKitView), findsNothing);
    expect(find.byType(AppKitView), findsNothing);
    expect(find.byType(AndroidView), findsNothing);

    // Bootstrap with safe URL, then fail first navigate to URL 2 and verify next frame retries.
    final bootCtrl = FakeNvCanvasController(
      _webViewScene(sessionId: 0, initialUrl: 'https://retry.example/1', frameId: 2),
    );
    addTearDown(bootCtrl.dispose);
    final specs = <NvWebViewPlatformViewSpec>[];
    await tester.pumpWidget(
      _wrapCanvas(bootCtrl, host, viewBuilder: (_, spec) {
        specs.add(spec);
        return const SizedBox.expand();
      }),
    );
    await tester.pump();
    final sid = specs.last.sessionId;
    expect(host.currentUrl(nvSurfaceToken(), sid), 'https://retry.example/1');

    backend.failNextNavigate = true;
    bootCtrl.publish(_webViewScene(sessionId: 0, initialUrl: 'https://retry.example/2', frameId: 3));
    await tester.pump();
    expect(backend.navigateAttempts, 1);
    expect(host.currentUrl(nvSurfaceToken(), sid), 'https://retry.example/1');

    // A subsequent rebuild with the same target URL retries because _bootstrapUrl was preserved.
    bootCtrl.publish(_webViewScene(sessionId: 0, initialUrl: 'https://retry.example/2', scrollable: false, frameId: 4));
    await tester.pump();
    expect(backend.navigateAttempts, 2);
    expect(host.currentUrl(nvSurfaceToken(), sid), 'https://retry.example/2');
  });

  testWidgets('dispatches UiKitView on iOS, AppKitView on macOS, and AndroidView on Android', (tester) async {
    final backend = InMemoryWebViewBackend();
    final host = NvWebViewHost(backend: backend);
    addTearDown(host.dispose);
    final sid = host.createSession(
      nvSurfaceToken(surfaceId: 1, reloadGen: 1),
      const WebViewConfig(
        initialUrl: 'https://platform.example',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: null,
        dataPartition: null,
        ephemeral: false,
      ),
    );
    final controller = FakeNvCanvasController(_webViewScene(sessionId: sid));
    addTearDown(controller.dispose);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.iOS));
    await tester.pump();
    expect(find.byType(UiKitView), findsOneWidget);
    expect(find.byType(AppKitView), findsNothing);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.macOS));
    await tester.pump();
    expect(find.byType(AppKitView), findsOneWidget);
    expect(find.byType(UiKitView), findsNothing);

    await tester.pumpWidget(_wrapCanvas(controller, host, platformOverride: TargetPlatform.android));
    await tester.pump();
    expect(find.byType(AndroidView), findsOneWidget);
  });

  testWidgets('FlutterWebViewChannelBackend defaults unsupported, maps MissingPluginException, isolates nav errors, and uses unique viewIds',
      (tester) async {
    // 1. Unbound channel: defaults supported=false and maps MissingPluginException -> ModStatus.unsupported.
    const unboundChannel = MethodChannel('test.nv.webview.unbound');
    final unboundBackend = FlutterWebViewChannelBackend(channel: unboundChannel);
    addTearDown(unboundBackend.dispose);
    expect(unboundBackend.capabilities().supported, isFalse);
    expect(unboundBackend.capabilities().supportsEvaluateScript, isFalse);
    await tester.runAsync(() async {
      await expectLater(
        unboundBackend.refreshCapabilities(),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
      await expectLater(
        unboundBackend.evaluateScript(1, '1+1'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
    });

    // 2. Mocked channel with refreshCapabilities, non-nav error isolation, and monotonic view IDs.
    const channel = MethodChannel('test.nv.webview.channel');
    final outgoing = <MethodCall>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      outgoing.add(call);
      if (call.method == 'capabilities') {
        return <String, Object?>{
          'supported': true,
          'supportsEvaluateScript': true,
          'supportsPostMessage': true,
          'supportsHistoryQuery': true,
          'supportsLoadHtml': true,
        };
      }
      if (call.method == 'postMessage') {
        throw PlatformException(code: 'IO_ERR', message: 'bridge busy');
      }
      if (call.method == 'navigate') {
        throw MissingPluginException('missing nav plugin');
      }
      if (call.method == 'evaluateScript') {
        final args = call.arguments as Map<Object?, Object?>;
        if (args['script'] == 'fail()') {
          throw PlatformException(code: 'NV_${ModStatus.permissionDenied.code}', message: 'denied');
        }
        return '42';
      }
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final backend = FlutterWebViewChannelBackend(channel: channel);
    final sink = _RecordingWebViewSink();
    final host = NvWebViewHost(backend: backend, eventSink: sink);
    addTearDown(host.dispose);

    expect(host.capabilities(nvSurfaceToken()).supported, isFalse);
    await backend.refreshCapabilities();
    expect(host.capabilities(nvSurfaceToken()).supported, isTrue);

    final s1 = nvSurfaceToken(surfaceId: 1, reloadGen: 1);
    final sid = host.createSession(
      s1,
      const WebViewConfig(
        initialUrl: 'https://chan.example',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: 'NV/1.0',
        dataPartition: 'tenant-chan',
        ephemeral: true,
      ),
    );
    final createArgs = outgoing.firstWhere((c) => c.method == 'createSession').arguments as Map<Object?, Object?>;
    expect(createArgs['dataPartition'], 'tenant-chan');
    expect(createArgs['ephemeral'], isTrue);

    // Non-navigation error (postMessage) must NOT fire onNavigationError.
    host.postMessage(s1, sid, 'hello');
    await tester.pump();
    expect(sink.errors, isEmpty);

    // Navigation error (navigate MissingPluginException) maps to ModStatus.unsupported.
    host.navigate(s1, sid, 'https://chan.example/next');
    await tester.pump();
    expect(sink.errors.length, 1);
    expect(sink.errors.single.$1, ModStatus.unsupported.code);

    expect(await host.evaluateScript(s1, sid, '21*2', requestId: 7), '42');
    await expectLater(
      host.evaluateScript(s1, sid, 'fail()', requestId: 8),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );

    // Unique monotonic viewIds on attach/detach.
    final tok1 = Object();
    final tok2 = Object();
    expect(host.attachSessionView(sid, tok1, scrollable: true), isTrue);
    host.detachSessionView(sid, tok1);
    expect(host.attachSessionView(sid, tok2, scrollable: true), isTrue);
    final attachIds = outgoing
        .where((c) => c.method == 'attachView')
        .map((c) => (c.arguments as Map<Object?, Object?>)['viewId'])
        .toList();
    expect(attachIds, <Object?>[1, 2]);
    final detachId = (outgoing.firstWhere((c) => c.method == 'detachView').arguments as Map<Object?, Object?>)['viewId'];
    expect(detachId, 1);

    // Simulate inbound native navigation finished callback updating cached back/forward state.
    const codec = StandardMethodCodec();
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      channel.name,
      codec.encodeMethodCall(
        MethodCall('onNavigationFinished', <String, Object?>{
          'sessionId': sid,
          'url': 'https://chan.example/final',
          'canGoBack': true,
          'canGoForward': false,
        }),
      ),
      (_) {},
    );
    final st = host.navigationState(s1, sid);
    expect(st.canGoBack, isTrue);
    expect(st.progressBps, 10000);
    expect(host.currentUrl(s1, sid), 'https://chan.example/final');
    expect(outgoing.map((c) => c.method), containsAll(<String>['createSession', 'postMessage', 'evaluateScript']));
  });
}
