import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_webview_flutter/nativeview_webview_flutter.dart';

void main() {
  testWidgets('standalone NvWebView mounts, rebinds session, updates scrollable, and detaches cleanly', (tester) async {
    final host = NvWebViewHost(backend: InMemoryWebViewBackend());
    addTearDown(host.dispose);

    final sid1 = host.createSession(
      nvSurfaceToken(),
      const WebViewConfig(
        initialUrl: 'https://example.com',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: null,
        dataPartition: null,
        ephemeral: false,
      ),
    );
    final sid2 = host.createSession(
      nvSurfaceToken(),
      const WebViewConfig(
        initialUrl: 'https://example.org',
        allowsBackForward: true,
        javascriptEnabled: true,
        userAgent: null,
        dataPartition: null,
        ephemeral: false,
      ),
    );

    NvWebViewPlatformViewSpec? lastSpec;

    Future<void> pumpWebView({required int sessionId, bool scrollable = true}) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: SizedBox(
            width: 320,
            height: 240,
            child: NvWebView(
              host: host,
              sessionId: sessionId,
              scrollable: scrollable,
              viewBuilder: (context, spec) {
                lastSpec = spec;
                return const SizedBox.expand();
              },
            ),
          ),
        ),
      );
    }

    await pumpWebView(sessionId: sid1, scrollable: true);
    expect(lastSpec?.sessionId, sid1);
    expect(lastSpec?.scrollable, isTrue);

    await pumpWebView(sessionId: sid2, scrollable: false);
    expect(lastSpec?.sessionId, sid2);
    expect(lastSpec?.scrollable, isFalse);

    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 2);
  });

  testWidgets('standalone NvWebView bootstraps and cleans up unmanaged initialUrl session', (tester) async {
    final host = NvWebViewHost(backend: InMemoryWebViewBackend());
    addTearDown(host.dispose);

    NvWebViewPlatformViewSpec? lastSpec;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 320,
          height: 240,
          child: NvWebView(
            host: host,
            initialUrl: 'https://example.com/docs',
            viewBuilder: (context, spec) {
              lastSpec = spec;
              return const SizedBox.expand();
            },
          ),
        ),
      ),
    );

    expect(lastSpec?.sessionId, greaterThan(0));
    expect(lastSpec?.initialUrl, 'https://example.com/docs');
    expect(host.sessionCount, 1);

    await tester.pumpWidget(const SizedBox.shrink());
    expect(host.sessionCount, 0);
  });
}
