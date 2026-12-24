import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_storage_dart/ffi.dart';
import 'package:test/test.dart';

String? _findRepoRoot() {
  for (var dir = Directory.current.absolute; dir.parent.path != dir.path; dir = dir.parent) {
    if (File('${dir.path}/Cargo.lock').existsSync()) {
      return dir.path;
    }
  }
  return null;
}

String _dylibName(String stem) =>
    Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';

final class _MemoryStorageTransport implements NvServiceTransport {
  final Map<String, Map<String, Uint8List>> _data = <String, Map<String, Uint8List>>{};
  int calls = 0;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != StorageDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    calls += 1;
    final r = WireReader(request);
    final ns = r.readStr();
    final key = r.readBytes();
    if (ns.isEmpty || key.isEmpty) {
      throw DirectException(ModStatus.invalidArg.code, 'invalid arg');
    }
    final keyHex = key.map((b) => b.toRadixString(16).padLeft(2, '0')).join();
    switch (methodId) {
      case StorageDirectConstants.methodGet:
        r.requireEnd();
        final found = _data[ns]?[keyHex];
        if (found == null) return Uint8List.fromList(const <int>[0]);
        return Uint8List(1 + found.length)
          ..[0] = 1
          ..setRange(1, 1 + found.length, found);
      case StorageDirectConstants.methodPut:
        final val = r.readBytes();
        r.requireEnd();
        _data.putIfAbsent(ns, () => <String, Uint8List>{})[keyHex] = Uint8List.fromList(val);
        return Uint8List(0);
      case StorageDirectConstants.methodDelete:
        r.requireEnd();
        final existed = _data[ns]?.remove(keyHex) != null;
        return (WireWriter()..putBool(existed)).toBytes();
      default:
        throw DirectException(ModStatus.unsupported.code, 'unknown method');
    }
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  test('StorageClient.transport round-trips binary payloads and errors', () {
    final tx = _MemoryStorageTransport();
    final client = StorageClient.transport(tx);
    final key = 'dart:wire:key';
    final value = Uint8List.fromList(<int>[0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF]);

    expect(client.getValue('app', key), isNull);
    client.put('app', key, value);
    expect(client.getValue('app', key), value);
    expect(client.getValue('other', key), isNull);
    expect(client.delete('app', key), isTrue);
    expect(client.delete('app', key), isFalse);
    expect(
      () => client.put('app', Uint8List(0), value),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(tx.calls, greaterThanOrEqualTo(6));
  });

  test('strings are their UTF-8 bytes in keys and values', () {
    final client = StorageClient.transport(_MemoryStorageTransport());
    for (final text in <String>['account:alice', 'héllo 世界 🚀', 'a\u0000b']) {
      final bytes = utf8.encode(text);
      client.put('app', text, text);
      expect(client.getValue('app', bytes), bytes);
      client.put('app', bytes, '');
      expect(client.getValue('app', text), isEmpty);
      expect(client.delete('app', text), isTrue);
    }
  });

  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final storageLibPath = Platform.environment['NV_STORAGE_DYLIB'] ??
      (repoRoot != null
          ? '$repoRoot/target/debug/${_dylibName('nativeview_storage')}'
          : null);
  final liveReady = rtPath != null &&
      File(rtPath).existsSync() &&
      storageLibPath != null &&
      File(storageLibPath).existsSync();

  test(
    'StorageClient.transport(NvRuntimeRouterTransport) calls live Rust DirectStorageEngine in libnv_runtime',
    () {
      final api = RuntimeApi.open(rtPath!);
      // Opening `libnativeview_storage` dynamically links `libnv_runtime` and auto-registers on load.
      final storageMod = StorageModule.load(storageLibPath!);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final client = StorageClient.transport(router);

      final walDir = Directory.systemTemp.createTempSync('nv_dart_storage_router_');

      try {
        // 1. Verify load-time auto-registration works immediately with zero manual register calls.
        final autoKey = 'dart_autoload';
        final autoVal = 'ok';
        client.put('autoload_ns', autoKey, autoVal);
        expect(client.getValue('autoload_ns', autoKey), utf8.encode(autoVal));

        // 2. Point the auto-registered module at a fresh WAL directory and verify persistence.
        storageMod.setDataDir(walDir.path);

        final key = 'dart_router_wal_key';
        final val = Uint8List.fromList(<int>[0x00, 0xCA, 0xFE, 0xBA, 0xBE, 0x7F]);

        expect(client.getValue('dart_ns', key), isNull);
        client.put('dart_ns', key, val);
        expect(client.getValue('dart_ns', key), val);

        expect(
          () => client.put('../bad', key, val),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
        );

        // Re-open a fresh DirectStorageEngine on the same WAL dir to verify disk durability.
        storageMod.reregister();

        expect(client.getValue('dart_ns', key), val);
        expect(client.delete('dart_ns', key), isTrue);
        expect(client.delete('dart_ns', key), isFalse);
        expect(client.getValue('dart_ns', key), isNull);
      } finally {
        router.dispose();
        storageMod.unregister();
        session.dispose();
        walDir.deleteSync(recursive: true);
      }
    },
    skip: liveReady
        ? false
        : 'run `cargo xtask module build storage` to run live libnv_runtime test',
  );
}
