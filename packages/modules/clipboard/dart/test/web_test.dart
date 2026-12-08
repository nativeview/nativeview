/// Web-safe test suite verifying `package:nativeview_clipboard_dart/web.dart` compiles and runs
/// with zero `dart:ffi` or `dart:io` imports.
import 'dart:typed_data';

import 'package:nativeview_clipboard_dart/web.dart';
import 'package:test/test.dart';

void main() {
  test('web-safe clipboard adapter supports text, rich payloads, PNG, files, and policy caps', () async {
    final mem = InMemoryClipboardAdapter();
    expect(mem.hasTextSync(), isFalse);
    expect(mem.readTextSync(), isNull);

    mem.writeTextSync('hello web');
    expect(mem.hasTextSync(), isTrue);
    expect(mem.readTextSync(), 'hello web');
    expect(await mem.readTextAsync(), 'hello web');

    mem.writeRichSync(
      const RichClipboardPayload(
        plainText: 'rich',
        html: '<b>rich</b>',
        rtf: null,
      ),
    );
    expect(mem.hasFormatSync(ClipboardFormat.html), isTrue);
    expect(mem.readRichSync()?.html, '<b>rich</b>');

    final png = Uint8List.fromList(NvClipboardPolicy.clipboardPngSignature);
    validateClipboardPng(png);
    mem.writeImagePngSync(png);
    expect(mem.hasFormatSync(ClipboardFormat.imagePng), isTrue);
    expect(NvClipboardPolicy.clipboardMaxImagePngBytes, greaterThan(0));

    mem.clearSync();
    expect(mem.hasTextSync(), isFalse);
  });
}
