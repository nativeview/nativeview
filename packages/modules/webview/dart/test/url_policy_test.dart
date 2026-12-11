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

    test('clampMessageBody respects UTF-8 code-point and surrogate-pair boundaries and sanitizes lone surrogates', () {
      expect(NvWebviewUrlPolicy.clampMessageBody('hello', maxBytes: 0), '');
      expect(NvWebviewUrlPolicy.clampMessageBody('', maxBytes: 10), '');
      // Each 'é' is 2 UTF-8 bytes; 5 bytes fits two 'é' (4 bytes).
      expect(NvWebviewUrlPolicy.clampMessageBody('ééé', maxBytes: 5), 'éé');
      // Each '😀' is 4 UTF-8 bytes (2 UTF-16 code units); 7 bytes fits one '😀' (4 bytes).
      expect(NvWebviewUrlPolicy.clampMessageBody('😀😀', maxBytes: 7), '😀');
      // Mixed ASCII + 3-byte CJK ('中' = 3 bytes): 'a中b' = 1+3+1 = 5 bytes; max 3 keeps 'a'.
      expect(NvWebviewUrlPolicy.clampMessageBody('a中b', maxBytes: 3), 'a');
      expect(NvWebviewUrlPolicy.clampMessageBody('a中b', maxBytes: 4), 'a中');

      // Lone high and low surrogates are replaced with U+FFFD (3 UTF-8 bytes) so output is valid UTF-8.
      final loneHigh = 'a${String.fromCharCode(0xD800)}b';
      final clampedHigh = NvWebviewUrlPolicy.clampMessageBody(loneHigh, maxBytes: 10);
      expect(clampedHigh, 'a\uFFFDb');
      expect(utf8EncodedLength(clampedHigh), 5);

      final loneLow = 'x${String.fromCharCode(0xDC00)}y';
      final clampedLow = NvWebviewUrlPolicy.clampMessageBody(loneLow, maxBytes: 10);
      expect(clampedLow, 'x\uFFFDy');
      expect(utf8EncodedLength(clampedLow), 5);

      // Lone surrogate requiring 3 UTF-8 bytes is omitted if maxBytes < 3.
      expect(NvWebviewUrlPolicy.clampMessageBody(String.fromCharCode(0xD800), maxBytes: 2), '');
      expect(NvWebviewUrlPolicy.clampMessageBody(String.fromCharCode(0xD800), maxBytes: 3), '\uFFFD');

      // Lone high surrogate immediately preceding a valid surrogate pair preserves the pair.
      final mixed = '${String.fromCharCode(0xD800)}😀';
      final clampedMixed = NvWebviewUrlPolicy.clampMessageBody(mixed, maxBytes: 7);
      expect(clampedMixed, '\uFFFD😀');
      expect(utf8EncodedLength(clampedMixed), 7);
    });

    test('jsonStringLiteral and decodeJsEvalResult handle escapes, strict 4-hex \\uXXXX, and surrogates cleanly', () {
      const sample = 'hi "world" \\\n\r\t\b\f\u2028\u2029\x01';
      final encoded = NvWebviewUrlPolicy.jsonStringLiteral(sample);
      expect(encoded.startsWith('"') && encoded.endsWith('"'), isTrue);
      expect(encoded.contains(r'\u2028'), isTrue);
      expect(encoded.contains(r'\u0001'), isTrue);
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(encoded), sample);
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(null), 'undefined');
      expect(NvWebviewUrlPolicy.decodeJsEvalResult('42'), '42');
      expect(NvWebviewUrlPolicy.decodeJsEvalResult('true'), 'true');

      // Non-hex signs/spaces in \uXXXX never throw RangeError and are preserved literally.
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(r'"\u-001"'), r'\u-001');
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(r'"\u+001"'), r'\u+001');
      expect(NvWebviewUrlPolicy.decodeJsEvalResult(r'"\u 001"'), r'\u 001');

      // Valid escaped surrogate pair decodes to emoji; unpaired surrogate escapes sanitize to U+FFFD.
      final emoji = NvWebviewUrlPolicy.decodeJsEvalResult(r'"\uD83D\uDE00"');
      expect(emoji, '😀');
      expect(utf8EncodedLength(emoji), 4);

      final unpairedHigh = NvWebviewUrlPolicy.decodeJsEvalResult(r'"a\uD800b"');
      expect(unpairedHigh, 'a\uFFFDb');
      expect(utf8EncodedLength(unpairedHigh), 5);

      final unpairedLow = NvWebviewUrlPolicy.decodeJsEvalResult(r'"\uDC00"');
      expect(unpairedLow, '\uFFFD');
      expect(utf8EncodedLength(unpairedLow), 3);
    });
  });

  group('NvWebviewUrlPolicy.validateDataPartition', () {
    test('enforces 1..=128 ASCII [A-Za-z0-9._-] with no dot-traversal', () {
      expect(NvWebviewUrlPolicy.maxDataPartitionBytes, 128);
      expect(NvWebviewUrlPolicy.validateDataPartition('tenant_a-1.0'), 'tenant_a-1.0');
      final exact = 'a' * NvWebviewUrlPolicy.maxDataPartitionBytes;
      expect(NvWebviewUrlPolicy.validateDataPartition(exact), exact);
      expect(NvWebviewUrlPolicy.isValidDataPartition('${exact}b'), isFalse);

      for (final bad in <String>['', '.', '..', 'a..b', 'a/b', r'a\b', 'a b', 'a:b', 'é']) {
        expect(NvWebviewUrlPolicy.validateDataPartition(bad), isNull, reason: 'should reject $bad');
        expect(NvWebviewUrlPolicy.isValidDataPartition(bad), isFalse, reason: 'should reject $bad');
      }
    });
  });
}
