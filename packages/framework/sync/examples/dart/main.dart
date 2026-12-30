import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_sync_dart/ffi.dart';

/// Minimal local wire transport for standalone example execution.
/// In apps, load `SyncModule.load(path)` and construct `SyncClient.transport(router)`.
final class _LocalSyncTransport implements NvServiceTransport {
  int _nextRoom = 0;
  int _seq = 0;
  final Map<String, SyncValue> _values = <String, SyncValue>{};
  final Map<String, int> _counters = <String, int>{};

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != SyncDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final r = WireReader(request);
    final w = WireWriter();
    switch (methodId) {
      case SyncDirectConstants.methodCreateRoom:
        if (nvDecodeRawStr(request).isEmpty) {
          throw DirectException(ModStatus.invalidArg.code, 'room name must not be empty');
        }
        w.putU64(++_nextRoom);
        return w.toBytes();
      case SyncDirectConstants.methodDestroyRoom:
        r.readU64();
        return Uint8List(0);
      case SyncDirectConstants.methodSetLww:
        r.readU64();
        final key = r.readStr();
        final val = SyncValue.decodeWire(r);
        r.readU64();
        _values[key] = val;
        SyncOpId(peerId: 1, seq: ++_seq).encodeWire(w);
        return w.toBytes();
      case SyncDirectConstants.methodGetLww:
        r.readU64();
        final key = r.readStr();
        final val = _values[key];
        if (val == null) {
          w.putU8(0);
        } else {
          w.putU8(1);
          val.encodeWire(w);
        }
        return w.toBytes();
      case SyncDirectConstants.methodCounterIncrement:
        r.readU64();
        final key = r.readStr();
        final delta = r.readU64();
        _counters[key] = (_counters[key] ?? 0) + delta;
        SyncOpId(peerId: 1, seq: ++_seq).encodeWire(w);
        return w.toBytes();
      case SyncDirectConstants.methodCounterValue:
        r.readU64();
        final key = r.readStr();
        w.putI64(_counters[key] ?? 0);
        return w.toBytes();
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
  NvServiceRegistry.setDefaultTransport(_LocalSyncTransport());

  // #region quickstart
  final sync = SyncClient();
  final room = sync.createRoom('design-review');
  try {
    sync.setLww(room, 'doc.title', const SyncValueText('Launch Plan'), 1000);
    final title = sync.getLww(room, 'doc.title');
    if (title != const SyncValueText('Launch Plan')) {
      throw StateError('expected Launch Plan');
    }

    sync.counterIncrement(room, 'votes', 3);
    if (sync.counterValue(room, 'votes') != 3) {
      throw StateError('expected 3 votes');
    }
  } finally {
    room.close();
  }
  // #endregion quickstart

  try {
    sync.createRoom('').close();
    throw StateError('expected InvalidArg for an empty room name');
  } on DirectException catch (error) {
    if (error.statusCode != ModStatus.invalidArg.code) rethrow;
  }

  print('Dart SyncClient example passed');
}
