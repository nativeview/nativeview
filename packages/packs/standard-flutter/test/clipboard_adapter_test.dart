import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_standard_flutter/src/adapters/clipboard.dart';
import 'package:nativeview_host/nativeview_host.dart';

Uint8List _samplePng() => Uint8List.fromList(<int>[
      ...NvClipboardPolicy.clipboardPngSignature,
      0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
      0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ]);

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

    // Without dev.nativeview.clipboard registered, ImagePng and FileList fail honestly with Unsupported.
    await expectLater(
      clip.readImagePngAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      clip.writeImagePngAsync(_samplePng()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      clip.readFilesAsync(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    await expectLater(
      clip.writeFilesAsync(<String>['/tmp/a.txt']),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
  });

  testWidgets('FlutterClipboardAdapter drives dev.nativeview.clipboard for rich HTML/RTF, PNG, files, and clear',
      (tester) async {
    const pluginChannel = MethodChannel(nvClipboardFlutterChannelName);
    String? plain;
    String? html;
    String? rtf;
    Uint8List? png;
    List<String>? files;
    var platformChannelCalls = 0;

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (_) async {
      platformChannelCalls++;
      return null;
    });
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      final args = (call.arguments as Map<Object?, Object?>?) ?? const <Object?, Object?>{};
      switch (call.method) {
        case 'readText':
          return plain;
        case 'writeText':
          plain = args['text'] as String?;
          html = null;
          rtf = null;
          png = null;
          files = null;
          return null;
        case 'hasText':
          return plain != null && plain!.isNotEmpty;
        case 'clear':
          plain = null;
          html = null;
          rtf = null;
          png = null;
          files = null;
          return null;
        case 'readRich':
          if (plain == null && html == null && rtf == null) return null;
          return <String, Object?>{'plainText': plain, 'html': html, 'rtf': rtf};
        case 'writeRich':
          plain = args['plainText'] as String?;
          html = args['html'] as String?;
          rtf = args['rtf'] as String?;
          png = null;
          files = null;
          return null;
        case 'readImagePng':
          return png;
        case 'writeImagePng':
          plain = null;
          html = null;
          rtf = null;
          files = null;
          png = args['png'] as Uint8List?;
          return null;
        case 'readFiles':
          return files;
        case 'writeFiles':
          plain = null;
          html = null;
          rtf = null;
          png = null;
          files = (args['paths'] as List<Object?>).cast<String>();
          return null;
        case 'hasFormat':
          return switch (args['format']) {
            'plainText' => plain != null && plain!.isNotEmpty,
            'html' => html != null && html!.isNotEmpty,
            'rtf' => rtf != null && rtf!.isNotEmpty,
            'imagePng' => png != null,
            'fileList' => files != null && files!.isNotEmpty,
            _ => throw PlatformException(code: 'NV_${ModStatus.invalidArg.code}', message: 'unknown format'),
          };
        default:
          throw MissingPluginException();
      }
    });
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, null);
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null);
    });

    final clip = FlutterClipboardAdapter();

    // Rich HTML + RTF + plain text round-trip.
    const richPayload = RichClipboardPayload(
      plainText: 'Hello',
      html: '<b>Hello</b>',
      rtf: r'{\rtf1 \b Hello}',
    );
    await clip.writeRichAsync(richPayload);
    expect(clip.hasFormatSync(ClipboardFormat.plainText), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.html), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.rtf), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isFalse);
    expect(await clip.hasFormatAsync(ClipboardFormat.html), isTrue);
    expect(await clip.hasFormatAsync(ClipboardFormat.rtf), isTrue);
    final readRich = await clip.readRichAsync();
    expect(readRich?.plainText, 'Hello');
    expect(readRich?.html, '<b>Hello</b>');
    expect(readRich?.rtf, r'{\rtf1 \b Hello}');
    expect(clip.readRichSync()?.html, '<b>Hello</b>');

    // PNG image round-trip + sync mirror + format flags.
    final sample = _samplePng();
    await clip.writeImagePngAsync(sample);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.plainText), isFalse);
    expect(await clip.hasFormatAsync(ClipboardFormat.imagePng), isTrue);
    expect(clip.readImagePngSync(), sample);
    expect(await clip.readImagePngAsync(), sample);

    // FileList round-trip + sync mirror + format flags.
    await clip.writeFilesAsync(<String>['/tmp/a.png', '/tmp/b.pdf']);
    expect(clip.hasFormatSync(ClipboardFormat.fileList), isTrue);
    expect(clip.hasFormatSync(ClipboardFormat.imagePng), isFalse);
    expect(await clip.hasFormatAsync(ClipboardFormat.fileList), isTrue);
    expect(clip.readFilesSync(), <String>['/tmp/a.png', '/tmp/b.pdf']);
    expect(await clip.readFilesAsync(), <String>['/tmp/a.png', '/tmp/b.pdf']);

    // Clear resets all formats natively.
    await clip.clearAsync();
    expect(clip.hasFormatSync(ClipboardFormat.fileList), isFalse);
    expect(await clip.readFilesAsync(), isNull);
    expect(await clip.readImagePngAsync(), isNull);
    expect(await clip.readRichAsync(), isNull);
    expect(platformChannelCalls, 0);

    // Operational NV_-2 (e.g. Android writeImagePng without FileProvider) propagates honestly and
    // does NOT silently fall back to SystemChannels.platform.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(pluginChannel, (call) async {
      throw PlatformException(code: 'NV_${ModStatus.unsupported.code}', message: 'no FileProvider');
    });
    await expectLater(
      clip.writeTextAsync('native-unsupported'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(platformChannelCalls, 0);
  });
}
