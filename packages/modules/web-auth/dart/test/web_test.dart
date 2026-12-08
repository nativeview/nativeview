import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_web_auth_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe validation accepts https + loopback http and rejects unsafe schemes', () {
    validateWebAuthUrl('https://idp.example.com/authorize');
    validateWebAuthUrl('http://127.0.0.1:8080/callback');
    validateWebAuthUrl('http://[::1]:8080/callback');
    validateWebAuthUrl('http://localhost:3000/oauth');
    validateWebAuthCallbackScheme('nvauth');
    validateWebAuthCallbackScheme('http');

    for (final badUrl in <String>[
      '',
      'javascript:alert(1)',
      'file:///etc/passwd',
      'http://example.com/oauth',
      'http://localhost.evil.com/oauth',
      'http://user@127.0.0.1/oauth',
    ]) {
      expect(
        () => validateWebAuthUrl(badUrl),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    }

    for (final badScheme in <String>['', '1bad', 'javascript', 'file', 'data', 'about', 'vbscript']) {
      expect(
        () => validateWebAuthCallbackScheme(badScheme),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    }
  });
}
