import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_video_dart/nativeview_video_dart.dart';
import 'package:test/test.dart';

void main() {
  group('NvVideoUriPolicy.validateMediaUri', () {
    test('accepts https, http, file (case-preserving), and web-only blob URIs', () {
      expect(NvVideoUriPolicy.validateMediaUri('https://example.com/v.mp4'), 'https://example.com/v.mp4');
      expect(NvVideoUriPolicy.validateMediaUri('  HTTPS://Example.COM/A.mp4'), 'HTTPS://Example.COM/A.mp4');
      expect(NvVideoUriPolicy.validateMediaUri('http://localhost:8080/a.mp4'), 'http://localhost:8080/a.mp4');
      expect(NvVideoUriPolicy.validateMediaUri('file:///tmp/demo.mp4'), 'file:///tmp/demo.mp4');
      expect(NvVideoUriPolicy.validateMediaUri('FILE:///tmp/Demo.mp4'), 'FILE:///tmp/Demo.mp4');
      expect(NvVideoUriPolicy.normalizeSchemeForPlatform('FILE:///tmp/Demo.mp4'), 'file:///tmp/Demo.mp4');
      expect(NvVideoUriPolicy.normalizeSchemeForPlatform('HTTPS://Example.COM/A.mp4'), 'https://Example.COM/A.mp4');

      expect(
        NvVideoUriPolicy.validateMediaUri('blob:https://example.com/123', policy: NvMediaUriSchemePolicy.web),
        'blob:https://example.com/123',
      );
      expect(
        NvVideoUriPolicy.validateMediaUri('BLOB:https://example.com/123', policy: NvMediaUriSchemePolicy.web),
        'BLOB:https://example.com/123',
      );
      expect(
        () => NvVideoUriPolicy.validateMediaUri('blob:https://example.com/123', policy: NvMediaUriSchemePolicy.native),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
      expect(
        () => NvVideoUriPolicy.validateMediaUri('blob:', policy: NvMediaUriSchemePolicy.web),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
      );
    });

    test('rejects blocked schemes, spaces, controls, and invalid authorities on both policies', () {
      const bad = <String>[
        '',
        '   ',
        'https://',
        'https:///path-no-host.mp4',
        'https://?query-no-host',
        'https://#frag-no-host',
        'https://   ',
        'http://',
        'http:///no-host',
        'file://',
        'file:///tmp/my video.mp4',
        'https://example.com/v.mp4 ',
        'javascript:alert(1)',
        'JAVASCRIPT:alert(1)',
        'data:video/mp4;base64,AAAA',
        'about:blank',
        '//evil.example/v.mp4',
        'ht tps://example.com/v.mp4',
        '\thttps://example.com/v.mp4',
        '\nhttps://example.com/v.mp4',
        'https://example.com/v.mp4\r\n',
        'https://example.com/v.mp4\x01',
        'https://example.com/v.mp4\x7f',
        'https://a\x00b.mp4',
      ];
      for (final uri in bad) {
        expect(NvVideoUriPolicy.isSafeMediaUri(uri, policy: NvMediaUriSchemePolicy.native), isFalse, reason: uri);
        expect(NvVideoUriPolicy.isSafeMediaUri(uri, policy: NvMediaUriSchemePolicy.web), isFalse, reason: uri);
      }
    });

    test('enforces raw UTF-8 byte-length cap including multibyte characters and leading spaces', () {
      const prefix = 'https://example.com/';
      final exact = '$prefix${'a' * (NvVideoPolicy.videoMaxUriBytes - prefix.length)}';
      expect(NvVideoUriPolicy.validateMediaUri(exact), exact);
      expect(NvVideoUriPolicy.isSafeMediaUri('${exact}b'), isFalse);
      expect(NvVideoUriPolicy.isSafeMediaUri(' $exact'), isFalse);

      final emojiCount = (NvVideoPolicy.videoMaxUriBytes - prefix.length) ~/ 4;
      final exactEmoji = '$prefix${'🎬' * emojiCount}';
      expect(NvVideoUriPolicy.validateMediaUri(exactEmoji), exactEmoji);

      final overEmoji = '$prefix${'🎬' * (emojiCount + 1)}';
      expect(overEmoji.length, lessThan(NvVideoPolicy.videoMaxUriBytes));
      expect(NvVideoUriPolicy.isSafeMediaUri(overEmoji), isFalse);

      // Lone surrogate rejected.
      expect(NvVideoUriPolicy.isSafeMediaUri('https://example.com/${String.fromCharCode(0xD800)}'), isFalse);
    });
  });

  group('NvVideoUriPolicy volume & playbackRate bounds', () {
    test('validateVolume clamps finite values and rejects non-finite values', () {
      expect(NvVideoUriPolicy.validateVolume(0.5), 0.5);
      expect(NvVideoUriPolicy.validateVolume(-1.0), 0.0);
      expect(NvVideoUriPolicy.validateVolume(2.5), 1.0);
      for (final bad in <double>[double.nan, double.infinity, double.negativeInfinity]) {
        expect(
          () => NvVideoUriPolicy.validateVolume(bad),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
        );
      }
    });

    test('validatePlaybackRate clamps positive finite values and rejects <= 0 or non-finite', () {
      expect(NvVideoUriPolicy.validatePlaybackRate(1.0), 1.0);
      expect(NvVideoUriPolicy.validatePlaybackRate(0.01), NvVideoUriPolicy.minPlaybackRate);
      expect(NvVideoUriPolicy.validatePlaybackRate(32.0), NvVideoUriPolicy.maxPlaybackRate);
      expect(NvVideoUriPolicy.minPlaybackRate, closeTo(0.0625, 1e-6));
      expect(NvVideoUriPolicy.maxPlaybackRate, closeTo(16.0, 1e-6));
      for (final bad in <double>[0.0, -1.0, double.nan, double.infinity, double.negativeInfinity]) {
        expect(
          () => NvVideoUriPolicy.validatePlaybackRate(bad),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
        );
      }
    });
  });
}
