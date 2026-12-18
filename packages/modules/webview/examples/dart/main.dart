import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';

Future<void> main() async {
  final host = NvWebViewHost(backend: InMemoryWebViewBackend());
  host.registerDefault();

  // #region quickstart
  final webview = WebViewClient();
  final sid = webview.createSession(
    const WebViewConfig(
      initialUrl: 'https://example.com/',
      allowsBackForward: true,
      javascriptEnabled: true,
      userAgent: null,
      dataPartition: null,
      ephemeral: false,
    ),
  );
  webview.navigate(sid, 'https://example.com/docs');
  final url = webview.currentUrl(sid);
  final result = await webview.evaluateScript(sid, 'document.title');
  webview.closeSession(sid);
  // #endregion quickstart

  host.dispose();
  assert(url == 'https://example.com/docs' && result.isNotEmpty);
  print('Dart WebViewClient example passed: url=$url');
}
