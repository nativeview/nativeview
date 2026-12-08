import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';
import 'package:nativeview_image_flutter/src/file_loader_io.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('readLocalFileBytes returns null cleanly for malformed, short, directory, and unreadable URIs', () async {
    final tempDir = await Directory.systemTemp.createTemp('nv_file_loader_test_');
    addTearDown(() async {
      if (await tempDir.exists()) {
        await tempDir.delete(recursive: true);
      }
    });

    // Short / empty / non-file URIs must never throw RangeError.
    for (final bad in <String>['', 'file:', 'file:/', 'file://', 'http://example.com/a.png']) {
      expect(await readLocalFileBytes(bad), isNull, reason: 'uri: "$bad"');
      expect(await NvSceneImageCache.decodeImageUri(bad), isNull, reason: 'cache uri: "$bad"');
    }

    // Malformed percent-escapes must never throw FormatException / ArgumentError.
    for (final malformed in <String>[
      'file:///tmp/100%.png',
      'file:///tmp/%ZZinvalid.png',
      'file:///tmp/trailing%',
      'file:///tmp/nul\u0000byte.png',
    ]) {
      expect(await readLocalFileBytes(malformed), isNull, reason: 'malformed: "$malformed"');
      expect(await NvSceneImageCache.decodeImageUri(malformed), isNull, reason: 'cache malformed: "$malformed"');
    }

    // Directory paths must return null without throwing FileSystemException.
    final dirUri = tempDir.uri.toString();
    expect(await readLocalFileBytes(dirUri), isNull);
    expect(await NvSceneImageCache.decodeImageUri(dirUri), isNull);

    // Empty file returns null.
    final emptyFile = File('${tempDir.path}/empty.png')..writeAsBytesSync(<int>[]);
    expect(await readLocalFileBytes(emptyFile.uri.toString()), isNull);

    // Valid PNG (including unescaped space fallback and uppercase FILE://) loads cleanly.
    final pngBytes = makeSolidPngBytes(12, 165, 233, width: 2, height: 2);
    final spacedFile = File('${tempDir.path}/my image.png')..writeAsBytesSync(pngBytes);
    expect(await readLocalFileBytes('file://${spacedFile.path}'), equals(pngBytes));
    final upperUri = 'FILE://${spacedFile.uri.path}';
    expect(await readLocalFileBytes(upperUri), equals(pngBytes));
    final decoded = await NvSceneImageCache.decodeImageUri(spacedFile.uri.toString());
    expect(decoded, isNotNull);
    expect((decoded!.width, decoded.height), (2, 2));
    decoded.dispose();

    // Unreadable file (POSIX chmod 000 when not running as root) must return null cleanly.
    if (!Platform.isWindows) {
      final unreadable = File('${tempDir.path}/unreadable.png')..writeAsBytesSync(pngBytes);
      final chmod = await Process.run('chmod', <String>['000', unreadable.path]);
      addTearDown(() async {
        await Process.run('chmod', <String>['600', unreadable.path]);
      });
      if (chmod.exitCode == 0) {
        final whoami = await Process.run('id', <String>['-u']);
        if (whoami.stdout.toString().trim() != '0') {
          expect(await readLocalFileBytes(unreadable.uri.toString()), isNull);
          expect(await NvSceneImageCache.decodeImageUri(unreadable.uri.toString()), isNull);
        }
      }
    }
  });
}
