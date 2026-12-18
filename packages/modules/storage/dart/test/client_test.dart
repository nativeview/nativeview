import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_storage_dart/nativeview_storage_dart.dart';
import 'package:test/test.dart';

typedef _RegisterStorageServiceNative = ffi.Pointer<ffi.Void> Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Uint8>,
  ffi.Size,
);
typedef _RegisterStorageServiceDart = ffi.Pointer<ffi.Void> Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _UnregisterStorageServiceNative = ffi.Void Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
);
typedef _UnregisterStorageServiceDart = void Function(
  ffi.Pointer<ffi.Void>,
  ffi.Pointer<ffi.Void>,
);

Uint8List _utf8(String text) => Uint8List.fromList(utf8.encode(text));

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
      case StorageDirectConstants.method_get:
        r.requireEnd();
        final found = _data[ns]?[keyHex];
        if (found == null) return Uint8List.fromList(const <int>[0]);
        return Uint8List(1 + found.length)
          ..[0] = 1
          ..setRange(1, 1 + found.length, found);
      case StorageDirectConstants.method_put:
        final val = r.readBytes();
        r.requireEnd();
        _data.putIfAbsent(ns, () => <String, Uint8List>{})[keyHex] = Uint8List.fromList(val);
        return Uint8List(0);
      case StorageDirectConstants.method_delete:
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
    final key = _utf8('dart:wire:key');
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

  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final storageLibPath = Platform.environment['NV_STORAGE_DYLIB'] ??
      (repoRoot != null
          ? '$repoRoot/packages/modules/storage/example/cxx/ffi/target/debug/${_dylibName('nv_storage_cxx_example')}'
          : null);
  final liveReady = rtPath != null &&
      File(rtPath).existsSync() &&
      storageLibPath != null &&
      File(storageLibPath).existsSync();

  test(
    'StorageClient.transport(NvRuntimeRouterTransport) calls live Rust DirectStorageEngine in libnv_runtime',
    () {
      final rtLib = ffi.DynamicLibrary.open(rtPath!);
      final stLib = ffi.DynamicLibrary.open(storageLibPath!);
      final api = RuntimeApi.open(rtPath);
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);

      final regOpsSym = rtLib.lookup<ffi.Void>('nv_runtime_register_host_ops');
      final unregOpsSym = rtLib.lookup<ffi.Void>('nv_runtime_unregister_host_ops');
      final regBridgeSym = rtLib.lookup<ffi.Void>('nv_runtime_register_wire_bridge');
      final regStorage = stLib
          .lookupFunction<_RegisterStorageServiceNative, _RegisterStorageServiceDart>(
              'nv_storage_runtime_service_register');
      final unregStorage = stLib
          .lookupFunction<_UnregisterStorageServiceNative, _UnregisterStorageServiceDart>(
              'nv_storage_runtime_service_unregister');

      final walDir = Directory.systemTemp.createTempSync('nv_dart_storage_router_');
      final dirBytes = _utf8(walDir.path);
      final dirPtr = NativeHeap.zeroed<ffi.Uint8>(dirBytes.length);
      dirPtr.asTypedList(dirBytes.length).setAll(0, dirBytes);

      var svcHandle = regStorage(regOpsSym, regBridgeSym, dirPtr, dirBytes.length);
      expect(svcHandle, isNot(ffi.nullptr));
      final router = NvRuntimeRouterTransport(api, session.rawHandle);
      final client = StorageClient.transport(router);

      try {
        final key = _utf8('dart_router_wal_key');
        final val = Uint8List.fromList(<int>[0x00, 0xCA, 0xFE, 0xBA, 0xBE, 0x7F]);

        expect(client.getValue('dart_ns', key), isNull);
        client.put('dart_ns', key, val);
        expect(client.getValue('dart_ns', key), val);

        expect(
          () => client.put('../bad', key, val),
          throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
        );

        // Unregister & re-register fresh DirectStorageEngine on same WAL dir to verify disk durability.
        unregStorage(unregOpsSym, svcHandle);
        svcHandle = regStorage(regOpsSym, regBridgeSym, dirPtr, dirBytes.length);
        expect(svcHandle, isNot(ffi.nullptr));

        expect(client.getValue('dart_ns', key), val);
        expect(client.delete('dart_ns', key), isTrue);
        expect(client.delete('dart_ns', key), isFalse);
        expect(client.getValue('dart_ns', key), isNull);
      } finally {
        router.dispose();
        unregStorage(unregOpsSym, svcHandle);
        NativeHeap.free(dirPtr);
        session.dispose();
        walDir.deleteSync(recursive: true);
      }
    },
    skip: liveReady
        ? false
        : 'build nativeview-runtime-cdylib and storage/example/cxx/ffi to run live libnv_runtime test',
  );
}
