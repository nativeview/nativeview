import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_webview_dart/nativeview_webview_dart.dart';
import 'package:test/test.dart';

void main() {
  group('NvWebviewUrlPolicy.validateUrl', () {
    test('accepts valid https, http, and about:blank URLs preserving case after leading spaces', () {
      expect(NvWebviewUrlPolicy.validateUrl('https://example.com/path?a=1#h'), 'https://example.com/path?a=1#h');
      expect(NvWebviewUrlPolicy.validateUrl('   HTTPS://Example.COM/Path'), 'HTTPS://Example.COM/Path');
      expect(NvWebviewUrlPolicy.validateUrl('http://localhost:8080/test'), 'http://localhost:8080/test');
      expect(NvWebviewUrlPolicy.validateUrl('HTTP://127.0.0.1/'), 'HTTP://127.0.0.1/');
      expect(NvWebviewUrlPolicy.validateUrl('about:blank'), 'about:blank');
      expect(NvWebviewUrlPolicy.validateUrl('  ABOUT:BLANK'), 'ABOUT:BLANK');
      expect(NvWebviewUrlPolicy.isSafeUrl('https://example.com'), isTrue);
    });

    test('rejects blocked schemes, empty authorities, controls, and protocol-relative URLs', () {
      const blocked = <String>[
        '',
        '   ',
        'javascript:alert(1)',
        'JAVASCRIPT:alert(1)',
        '  javascript:void(0)',
        'data:text/html,<h1>x</h1>',
        'DATA:text/plain;base64,QQ==',
        'file:///etc/passwd',
        'FILE:///tmp/a.html',
        'vbscript:msgbox(1)',
        'blob:https://example.com/123',
        'ftp://example.com/file',
        '//evil.example/path',
        'https://',
        'https:///no-authority',
        'https://?query-only',
        'https://#frag-only',
        'https://bad host/path',
        'http://',
        'http:///no-host',
        'http://a b/c',
        'ht tps://example.com',
        '\thttps://example.com',
        '\nhttps://example.com',
        'https://example.com/a\r\n',
        'https://example.com/a\x01b',
        'https://example.com/a\x7fb',
        'https://example.com/a\x00b',
        'about:blank?extra=1',
        'about:blank ',
      ];
      for (final raw in blocked) {
        expect(NvWebviewUrlPolicy.validateUrl(raw), isNull, reason: 'should reject $raw');
        expect(NvWebviewUrlPolicy.isSafeUrl(raw), isFalse, reason: 'should reject $raw');
      }
    });

    test('enforces raw UTF-8 byte-length cap including multibyte characters and leading spaces', () {
      const prefix = 'https://example.com/';
      final exact = '$prefix${'a' * (NvWebviewPolicy.webviewMaxUrlBytes - prefix.length)}';
      expect(NvWebviewUrlPolicy.validateUrl(exact), exact);

      final tooLongAscii = '${exact}b';
      expect(NvWebviewUrlPolicy.validateUrl(tooLongAscii), isNull);

      // Leading spaces count toward the raw UTF-8 cap BEFORE trimming.
      expect(NvWebviewUrlPolicy.validateUrl(' $exact'), isNull);

      // 4-byte UTF-8 emoji pushes raw byte count past 8192 even though UTF-16 length < 8192.
      final emojiCount = (NvWebviewPolicy.webviewMaxUrlBytes - prefix.length) ~/ 4;
      final exactEmoji = '$prefix${'😀' * emojiCount}';
      expect(utf8EncodedLength(exactEmoji), lessThanOrEqualTo(NvWebviewPolicy.webviewMaxUrlBytes));
      expect(NvWebviewUrlPolicy.validateUrl(exactEmoji), exactEmoji);

      final overEmoji = '$prefix${'😀' * (emojiCount + 1)}';
      expect(overEmoji.length, lessThan(NvWebviewPolicy.webviewMaxUrlBytes));
      expect(utf8EncodedLength(overEmoji), greaterThan(NvWebviewPolicy.webviewMaxUrlBytes));
      expect(NvWebviewUrlPolicy.validateUrl(overEmoji), isNull);

      // Lone surrogate is invalid UTF-8 and rejected.
      final loneSurrogate = 'https://example.com/${String.fromCharCode(0xD800)}';
      expect(NvWebviewUrlPolicy.validateUrl(loneSurrogate), isNull);
    });
  });

  group('NvWebviewUrlPolicy message bounds & JS helpers', () {
    test('validateMessageBody enforces NvWebviewPolicy.webviewMaxMessageBytes with INVALID_ARG', () {
      final exact = 'a' * NvWebviewPolicy.webviewMaxMessageBytes;
      expect(NvWebviewUrlPolicy.validateMessageBody(exact), exact);

      expect(
        () => NvWebviewUrlPolicy.validateMessageBody('${exact}b'),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // 4-byte emoji exceeding byte limit while UTF-16 length < limit.
      final overEmoji = '🚀' * ((NvWebviewPolicy.webviewMaxMessageBytes ~/ 4) + 1);
      expect(
        () => NvWebviewUrlPolicy.validateMessageBody(overEmoji),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );

      // Lone surrogate rejected.
      expect(
        () => NvWebviewUrlPolicy.validateMessageBody(String.fromCharCode(0xDC00)),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    });

    test('clampMessageBody respects UTF-8 code-point and surrogate-pair boundaries', () {
      expect(NvWebviewUrlPolicy.clampMessageBody('hello', maxBytes: 0), '');
      expect(NvWebviewUrlPolicy.clampMessageBody('', maxBytes: 10), '');
      // Each 'é' is 2 UTF-8 bytes; 5 bytes fits two 'é' (4 bytes).
      expect(NvWebviewUrlPolicy.clampMessageBody('ééé', maxBytes: 5), 'éé');
      // Each '😀' is 4 UTF-8 bytes (2 UTF-16 code units); 7 bytes fits one '😀' (4 bytes).
      expect(NvWebviewUrlPolicy.clampMessageBody('😀😀', maxBytes: 7), '😀');
      // Mixed ASCII + 3-byte CJK ('中' = 3 bytes): 'a中b' = 1+3+1 = 5 bytes; max 3 keeps 'a'.
      expect(NvWebviewUrlPolicy.clampMessageBody('a中b', maxBytes: 3), 'a');
      expect(NvWebviewUrlPolicy.clampMessageBody('a中b', maxBytes: 4), 'a中');
    });

    test('jsonStringLiteral and decodeJsEvalResult handle escapes cleanly', () {
      const sample = 'hi "world" \\\n\r\t\b\f\u2028\u2029\x01';
      final encoded = NvWebviewUrlPolicy.jsonStringLiteral(sample);
      expect(encoded.startsWith('"') && encoded.endsWith('"'), isTrue);
      expect(encoded.contains(r'\u2028'), isTrue);
      expect(encoded.contains(r'\u0001'), isTrue);
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(encoded), sample);
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(null), 'undefined');
      expect(NvWebviewUrlPolicy.decodeJsEvalResult('42'), '42');
      expect(NvWebviewUrlPolicy.decodeJsEvalResult('true'), 'true');
    });
  });
}
