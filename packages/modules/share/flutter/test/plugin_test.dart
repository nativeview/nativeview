import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_host/nativeview_host.dart'
    show DirectException, ModStatus, NvServiceRegistry;
import 'package:nativeview_share_flutter/nativeview_share_flutter.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  const channel = MethodChannel(nvShareFlutterChannelName);

  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null);
  });

  test('FlutterShareAdapter bridges canShare and share across MethodChannel', () async {
    final calls = <MethodCall>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (MethodCall call) async {
      calls.add(call);
      if (call.method == 'canShare') {
        return true;
      }
      if (call.method == 'share') {
        return <String, Object?>{
          'outcome': ShareOutcome.completed.rawValue,
          'activityType': 'com.apple.UIKit.activity.CopyToPasteboard',
        };
      }
      return null;
    });

    final adapter = FlutterShareAdapter(platformOverride: TargetPlatform.iOS);
    expect(await adapter.primeCache(), isTrue);
    expect(adapter.canShareSync(), isTrue);

    final res = await adapter.shareAsync(
      const SharePayload(
        title: 'Share',
        text: 'Hello',
        url: 'https://nativeview.org',
        filePaths: <String>[],
        subject: null,
      ),
    );
    expect(res.outcome, ShareOutcome.completed);
    expect(res.activityType, 'com.apple.UIKit.activity.CopyToPasteboard');
    expect(calls.where((c) => c.method == 'share'), hasLength(1));
    final bytes = Uint8List.fromList([0, 255, 7]);
    await adapter.shareAsync(SharePayload(
      filePaths: const [],
      attachment: ShareFile(name: 'note.txt', mimeType: 'text/plain', data: bytes),
    ));
    final args = calls.last.arguments as Map<Object?, Object?>;
    expect(args['fileName'], 'note.txt');
    expect(args['mimeType'], 'text/plain');
    expect(args['bytes'], orderedEquals(bytes));
  });

  test('FlutterShareAdapter validates payloads before hitting platform channel', () async {
    final adapter = FlutterShareAdapter(platformOverride: TargetPlatform.android);
    await expectLater(
      adapter.shareAsync(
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
  });

  test('FlutterShareAdapter delegates to fallback on MissingPluginException', () async {
    final fallback = InMemoryShareAdapter(
      canShare: true,
      nextResult: const ShareResult(outcome: ShareOutcome.dismissed, activityType: null),
    );
    final adapter = FlutterShareAdapter(
      fallback: fallback,
      platformOverride: TargetPlatform.macOS,
    );
    expect(await adapter.canShareAsync(), isTrue);
    final res = await adapter.shareAsync(
      const SharePayload(
        title: null,
        text: 'Fallback share',
        url: null,
        filePaths: <String>[],
        subject: null,
      ),
    );
    expect(res.outcome, ShareOutcome.dismissed);
    expect(fallback.sharedPayloads, hasLength(1));
  });

  test('NvShareFlutterPlugin.registerWith wires zero-arg ShareClient()', () {
    NvServiceRegistry.clear();
    addTearDown(NvServiceRegistry.clear);
    NvServiceRegistry.restoreDefaults();
    NvShareFlutterPlugin.registerWith();
    final client = ShareClient();
    expect(client.canShare(), isA<bool>());
  });
}
