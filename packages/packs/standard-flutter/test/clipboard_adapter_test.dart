import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/src/adapters/clipboard_adapter.dart';
import 'package:nativeview_host/nativeview_host.dart';

void main() {
  testWidgets('FlutterClipboardAdapter async read/write, error mapping, NUL rejection, and epoch guard',
      (tester) async {
    String? osText = 'initial-os';

    void installDefaultHandler() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          switch (call.method) {
            case 'Clipboard.getData':
              return osText == null ? null : <String, Object?>{'text': osText};
            case 'Clipboard.setData':
              osText = (call.arguments as Map<Object?, Object?>)['text'] as String?;
              return null;
            default:
              return null;
          }
        },
      );
    }

    installDefaultHandler();
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null);
    });

    final clip = FlutterClipboardAdapter();
    expect(
      clip.readTextSync,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      clip.hasTextSync,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(await clip.readTextAsync(), 'initial-os');
    expect(clip.hasTextSync(), isTrue);
    expect(clip.readTextSync(), 'initial-os');

    // writeTextAsync awaits setData, updates mirror, and rejects embedded NUL.
    await clip.writeTextAsync('async-written-🚀');
    expect(osText, 'async-written-🚀');
    expect(clip.readTextSync(), 'async-written-🚀');
    await expectLater(
      clip.writeTextAsync('bad\u0000nul'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    // PlatformException -> IoError.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (_) async => throw PlatformException(code: 'DENIED', message: 'os denied'),
    );
    await expectLater(
      clip.writeTextAsync('blocked'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.ioError.code)),
    );

    // Stale async write must not overwrite a newer sync mutation.
    final slowWrite = Completer<void>();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          final txt = (call.arguments as Map<Object?, Object?>)['text'] as String?;
          if (txt == 'slow-old') {
            await slowWrite.future;
          }
          osText = txt;
        }
        return null;
      },
    );
    final pendingOld = clip.writeTextAsync('slow-old');
    clip.writeTextSync('fast-new');
    slowWrite.complete();
    await pendingOld;
    await clip.flushPending();
    expect(clip.readTextSync(), 'fast-new');

    installDefaultHandler();
    clip.clearSync();
    await clip.flushPending();
    expect(clip.hasTextSync(), isFalse);
    expect(await clip.readTextAsync(), isNull);
  });
}
