// Flutter SDK adapter integration tests: real `SystemChannels.platform` (`Clipboard.getData`/
// `setData`, `HapticFeedback.vibrate`) and `MethodChannel('io.github.nativeview.filesystem')` under
// `TestWidgetsFlutterBinding`.
import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

void main() {
  testWidgets('FlutterClipboardAdapter & FlutterHapticsAdapter drive SystemChannels.platform', (tester) async {
    final platformCalls = <MethodCall>[];
    String? osClipboardText = 'seeded-from-os';

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        platformCalls.add(call);
        switch (call.method) {
          case 'Clipboard.getData':
            return osClipboardText == null ? null : <String, Object?>{'text': osClipboardText};
          case 'Clipboard.setData':
            final args = call.arguments as Map<Object?, Object?>;
            osClipboardText = args['text'] as String?;
            return null;
          case 'HapticFeedback.vibrate':
            return null;
          default:
            return null;
        }
      },
    );
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null);
    });

    final clip = FlutterClipboardAdapter();
    // Before priming/writing, sync reads honestly refuse to fake OS clipboard data.
    expect(
      clip.readTextSync,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      clip.hasTextSync,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );

    // Async read fetches live platform clipboard and primes the sync cache.
    expect(await clip.readTextAsync(), 'seeded-from-os');
    expect(clip.hasTextSync(), isTrue);
    expect(clip.readTextSync(), 'seeded-from-os');

    // Sync write dispatches Clipboard.setData over SystemChannels.platform.
    clip.writeTextSync('flutter-updated');
    await clip.flushPending();
    expect(osClipboardText, 'flutter-updated');
    expect(await clip.readTextAsync(), 'flutter-updated');

    // Async write awaits Clipboard.setData, rejects embedded NUL, and surfaces platform errors.
    await clip.writeTextAsync('flutter-async-write');
    expect(osClipboardText, 'flutter-async-write');
    expect(clip.readTextSync(), 'flutter-async-write');
    await expectLater(
      clip.writeTextAsync('bad\u0000nul'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async => throw PlatformException(code: 'IO_ERR', message: 'denied'),
    );
    await expectLater(
      clip.writeTextAsync('fail-io'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.ioError.code)),
    );
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        platformCalls.add(call);
        if (call.method == 'Clipboard.getData') {
          return osClipboardText == null ? null : <String, Object?>{'text': osClipboardText};
        }
        if (call.method == 'Clipboard.setData') {
          osClipboardText = (call.arguments as Map<Object?, Object?>)['text'] as String?;
        }
        return null;
      },
    );

    // Clear resets cache and dispatches empty Clipboard.setData.
    clip.clearSync();
    await clip.flushPending();
    expect(clip.hasTextSync(), isFalse);
    expect(await clip.readTextAsync(), isNull);

    // Stale readTextAsync() racing against a newer writeTextSync() / clearSync() must NOT clobber the newer value.
    final staleReadGate = Completer<Map<String, Object?>?>();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        platformCalls.add(call);
        if (call.method == 'Clipboard.getData') {
          return staleReadGate.future;
        }
        if (call.method == 'Clipboard.setData') {
          osClipboardText = (call.arguments as Map<Object?, Object?>)['text'] as String?;
        }
        return null;
      },
    );
    final staleReadFuture = clip.readTextAsync();
    clip.writeTextSync('newer-write-wins');
    staleReadGate.complete(<String, Object?>{'text': 'stale-old-clipboard'});
    expect(await staleReadFuture, 'newer-write-wins');
    expect(clip.readTextSync(), 'newer-write-wins');
    await clip.flushPending();
    expect(osClipboardText, 'newer-write-wins');

    // Haptics maps every ImpactStyle, NotificationHaptic, and selection() onto HapticFeedback.
    final haptics = FlutterHapticsAdapter();
    for (final style in ImpactStyle.values) {
      haptics.impact(style);
    }
    for (final kind in NotificationHaptic.values) {
      haptics.notification(kind);
    }
    haptics.selection();
    for (final kind in InteractionHaptic.values) {
      haptics.interaction(kind);
    }
    haptics.prepare(HapticStyle.toggleOn);
    await haptics.flushPending();

    final hapticArgs = platformCalls
        .where((c) => c.method == 'HapticFeedback.vibrate')
        .map((c) => c.arguments)
        .toList();
    expect(hapticArgs, <Object?>[
      'HapticFeedbackType.lightImpact',
      'HapticFeedbackType.mediumImpact',
      'HapticFeedbackType.heavyImpact',
      'HapticFeedbackType.lightImpact',
      'HapticFeedbackType.heavyImpact',
      'HapticFeedbackType.lightImpact',
      'HapticFeedbackType.mediumImpact',
      null, // HapticFeedback.vibrate()
      'HapticFeedbackType.selectionClick',
      'HapticFeedbackType.lightImpact',
      'HapticFeedbackType.selectionClick',
      'HapticFeedbackType.heavyImpact',
    ]);
  });

  testWidgets('MethodChannelFilePickerDelegate handles Unsupported, Cancelled, Success, and Cancel', (tester) async {
    const channel = MethodChannel('io.github.nativeview.filesystem');
    final delegate = MethodChannelFilePickerDelegate(channel: channel);
    final host = DartFilesystemHost(pickerDelegate: delegate);
    const pickOpts = FilePickerOptions(
      title: 'Pick Docs',
      initialDir: '/tmp',
      filters: <FileFilter>[FileFilter(name: 'Text', extensions: <String>['txt'])],
      allowMultiple: true,
      pickDirectories: false,
    );
    const saveOpts = SaveFileOptions(
      title: 'Save Doc',
      defaultName: 'report.txt',
      initialDir: null,
      filters: <FileFilter>[],
    );

    // 1. Unbound native MethodChannel -> MissingPluginException -> ModStatus.unsupported.
    await tester.runAsync(() async {
      await expectLater(
        host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 1),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
      await expectLater(
        host.saveFile(nvSurfaceToken(), saveOpts, requestId: 2),
        throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
      );
    });

    // 2. Mock channel: user cancel (null & PlatformException('CANCELLED')), success, and cancel(reqId).
    var mode = 'cancel_null';
    final cancelledIds = <int>[];
    final slowGate = Completer<List<String>?>();

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'cancel') {
        cancelledIds.add((call.arguments as Map<Object?, Object?>)['requestId']! as int);
        return null;
      }
      if (call.method == 'pickFiles') {
        return switch (mode) {
          'cancel_null' => null,
          'cancel_exc' => throw PlatformException(code: 'CANCELLED', message: 'dismissed'),
          'denied' => throw PlatformException(code: 'PERMISSION_DENIED', message: 'denied'),
          'slow' => await slowGate.future,
          _ => <String>['/docs/a.txt', '/docs/b.txt'],
        };
      }
      if (call.method == 'saveFile') {
        return mode == 'ok' ? '/docs/report.txt' : null;
      }
      return null;
    });
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    // User dismissal (null or PlatformException('CANCELLED')) -> Ok(vec![]) / Ok(None) per filesystem.nv.rs.
    expect(await host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 3), isEmpty);
    expect(await host.saveFile(nvSurfaceToken(), saveOpts, requestId: 30), isNull);
    mode = 'cancel_exc';
    expect(await host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 4), isEmpty);
    mode = 'denied';
    await expectLater(
      host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 5),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );
    mode = 'ok';
    expect(await host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 6), ['/docs/a.txt', '/docs/b.txt']);
    expect(await host.saveFile(nvSurfaceToken(), saveOpts, requestId: 7), '/docs/report.txt');

    // Explicit cancel forwards requestId to MethodChannel and resolves pending future as Cancelled.
    mode = 'slow';
    final pending = host.pickFiles(nvSurfaceToken(), pickOpts, requestId: 88);
    await tester.pump();
    host.cancel(88);
    await delegate.flushPending();
    expect(cancelledIds, [88]);
    await expectLater(
      pending,
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.cancelled.code)),
    );
    slowGate.complete(const <String>['/late.txt']);
  });
}
