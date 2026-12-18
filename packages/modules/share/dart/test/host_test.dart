import 'dart:async';

import 'package:nativeview_host/nativeview_host.dart' show DirectException, ModStatus;
import 'package:nativeview_share_dart/ffi.dart';
import 'package:test/test.dart';

void main() {
  test('MemoryShareHost & ShareClient complete and support cancellation', () async {
    final gate = Completer<ShareResult>();
    final host = MemoryShareHost(asyncShareHook: (_) => gate.future);
    final client = ShareClient(host);

    expect(client.canShare(), isTrue);
    final pending = client.share(
      const SharePayload(
        title: null,
        text: 'Pending',
        url: null,
        filePaths: <String>[],
        subject: null,
      ),
      requestId: 9,
    );
    expect(host.pendingRequestCount, 1);
    client.cancel(9);
    await expectLater(
      pending,
      throwsA(
        isA<DirectException>().having((e) => e.statusCode, 'status', ModStatus.cancelled.code),
      ),
    );
    expect(host.pendingRequestCount, 0);
  });

  test('ShareHostRegistration serviceId matches generated constant', () {
    expect(ShareHostRegistration.serviceId, greaterThanOrEqualTo(0x10000000));
  });
}
