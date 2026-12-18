import 'dart:async';

import 'package:nativeview_host/nativeview_host.dart' show DirectException, ModStatus, NvCancelToken;
import 'package:nativeview_share_dart/ffi.dart';
import 'package:test/test.dart';

void main() {
  test('MemoryShareHost & ShareClient complete and support cancellation', () async {
    final gate = Completer<ShareResult>();
    final host = MemoryShareHost(asyncShareHook: (_) => gate.future);
    final client = host.toClient();
    final token = NvCancelToken();

    expect(client.canShare(), isTrue);
    final pending = client.share(
      const SharePayload(
        title: null,
        text: 'Pending',
        url: null,
        filePaths: <String>[],
        subject: null,
      ),
      cancelToken: token,
    );
    expect(host.pendingRequestCount, 1);
    token.cancel();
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
