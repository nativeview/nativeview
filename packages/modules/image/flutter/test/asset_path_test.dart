import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

/// Shared nativeview-assets vectors (`flutter test` runs from the package directory).
List<(String, String)> _fixture(String name) => File('../../assets/tests/fixtures/$name')
    .readAsLinesSync()
    .where((l) => !l.startsWith('#') && l.contains('\t'))
    .map((l) => (l.substring(0, l.indexOf('\t')), l.substring(l.indexOf('\t') + 1)))
    .toList();

/// Expands the fixture's `\u{HEX}` code-point escapes.
String _unescape(String s) => s.replaceAllMapped(
    RegExp(r'\\u\{([0-9A-Fa-f]+)\}'), (m) => String.fromCharCode(int.parse(m[1]!, radix: 16)));

/// In-memory [AssetBundle] recording every requested key.
class _MapBundle extends CachingAssetBundle {
  _MapBundle(this.files);

  final Map<String, Uint8List> files;
  final List<String> requested = <String>[];

  @override
  Future<ByteData> load(String key) async {
    requested.add(key);
    final bytes = files[key];
    if (bytes == null) throw StateError('missing asset $key');
    return ByteData.sublistView(bytes);
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('relative-path policy matches the shared vectors', () {
    final vectors = _fixture('relative_paths.tsv');
    expect(vectors.length, greaterThanOrEqualTo(30));
    for (final (rel, expected) in vectors) {
      final d = NvAssetPath.decodeRelative(rel);
      final actual = switch (d.status) {
        NvAssetPathStatus.ok => 'ok:${d.path}',
        NvAssetPathStatus.invalidUri => 'invalid_uri',
        NvAssetPathStatus.invalidEncoding => 'invalid_encoding',
        NvAssetPathStatus.pathTraversal => 'traversal',
      };
      expect(actual, expected, reason: 'rel $rel');
    }
  });

  test('scheme and trim match the shared vectors', () {
    final vectors = _fixture('asset_uris.tsv');
    expect(vectors.length, greaterThanOrEqualTo(18));
    for (final (uri, expected) in vectors) {
      expect(NvAssetPath.stripScheme(_unescape(uri)) ?? 'none', _unescape(expected), reason: 'uri $uri');
    }
    expect(NvAssetPath.isWindowsDeviceName('lpt\u00B3.x'), isTrue);
    expect(NvAssetPath.isWindowsDeviceName('COM10'), isFalse);
    expect(NvAssetPath.maxBytes, 32 * 1024 * 1024);
  });

  test('asset:// decodes from assets/<rel> in the bundle and refuses invalid paths unread', () async {
    final bundle = _MapBundle(<String, Uint8List>{
      'assets/icons/a b.png': makeSolidPngBytes(0, 0, 255, width: 3, height: 2),
      'assets/big.png': Uint8List(NvAssetPath.maxBytes + 1),
      'assets/empty.png': Uint8List(0),
    });
    final img = await NvSceneImageCache.decodeImageUri(' ASSET://icons/a%20b.png\t', assetBundle: bundle);
    expect(img, isNotNull);
    expect((img!.width, img.height), (3, 2));
    expect(bundle.requested, <String>['assets/icons/a b.png']);

    bundle.requested.clear();
    for (final refused in <String>[
      'asset://../secret.png', 'asset://%2e%2e/secret.png', 'asset:///etc/passwd', 'asset://a%00.png',
      'asset://icons\\a.png', 'asset://logo.png:stream', 'asset://con.png', 'asset://%ff.png', 'asset://',
    ]) {
      expect(await NvSceneImageCache.decodeImageUri(refused, assetBundle: bundle), isNull, reason: refused);
    }
    expect(bundle.requested, isEmpty, reason: 'invalid paths never reach the bundle');

    expect(await NvSceneImageCache.decodeImageUri('asset://missing.png', assetBundle: bundle), isNull);
    expect(await NvSceneImageCache.decodeImageUri('asset://big.png', assetBundle: bundle), isNull);
    expect(await NvSceneImageCache.decodeImageUri('asset://empty.png', assetBundle: bundle), isNull);
    expect(bundle.requested, <String>['assets/missing.png', 'assets/big.png', 'assets/empty.png']);
    expect(await NvSceneImageCache.decodeImageUri('\u00A0asset://icons/a%20b.png', assetBundle: bundle), isNull);
  });

  test('the cache resolves asset:// through its configured bundle', () async {
    final bundle = _MapBundle(<String, Uint8List>{'assets/logo.png': makeSolidPngBytes(255, 0, 0, width: 2, height: 2)});
    final cache = NvSceneImageCache(assetBundle: bundle);
    addTearDown(cache.dispose);
    final img = await cache.load('asset://logo.png');
    expect(img?.width, 2);
    expect(cache.containsKey('asset://logo.png'), isTrue);
  });
}
