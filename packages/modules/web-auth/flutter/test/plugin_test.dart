import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_web_auth_flutter/nativeview_web_auth_flutter.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const channel = MethodChannel(nvWebAuthFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null);
  });

  test('FlutterWebAuthAdapter bridges canAuthenticate, authenticate, and cancelSession', () async {
    var cancelCalls = 0;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      switch (call.method) {
        case 'canAuthenticate':
          return true;
        case 'authenticate':
          final args = call.arguments as Map<Object?, Object?>;
          expect(args['url'], 'https://idp.example.com/authorize');
          expect(args['callbackScheme'], 'nvauth');
          expect(args['ephemeralSession'], true);
          return <String, Object?>{
            'outcome': WebAuthOutcome.completed.rawValue,
            'callbackUrl': 'nvauth://callback?code=flutter123',
          };
        case 'cancelSession':
          cancelCalls += 1;
          return null;
      }
      return null;
    });

    final adapter = FlutterWebAuthAdapter(platformOverride: TargetPlatform.iOS);
    expect(await adapter.primeCache(), isTrue);
    expect(adapter.canAuthenticateSync(), isTrue);

    final result = await adapter.authenticateAsync(
      WebAuthRequest(
        url: 'https://idp.example.com/authorize',
        callbackScheme: 'nvauth',
        ephemeralSession: true,
      ),
    );
    expect(result.outcome, WebAuthOutcome.completed);
    expect(result.callbackUrl, 'nvauth://callback?code=flutter123');

    await adapter.cancelSessionAsync();
    expect(cancelCalls, 1);

    await expectLater(
      adapter.authenticateAsync(
        WebAuthRequest(
          url: 'javascript:alert(1)',
          callbackScheme: 'nvauth',
          ephemeralSession: false,
        ),
      ),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
  });

  test('FlutterWebAuthAdapter falls back cleanly when platform plugin is absent', () async {
    final fallback = InMemoryWebAuthAdapter(canAuthenticate: true);
    final adapter = FlutterWebAuthAdapter(
      fallback: fallback,
      platformOverride: TargetPlatform.linux,
    );
    expect(await adapter.canAuthenticateAsync(), isTrue);
    final res = await adapter.authenticateAsync(
      WebAuthRequest(
        url: 'https://idp.example.com/auth',
        callbackScheme: 'nvauth',
        ephemeralSession: false,
      ),
    );
    expect(res.outcome, WebAuthOutcome.completed);
    expect(res.callbackUrl, startsWith('nvauth://'));
  });

  test('NvWebAuthFlutterPlugin.registerWith wires zero-arg WebAuthClient()', () {
    NvServiceRegistry.clear();
    addTearDown(NvServiceRegistry.clear);
    NvServiceRegistry.restoreDefaults();
    NvWebAuthFlutterPlugin.registerWith();
    final client = WebAuthClient();
    expect(client.canAuthenticate(), isA<bool>());
  });
}
