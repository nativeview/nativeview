import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_web_auth_dart/web.dart';

Future<void> main() async {
  InMemoryWebAuthAdapter(
    immediateCallbackUrl: 'myapp://callback?code=demo-code&state=s1',
  ).registerDefault();
  try {
    // #region quickstart
    final auth = WebAuthClient();
    final available = auth.canAuthenticate();
    final result = await auth.authenticate(const WebAuthRequest(
      url: 'https://idp.example.com/authorize?state=s1',
      callbackScheme: 'myapp',
      ephemeralSession: true,
    ));
    // #endregion quickstart

    if (!available || result.outcome != WebAuthOutcome.completed) {
      throw StateError('expected completed web-auth result');
    }
    if (result.callbackUrl != 'myapp://callback?code=demo-code&state=s1') {
      throw StateError('unexpected callbackUrl: ${result.callbackUrl}');
    }
    print('Dart WebAuthClient example passed: ${result.callbackUrl}');
  } finally {
    NvServiceRegistry.clear();
  }
}
