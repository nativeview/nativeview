import 'dart:convert';
import 'dart:io';

import 'package:nativeview_assets_dart/ffi.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

String? _findRepoRoot() {
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) return dir.path;
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

Future<void> main() async {
  final root = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (root != null ? '$root/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_ASSETS_DYLIB'] ??
      (root != null ? '$root/target/debug/${_dylibName('nativeview_assets')}' : null);
  if (rtPath == null || modPath == null || !File(rtPath).existsSync() || !File(modPath).existsSync()) {
    return;
  }

  final tmpDir = Directory.systemTemp.createTempSync('nv_assets_dart_example_');
  final iconsDir = Directory('${tmpDir.path}/icons')..createSync(recursive: true);
  File('${iconsDir.path}/logo.txt').writeAsStringSync('nativeview');
  final bundleDir = tmpDir.path;

  final api = RuntimeApi.open(rtPath);
  final assetsMod = AssetsModule.load(modPath);
  final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
  final router = NvRuntimeRouterTransport(api, session.rawHandle);
  NvServiceRegistry.setDefaultTransport(router);

  try {
    // #region quickstart
    final assets = AssetsClient();
    final source = assets.openSource(
      AssetSourceConfig(
        rootDir: bundleDir,
        cacheDir: null,
        cacheMaxBytes: 0,
        maxAssetBytes: 0,
        allowLoopback: false,
      ),
    );
    try {
      final payload = assets.load(source, 'asset://icons/logo.txt', 0);
      if (utf8.decode(payload.bytes) != 'nativeview') {
        throw StateError('payload mismatch');
      }

      final asyncPayload = await assets.loadAsync(source, 'asset://icons/logo.txt', 0);
      if (utf8.decode(asyncPayload.bytes) != 'nativeview') {
        throw StateError('async payload mismatch');
      }

      final webUrl = assets.assetWebUrl('asset://icons/a b.png', null);
      if (webUrl != 'assets/icons/a%20b.png') throw StateError('bad webUrl');
    } finally {
      source.close();
    }
    // #endregion quickstart

    stdout.writeln('Dart AssetsClient example passed');
  } finally {
    router.dispose();
    assetsMod.unregister();
    session.dispose();
    tmpDir.deleteSync(recursive: true);
  }
}
