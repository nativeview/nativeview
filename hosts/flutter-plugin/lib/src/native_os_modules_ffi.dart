/// Dynamic `dart:ffi` loader for the optional `libnve_os_modules` C-ABI bundle.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

typedef _CreateFn = ffi.Pointer<ffi.Void> Function();
typedef _CreateNamedFn = ffi.Pointer<ffi.Void> Function(ffi.Pointer<ffi.Uint8>);
typedef _DestroyFn = void Function(ffi.Pointer<ffi.Void>);

/// Loaded `libnve_os_modules` C-ABI library (`NVE_OS_MODULES_C_ABI_VERSION = 1`).
final class NativeOsModulesLibrary {
  static const int expectedAbiVersion = 1;

  NativeOsModulesLibrary._(ffi.DynamicLibrary lib)
      : _clipboardCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_clipboard_create'),
        _clipboardCreateNamed = lib.lookupFunction<_CreateNamedFn, _CreateNamedFn>('nve_os_modules_clipboard_create_named'),
        _clipboardDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_clipboard_destroy'),
        _hapticsCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_haptics_create'),
        _hapticsDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_haptics_destroy'),
        _secureStoreCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_secure_store_create'),
        _secureStoreDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_secure_store_destroy');

  /// Wraps an already-opened [ffi.DynamicLibrary] and verifies its ABI version.
  factory NativeOsModulesLibrary.fromDynamicLibrary(ffi.DynamicLibrary library) {
    final version = library.lookupFunction<ffi.Uint32 Function(), int Function()>('nve_os_modules_abi_version')();
    if (version != expectedAbiVersion) {
      throw StateError('libnve_os_modules ABI version mismatch: expected $expectedAbiVersion, got $version');
    }
    return NativeOsModulesLibrary._(library);
  }

  /// Opens `libnve_os_modules.{dylib,so,dll}` from [path].
  factory NativeOsModulesLibrary.open(String path) =>
      NativeOsModulesLibrary.fromDynamicLibrary(ffi.DynamicLibrary.open(path));

  /// Probes `DynamicLibrary.process()` (e.g. statically linked iOS / embedded framework).
  static NativeOsModulesLibrary? tryProbeProcess() {
    try {
      final proc = ffi.DynamicLibrary.process();
      return proc.providesSymbol('nve_os_modules_abi_version') ? NativeOsModulesLibrary.fromDynamicLibrary(proc) : null;
    } on Object {
      return null;
    }
  }

  final _CreateFn _clipboardCreate;
  final _CreateNamedFn _clipboardCreateNamed;
  final _DestroyFn _clipboardDestroy;
  final _CreateFn _hapticsCreate;
  final _DestroyFn _hapticsDestroy;
  final _CreateFn _secureStoreCreate;
  final _DestroyFn _secureStoreDestroy;

  ffi.Pointer<ffi.Void> createClipboard({String? pasteboardName}) {
    if (pasteboardName == null || pasteboardName.isEmpty) return _clipboardCreate();
    final bytes = utf8.encode(pasteboardName);
    final buf = NativeHeap.zeroed<ffi.Uint8>(bytes.length + 1);
    try {
      buf.asTypedList(bytes.length).setAll(0, bytes);
      return _clipboardCreateNamed(buf);
    } finally {
      NativeHeap.free(buf);
    }
  }

  void destroyClipboard(ffi.Pointer<ffi.Void> ops) => _clipboardDestroy(ops);
  ffi.Pointer<ffi.Void> createHaptics() => _hapticsCreate();
  void destroyHaptics(ffi.Pointer<ffi.Void> ops) => _hapticsDestroy(ops);
  ffi.Pointer<ffi.Void> createSecureStore() => _secureStoreCreate();
  void destroySecureStore(ffi.Pointer<ffi.Void> ops) => _secureStoreDestroy(ops);
}

/// Lifecycle owner for one native C-ABI ops pointer registered directly onto `libnve_runtime`.
/// Always unregisters from `DirectHostRegistry` BEFORE destroying the native ops table.
final class NativeOsOpsRegistration {
  NativeOsOpsRegistration({
    required this.serviceId,
    required this.schemaHash,
    required this.structSize,
    required this.opsPointer,
    required _DestroyFn destroy,
  }) : _destroy = destroy;

  final int serviceId;
  final Key64 schemaHash;
  final int structSize;
  final ffi.Pointer<ffi.Void> opsPointer;
  final _DestroyFn _destroy;
  NveDirectUnregisterOpsDart? _unregFn;
  bool _closed = false;

  int registerWith(NveDirectRegisterOpsDart regFn, {NveDirectUnregisterOpsDart? unregFn}) {
    if (_closed || opsPointer == ffi.nullptr) return ModStatus.nullHandle.code;
    final rc = regFn(serviceId, schemaHash.toSignedInt(), opsPointer, structSize);
    if (rc >= 0) _unregFn = unregFn;
    return rc;
  }

  void close() {
    if (_closed) return;
    _closed = true;
    final unreg = _unregFn;
    _unregFn = null;
    if (unreg != null && opsPointer != ffi.nullptr) unreg(serviceId, schemaHash.toSignedInt(), opsPointer);
    if (opsPointer != ffi.nullptr) _destroy(opsPointer);
  }
}
