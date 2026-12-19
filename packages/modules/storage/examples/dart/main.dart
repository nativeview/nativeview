import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_storage_dart/nativeview_storage_dart.dart';

/// Minimal wire [NvServiceTransport] for standalone execution.
/// In a NativeView app, pass `NvRuntimeRouterTransport(api, session.rawHandle)`
/// or `StorageClient.resolve(DynamicLibrary.open(...))` for direct Rust WAL FFI.
final class _LocalStorageTransport implements NvServiceTransport {
  final Map<String, Map<String, Uint8List>> _store = <String, Map<String, Uint8List>>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final r = WireReader(request);
    final ns = r.readStr();
    final keyHex = r.readBytes().map((b) => b.toRadixString(16).padLeft(2, '0')).join();
    switch (methodId) {
      case StorageDirectConstants.methodGet:
        r.requireEnd();
        final v = _store[ns]?[keyHex];
        if (v == null) return Uint8List.fromList(const <int>[0]);
        return Uint8List(1 + v.length)
          ..[0] = 1
          ..setRange(1, 1 + v.length, v);
      case StorageDirectConstants.methodPut:
        final v = r.readBytes();
        r.requireEnd();
        _store.putIfAbsent(ns, () => <String, Uint8List>{})[keyHex] = Uint8List.fromList(v);
        return Uint8List(0);
      case StorageDirectConstants.methodDelete:
        r.requireEnd();
        final removed = _store[ns]?.remove(keyHex) != null;
        return (WireWriter()..putBool(removed)).toBytes();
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
  NvServiceRegistry.setDefaultTransport(_LocalStorageTransport());
  // #region quickstart
  final storage = StorageClient();

  final key = Uint8List.fromList(utf8.encode('session:theme'));
  final value = Uint8List.fromList(utf8.encode('dark'));

  storage.put('prefs', key, value);
  final loaded = storage.getValue('prefs', key);

  final deleted = storage.delete('prefs', key);
  final afterDelete = storage.getValue('prefs', key);
  // #endregion quickstart

  assert(loaded != null && utf8.decode(loaded) == 'dark');
  assert(deleted);
  assert(afterDelete == null);
  print('Dart StorageClient example passed: ${utf8.decode(loaded!)}');
}
