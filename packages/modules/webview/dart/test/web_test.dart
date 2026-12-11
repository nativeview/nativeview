/// Web-safe test suite verifying `package:nativeview_webview_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'package:nativeview_webview_dart/web.dart';
import 'package:test/test.dart';

final class _RecordingCallbacks implements NvWebViewPlatformCallbacks {
  final List<String> events = <String>[];

  @override
  bool shouldAllowNavigation(int sessionId, String url) => NvWebviewUrlPolicy.isSafeUrl(url);

  @override
  void onNavigationStarted(int sessionId, String url) => events.add('start:$sessionId:$url');

  @override
  void onProgressChanged(int sessionId, int progressBps) => events.add('prog:$sessionId:$progressBps');

  @override
  void onNavigationFinished(
    int sessionId,
    String url, {
    required bool canGoBack,
    required bool canGoForward,
  }) =>
      events.add('end:$sessionId:$url:$canGoBack:$canGoForward');

  @override
  void onNavigationError(int sessionId, int code, String message, {bool isMainFrame = true}) =>
      events.add('err:$sessionId:$code:$message');

  @override
  void onScriptMessage(int sessionId, String body) => events.add('msg:$sessionId:$body');
}

void main() {
  test('NvWebviewUrlPolicy validates URLs, clamps UTF-8 messages, and encodes/decodes JS strings', () {
    expect(NvWebviewUrlPolicy.maxUrlBytes, NvWebviewPolicy.webviewMaxUrlBytes);
    expect(NvWebviewUrlPolicy.maxMessageBytes, NvWebviewPolicy.webviewMaxMessageBytes);

    expect(NvWebviewUrlPolicy.validateUrl('  https://example.com/a'), 'https://example.com/a');
    expect(NvWebviewUrlPolicy.validateUrl('about:blank'), 'about:blank');
    expect(NvWebviewUrlPolicy.isSafeUrl('javascript:alert(1)'), isFalse);
    expect(NvWebviewUrlPolicy.isSafeUrl('file:///etc/passwd'), isFalse);
    expect(NvWebviewUrlPolicy.isSafeUrl('//evil.example/x'), isFalse);
    expect(NvWebviewUrlPolicy.isSafeUrl('https://bad host.example/'), isFalse);

    expect(NvWebviewUrlPolicy.validateMessageBody('hello'), 'hello');
    expect(NvWebviewUrlPolicy.clampMessageBody('hello😀world', maxBytes: 7), 'hello');
    expect(NvWebviewUrlPolicy.jsonStringLiteral('a"b\nc'), r'"a\"b\nc"');
    expect(NvWebviewUrlPolicy.decodeJsEvalResult(r'"hi\nthere"'), 'hi\nthere');
    expect(NvWebviewUrlPolicy.decodeJsEvalResult(null), 'undefined');
  });

  test('InMemoryWebViewBackend, UnsupportedWebViewBackend, and WebViewTable work without dart:ffi', () async {
    expect(NvWebviewTables.all, isNotEmpty);
    expect(WebViewTable.words, 4);

    const unsupported = UnsupportedWebViewBackend();
    expect(unsupported.capabilities().supported, isFalse);
    expect(
      () => unsupported.navigate(1, 'https://example.com'),
      throwsA(isA<Exception>()),
    );

    final cb = _RecordingCallbacks();
    final backend = InMemoryWebViewBackend(
      scriptEvaluator: (sid, script, reqId) => 'eval:$sid:$script',
    )..attachCallbacks(cb);
    expect(backend.capabilities().supported, isTrue);

    const cfg = WebViewConfig(
      initialUrl: 'https://example.com/1',
      javascriptEnabled: true,
      allowsBackForward: true,
      userAgent: '',
      dataPartition: 'web-partition',
      ephemeral: false,
    );
    backend.createSession(1, cfg, cfg.initialUrl);
    backend.navigate(1, 'https://example.com/2');
    expect(backend.canGoBack(1), isTrue);
    expect(backend.canGoForward(1), isFalse);
    backend.goBack(1);
    expect(backend.liveUrl(1), 'https://example.com/1');
    expect(backend.canGoForward(1), isTrue);
    expect(await backend.evaluateScript(1, '1+1', requestId: 42), 'eval:1:1+1');
    expect(backend.simulateNavigationRequest(1, 'https://example.com/ok'), isTrue);
    expect(backend.simulateNavigationRequest(1, 'javascript:void(0)'), isFalse);
    backend.simulatePageMessage(1, '{"ok":true}');
    expect(cb.events, contains('msg:1:{"ok":true}'));
    backend.destroySession(1);
    expect(backend.sessionCount, 0);
  });
}
