/// Native `dart:ffi` bridge turning an [NvLocalEventHub] into a C `NvDirectEventSink` so Dart
/// Direct-FFI hosts (`DartSystemEnvHost`, etc.) can push events locally without a Rust runtime.
library;

import 'dart:ffi' as ffi;
import 'dart:typed_data';

import '../generated/nv_abi_ffi.generated.dart';
import '../runtime/direct_hybrid.dart';
import '../runtime/service_registry.dart';

/// Owns an isolate-local `NvDirectEventSinkNative` trampoline forwarding into [hub].
final class NvLocalEventSink {
  NvLocalEventSink(this.hub) {
    _callable = ffi.NativeCallable<NvDirectEventSinkNative>.isolateLocal(
      _onEmit,
      exceptionalReturn: -8, // ModStatus.internalError
    );
  }

  final NvLocalEventHub hub;
  late final ffi.NativeCallable<NvDirectEventSinkNative> _callable;
  bool _closed = false;

  int _onEmit(
    ffi.Pointer<ffi.Void> ctx,
    NvSurfaceToken target,
    int serviceId,
    int eventId,
    int flags,
    ffi.Pointer<ffi.Uint8> ptr,
    int len,
  ) {
    if (_closed) return ModStatus.ok.code;
    if (len > 0 && ptr == ffi.nullptr) return ModStatus.invalidArg.code;
    final bytes = (len > 0 && ptr != ffi.nullptr)
        ? Uint8List.fromList(ptr.asTypedList(len))
        : Uint8List(0);
    hub.emit(serviceId, eventId, flags, bytes);
    return ModStatus.ok.code;
  }

  /// Builds a C `NvDirectEventSink` struct backed by this trampoline.
  NvDirectEventSink get sink => ffi.Struct.create<NvDirectEventSink>()
    ..sinkCtx = ffi.nullptr
    ..emitFn = _closed ? ffi.nullptr : _callable.nativeFunction;

  /// Closes the native trampoline (idempotent).
  void close() {
    if (_closed) return;
    _closed = true;
    _callable.close();
  }
}
