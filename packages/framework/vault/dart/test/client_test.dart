import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_vault_dart/ffi.dart';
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

Future<void> _verifyClient(VaultClient client) async {
  final params = client.kdfParams(KdfPreset.fastForTests);
  expect(params.memKib, 256);
  expect(params.iterations, 1);
  expect(params.parallelism, 1);

  final aad = Uint8List.fromList(utf8.encode('record:42'));
  final secret = Uint8List.fromList(utf8.encode('dart-vault-secret'));

  final key = client.generateKey();
  late final String recovery;
  late final Uint8List envelope;
  try {
    recovery = client.exportRecoveryKey(key);
    expect(recovery, startsWith('NVVK-'));

    envelope = client.sealWithKey(key, 'notes', aad, secret);
    expect(client.openWithKey(key, 'notes', aad, envelope), equals(secret));

    expect(
      () => client.openWithKey(key, 'other', aad, envelope),
      throwsA(isA<DirectException>()),
    );

    final imported = client.importRecoveryKey(recovery);
    try {
      expect(client.openWithKey(imported, 'notes', aad, envelope), equals(secret));
    } finally {
      imported.close();
    }

    final badRecovery = '${recovery.substring(0, recovery.length - 1)}${recovery.endsWith('A') ? 'B' : 'A'}';
    expect(
      () => client.importRecoveryKey(badRecovery),
      throwsA(isA<DirectException>()),
    );
  } finally {
    key.close();
  }

  expect(
    () => key.close(),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
  );
  expect(
    () => client.exportRecoveryKey(key),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.nullHandle.code)),
  );

  // Async Argon2id portable bundle round-trip.
  final bundle = await client.sealPortable(
    'correct horse battery staple',
    KdfPreset.fastForTests,
    aad,
    secret,
  );
  final plain = await client.openPortable('correct horse battery staple', aad, bundle);
  expect(plain, equals(secret));

  await expectLater(
    client.openPortable('wrong passphrase', aad, bundle),
    throwsA(isA<DirectException>()),
  );

  expect(
    () => client.openOrCreateKeychainVault('com.example.test', 'primary'),
    throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
  );
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_VAULT_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_vault')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'VaultClient executes live Rust DirectVaultEngine via both NvRuntimeRouterTransport and direct FFI',
    () async {
      final api = RuntimeApi.open(rtPath!);
      final vaultMod = VaultModule.load(modPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final routedClient = VaultClient.transport(router);
      final directClient = VaultClient.resolve(vaultMod.library);

      try {
        await _verifyClient(routedClient);
        await _verifyClient(directClient);

        expect(
          () => router.invokeSync(
            VaultDirectConstants.serviceId,
            9999,
            Uint8List(0),
          ),
          throwsA(isA<DirectException>()),
        );
      } finally {
        directClient.dispose();
        router.dispose();
        vaultMod.unregister();
        session.dispose();
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build vault` to run live libnv_runtime VaultClient test',
  );
}
