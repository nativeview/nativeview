import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_vault_dart/ffi.dart';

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
  final modPath = Platform.environment['NV_VAULT_DYLIB'] ??
      (root != null ? '$root/target/debug/${_dylibName('nativeview_vault')}' : null);
  if (rtPath == null || modPath == null || !File(rtPath).existsSync() || !File(modPath).existsSync()) {
    return;
  }

  final api = RuntimeApi.open(rtPath);
  final vaultMod = VaultModule.load(modPath);
  final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
  final router = NvRuntimeRouterTransport(api, session.rawHandle);
  NvServiceRegistry.setDefaultTransport(router);

  try {
    // #region quickstart
    final vault = VaultClient();
    final aad = Uint8List.fromList(utf8.encode('note:1'));
    final secret = Uint8List.fromList(utf8.encode('encrypted note body'));

    final key = vault.generateKey();
    try {
      final envelope = vault.sealWithKey(key, 'notes', aad, secret);
      final opened = vault.openWithKey(key, 'notes', aad, envelope);
      if (utf8.decode(opened) != 'encrypted note body') {
        throw StateError('plaintext mismatch');
      }

      final recovery = vault.exportRecoveryKey(key);
      if (!recovery.startsWith('NVVK-')) throw StateError('bad recovery key');
    } finally {
      key.close();
    }

    final bundle = await vault.sealPortable(
      'correct horse battery staple',
      KdfPreset.fastForTests,
      aad,
      secret,
    );
    final unwrapped = await vault.openPortable('correct horse battery staple', aad, bundle);
    if (utf8.decode(unwrapped) != 'encrypted note body') {
      throw StateError('portable mismatch');
    }
    // #endregion quickstart

    stdout.writeln('Dart VaultClient example passed');
  } finally {
    router.dispose();
    vaultMod.unregister();
    session.dispose();
  }
}
