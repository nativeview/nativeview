import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show DirectException, ModStatus;
import 'package:nativeview_share_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('in-memory attachments retain their bytes and reject unsafe filenames', () {
    final bytes = Uint8List.fromList([0, 255, 7]);
    SharePayload payload(String name) => SharePayload(
      filePaths: const [],
      attachment: ShareFile(name: name, mimeType: 'application/octet-stream', data: bytes),
    );
    final valid = payload('file.bin');
    validateSharePayload(valid);
    expect(identical(valid.attachment!.data, bytes), isTrue);
    for (final name in ['', '..', 'CON .txt', 'COM0', 'LPT0.txt', 'COM\u00b9.pdf', 'LPT\u00b2 .bin', 'COM\u00b3', 'a/b', 'CON', 'x.']) {
      expect(() => validateSharePayload(payload(name)), throwsA(isA<DirectException>()));
    }
  });

  test('validateSharePayload enforces content, schemes, and bounds', () {
    expect(
      () => validateSharePayload(
        const SharePayload(
          title: null,
          text: null,
          url: null,
          filePaths: <String>[],
          subject: null,
        ),
      ),
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.invalidArg.code),
      ),
    );
    expect(
      () => validateSharePayload(
        const SharePayload(
          title: null,
          text: null,
          url: 'javascript:alert(1)',
          filePaths: <String>[],
          subject: null,
        ),
      ),
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.invalidArg.code),
      ),
    );
    expect(
      () => validateSharePayload(
        const SharePayload(
          title: null,
          text: null,
          url: 'file:///etc/passwd',
          filePaths: <String>[],
          subject: null,
        ),
      ),
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.invalidArg.code),
      ),
    );
    expect(
      () => validateSharePayload(
        const SharePayload(
          title: 'Release',
          text: 'Hello NativeView',
          url: 'https://nativeview.org',
          filePaths: <String>[],
          subject: 'Release Notes',
        ),
      ),
      returnsNormally,
    );
  });

  test('InMemoryShareAdapter records payloads and respects canShare', () async {
    final mem = InMemoryShareAdapter();
    expect(mem.canShareSync(), isTrue);
    const payload = SharePayload(
      title: 'Docs',
      text: null,
      url: 'https://nativeview.org/docs',
      filePaths: <String>[],
      subject: null,
    );
    final res = await mem.shareAsync(payload);
    expect(res.outcome, ShareOutcome.completed);
    expect(res.activityType, 'memory.share');
    expect(mem.sharedPayloads, hasLength(1));

    mem.canShare = false;
    expect(
      () => mem.shareAsync(payload),
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.unsupported.code),
      ),
    );
  });
}
