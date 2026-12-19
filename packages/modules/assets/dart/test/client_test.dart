import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_assets_dart/ffi.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

String? _findRepoRoot() {
  final envRoot = Platform.environment['NV_REPO_ROOT'];
  if (envRoot != null && envRoot.isNotEmpty && File('$envRoot/Cargo.lock').existsSync()) {
    return envRoot;
  }
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

Future<void> _verifyClient(AssetsClient client, String rootDir) async {
  client.validateRelPath('icons/hello.txt');
  expect(() => client.validateRelPath('../secret.txt'), throwsA(isA<DirectException>()));
  expect(client.assetWebUrl('asset://icons/a b.png', null), 'assets/icons/a%20b.png');
  expect(client.assetWebUrl('https://example.com/a.png', null), isNull);

  final src = client.openSource(
    AssetSourceConfig(
      rootDir: rootDir,
      cacheDir: null,
      cacheMaxBytes: 0,
      maxAssetBytes: 1024,
      allowLoopback: false,
    ),
  );
  try {
    final loaded = client.load(src, 'asset://icons/hello.txt', 0);
    expect(loaded.mimeHint, 'text/plain');
    expect(utf8.decode(loaded.bytes), 'hello-assets-dart');

    final asyncLoaded = await client.loadAsync(src, 'asset://icons/hello.txt', 0);
    expect(utf8.decode(asyncLoaded.bytes), 'hello-assets-dart');

    expect(() => client.load(src, 'asset://icons/hello.txt', 4), throwsA(isA<DirectException>()));
    expect(
      () => client.load(src, 'asset://../secret.txt', 0),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.permissionDenied.code)),
    );
    expect(client.lookupManifest(src, 'icons/hello.txt'), isNull);
  } finally {
    src.close();
  }

  expect(
    () => src.close(),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
  );
  expect(
    () => client.load(src, 'asset://icons/hello.txt', 0),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
  );
  expect(
    () => client.decodeManifest(Uint8List.fromList(const <int>[1, 2, 3, 4])),
    throwsA(isA<DirectException>()),
  );
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_ASSETS_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_assets')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'AssetsClient executes live Rust DirectAssetsEngine via both NvRuntimeRouterTransport and direct FFI',
    () async {
      final tmpDir = Directory.systemTemp.createTempSync('nv_assets_dart_client_');
      final iconsDir = Directory('${tmpDir.path}/icons')..createSync(recursive: true);
      File('${iconsDir.path}/hello.txt').writeAsStringSync('hello-assets-dart');

      final api = RuntimeApi.open(rtPath!);
      final assetsMod = AssetsModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = AssetsClient.transport(router);
      final directClient = AssetsClient.resolve(assetsMod.library);

      try {
        await _verifyClient(routedClient, tmpDir.path);
        await _verifyClient(directClient, tmpDir.path);

        expect(
          () => router.invokeSync(
            AssetsDirectConstants.serviceId,
            9999,
            Uint8List(0),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        directClient.dispose();
        router.dispose();
        assetsMod.unregister();
        session.dispose();
        tmpDir.deleteSync(recursive: true);
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build assets` to run live libnv_runtime AssetsClient test',
  );
}
