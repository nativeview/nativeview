import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_web_auth_dart/ffi.dart';
import 'package:test/test.dart';

void main() {
  test('DartWebAuthHost enforces single active session, validation, and cancel', () async {
    final mem = InMemoryWebAuthAdapter(deferred: true);
    final host = DartWebAuthHost(adapter: mem);
    final client = WebAuthClient(host);

    expect(WebAuthHostRegistration.serviceId, greaterThanOrEqualTo(0x10000000));
    expect(client.canAuthenticate(), isTrue);

    final req = WebAuthRequest(
      url: 'https://idp.example.com/authorize?state=1',
      callbackScheme: 'nvauth',
      ephemeralSession: true,
    );
    final first = client.authenticate(req, requestId: 10);
    expect(host.hasActiveSession, isTrue);

    await expectLater(
      client.authenticate(req, requestId: 11),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    expect(
      () => mem.completePending('javascript:alert(1)'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(host.hasActiveSession, isTrue);

    mem.completePending('nvauth://callback?code=abc&state=1');
    final res = await first;
    expect(res.outcome, WebAuthOutcome.completed);
    expect(res.callbackUrl, 'nvauth://callback?code=abc&state=1');

    final second = client.authenticate(req, requestId: 12);
    client.cancelSession();
    final cancelled = await second;
    expect(cancelled.outcome, WebAuthOutcome.cancelled);
    expect(cancelled.callbackUrl, isNull);
  });
}
