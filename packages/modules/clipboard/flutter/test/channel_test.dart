import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';
import 'package:nativeview_host/nativeview_host.dart';

Uint8List _samplePng() => Uint8List.fromList(<int>[
      ...NvClipboardPolicy.clipboardPngSignature,
      0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
      0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ]);

void main() {
  testWidgets('FlutterRichClipboardChannel throws ClipboardPluginUnavailableException when unbound', (tester) async {
    const channel = FlutterRichClipboardChannel();
    await expectLater(
      channel.readText(),
      throwsA(
        isA<ClipboardPluginUnavailableException>()
            .having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code),
      ),
    );
    await expectLater(
      channel.readImagePng(),
      throwsA(isA<ClipboardPluginUnavailableException>()),
    );
    await expectLater(
      channel.readFiles(),
      throwsA(isA<ClipboardPluginUnavailableException>()),
    );
  });

  testWidgets('FlutterRichClipboardChannel validates payloads and round-trips all methods', (tester) async {
    const methodChannel = MethodChannel(nvClipboardFlutterChannelName);
    const clip = FlutterRichClipboardChannel(channel: methodChannel);

    String? plain;
    String? html;
    String? rtf;
    Uint8List? png;
    List<String>? files;
    final calls = <MethodCall>[];

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(methodChannel, (call) async {
      calls.add(call);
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
            _ => throw PlatformException(code: 'NV_${ModStatus.invalidArg.code}', message: 'bad format'),
          };
        default:
          throw MissingPluginException();
      }
    });
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(methodChannel, null);
    });

    // Plain text + NUL validation before channel invocation.
    await clip.writeText('hello 🚀');
    expect(await clip.hasText(), isTrue);
    expect(await clip.readText(), 'hello 🚀');
    final beforeBad = calls.length;
    await expectLater(
      clip.writeText('bad\u0000nul'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(calls.length, beforeBad);

    // Rich payload.
    await clip.writeRich(
      const RichClipboardPayload(
        plainText: 'Bold',
        html: '<b>Bold</b>',
        rtf: r'{\rtf1 \b Bold}',
      ),
    );
    final rich = await clip.readRich();
    expect(rich?.plainText, 'Bold');
    expect(rich?.html, '<b>Bold</b>');
    expect(rich?.rtf, r'{\rtf1 \b Bold}');
    expect(await clip.hasFormat(ClipboardFormat.html), isTrue);
    expect(await clip.hasFormat(ClipboardFormat.rtf), isTrue);
    expect(await clip.hasFormat(ClipboardFormat.imagePng), isFalse);

    // Empty rich payload rejected client-side.
    await expectLater(
      clip.writeRich(const RichClipboardPayload(plainText: null, html: null, rtf: null)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    // ImagePng.
    final sample = _samplePng();
    await clip.writeImagePng(sample);
    expect(await clip.hasFormat(ClipboardFormat.imagePng), isTrue);
    expect(await clip.readImagePng(), sample);
    await expectLater(
      clip.writeImagePng(Uint8List.fromList(<int>[1, 2, 3, 4])),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    // FileList.
    await clip.writeFiles(<String>['/tmp/a.png', '/tmp/b.txt']);
    expect(await clip.hasFormat(ClipboardFormat.fileList), isTrue);
    expect(await clip.readFiles(), <String>['/tmp/a.png', '/tmp/b.txt']);
    await expectLater(
      clip.writeFiles(<String>[]),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    await expectLater(
      clip.writeFiles(<String>['/tmp/bad\u0000path']),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );

    // Clear.
    await clip.clear();
    expect(await clip.hasText(), isFalse);
    expect(await clip.readRich(), isNull);
    expect(await clip.readImagePng(), isNull);
    expect(await clip.readFiles(), isNull);

    // Corrupted native payloads map to ModStatus.codec, and PlatformException NV_* maps accurately.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(methodChannel, (call) async {
      return switch (call.method) {
        'readImagePng' => Uint8List.fromList(<int>[0, 1, 2, 3, 4, 5, 6, 7]),
        'readFiles' => <Object?>[''],
        'writeText' => throw PlatformException(code: 'NV_${ModStatus.permissionDenied.code}', message: 'denied'),
        _ => null,
      };
    });
    await expectLater(
      clip.readImagePng(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
    );
    await expectLater(
      clip.readFiles(),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
    );
    await expectLater(
      clip.writeText('blocked'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );
  });
}
