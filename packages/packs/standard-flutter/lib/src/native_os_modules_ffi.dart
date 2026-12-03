/// Dynamic `dart:ffi` loader for the optional `libnve_os_modules` C-ABI bundle.
library;

import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;

import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';

typedef _CreateFn = ffi.Pointer<ffi.Void> Function();
typedef _CreateNamedFn = ffi.Pointer<ffi.Void> Function(ffi.Pointer<ffi.Uint8>);
typedef _DestroyFn = void Function(ffi.Pointer<ffi.Void>);
typedef _SetSinkNative = ffi.Void Function(ffi.Pointer<ffi.Void>, NveDirectEventSink);
typedef _SetSinkDart = void Function(ffi.Pointer<ffi.Void>, NveDirectEventSink);
typedef _OnUrlNative = ffi.Int32 Function(ffi.Pointer<ffi.Void>, ffi.Pointer<ffi.Uint8>, ffi.Size, NveSurfaceToken);
typedef _OnUrlDart = int Function(ffi.Pointer<ffi.Void>, ffi.Pointer<ffi.Uint8>, int, NveSurfaceToken);
typedef _DiscardSurfNative = ffi.Void Function(ffi.Pointer<ffi.Void>, ffi.Uint32);
typedef _DiscardSurfDart = void Function(ffi.Pointer<ffi.Void>, int);
typedef _StartWatchNative = ffi.Int32 Function(ffi.Pointer<ffi.Void>, NveDirectEventSink, ffi.Uint8, NveSurfaceToken);
typedef _StartWatchDart = int Function(ffi.Pointer<ffi.Void>, NveDirectEventSink, int, NveSurfaceToken);
typedef _NotifyNative = ffi.Int32 Function(ffi.Pointer<ffi.Void>, NveSurfaceToken);
typedef _NotifyDart = int Function(ffi.Pointer<ffi.Void>, NveSurfaceToken);

/// Loaded `libnve_os_modules` C-ABI library (`NVE_OS_MODULES_C_ABI_VERSION = 1`).
final class NativeOsModulesLibrary {
  static const int expectedAbiVersion = 1;

  NativeOsModulesLibrary._(ffi.DynamicLibrary lib)
      : _clipboardCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_clipboard_create'),
        _clipboardCreateNamed = lib.lookupFunction<_CreateNamedFn, _CreateNamedFn>('nve_os_modules_clipboard_create_named'),
        _clipboardDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_clipboard_destroy'),
        _filesystemCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_filesystem_create'),
        _filesystemDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_filesystem_destroy'),
        _hapticsCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_haptics_create'),
        _hapticsDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_haptics_destroy'),
        _secureStoreCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_secure_store_create'),
        _secureStoreDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_secure_store_destroy'),
        _linkingCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_linking_create'),
        _linkingDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_linking_destroy'),
        _linkingSetEventSink = lib.lookupFunction<_SetSinkNative, _SetSinkDart>('nve_os_modules_linking_set_event_sink'),
        _linkingOnUrlOpened = lib.lookupFunction<_OnUrlNative, _OnUrlDart>('nve_os_modules_linking_on_url_opened'),
        _linkingDiscardSurface = lib.lookupFunction<_DiscardSurfNative, _DiscardSurfDart>('nve_os_modules_linking_discard_surface'),
        _systemEnvCreate = lib.lookupFunction<_CreateFn, _CreateFn>('nve_os_modules_system_env_create'),
        _systemEnvDestroy = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_system_env_destroy'),
        _systemEnvStartWatching = lib.lookupFunction<_StartWatchNative, _StartWatchDart>('nve_os_modules_system_env_start_watching'),
        _systemEnvStopWatching = lib.lookupFunction<ffi.Void Function(ffi.Pointer<ffi.Void>), _DestroyFn>('nve_os_modules_system_env_stop_watching'),
        _systemEnvNotifyTheme = lib.lookupFunction<_NotifyNative, _NotifyDart>('nve_os_modules_system_env_notify_theme_changed'),
        _systemEnvNotifyLocale = lib.lookupFunction<_NotifyNative, _NotifyDart>('nve_os_modules_system_env_notify_locale_changed');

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
  final _CreateFn _filesystemCreate;
  final _DestroyFn _filesystemDestroy;
  final _CreateFn _hapticsCreate;
  final _DestroyFn _hapticsDestroy;
  final _CreateFn _secureStoreCreate;
  final _DestroyFn _secureStoreDestroy;
  final _CreateFn _linkingCreate;
  final _DestroyFn _linkingDestroy;
  final _SetSinkDart _linkingSetEventSink;
  final _OnUrlDart _linkingOnUrlOpened;
  final _DiscardSurfDart _linkingDiscardSurface;
  final _CreateFn _systemEnvCreate;
  final _DestroyFn _systemEnvDestroy;
  final _StartWatchDart _systemEnvStartWatching;
  final _DestroyFn _systemEnvStopWatching;
  final _NotifyDart _systemEnvNotifyTheme;
  final _NotifyDart _systemEnvNotifyLocale;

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
  ffi.Pointer<ffi.Void> createFilesystem() => _filesystemCreate();
  void destroyFilesystem(ffi.Pointer<ffi.Void> ops) => _filesystemDestroy(ops);
  ffi.Pointer<ffi.Void> createHaptics() => _hapticsCreate();
  void destroyHaptics(ffi.Pointer<ffi.Void> ops) => _hapticsDestroy(ops);
  ffi.Pointer<ffi.Void> createSecureStore() => _secureStoreCreate();
  void destroySecureStore(ffi.Pointer<ffi.Void> ops) => _secureStoreDestroy(ops);
  ffi.Pointer<ffi.Void> createLinking() => _linkingCreate();
  void destroyLinking(ffi.Pointer<ffi.Void> ops) => _linkingDestroy(ops);
  void linkingSetEventSink(ffi.Pointer<ffi.Void> ops, NveDirectEventSink sink) => _linkingSetEventSink(ops, sink);
  void linkingDiscardSurface(ffi.Pointer<ffi.Void> ops, int surfaceId) => _linkingDiscardSurface(ops, surfaceId);

  int linkingOnUrlOpened(ffi.Pointer<ffi.Void> ops, String url, {NveSurfaceToken? target}) {
    final bytes = utf8.encode(url);
    final buf = bytes.isEmpty ? ffi.nullptr.cast<ffi.Uint8>() : NativeHeap.zeroed<ffi.Uint8>(bytes.length);
    try {
      if (bytes.isNotEmpty) buf.asTypedList(bytes.length).setAll(0, bytes);
      return _linkingOnUrlOpened(ops, buf, bytes.length, target ?? nveSurfaceToken());
    } finally {
      if (bytes.isNotEmpty) NativeHeap.free(buf);
    }
  }

  ffi.Pointer<ffi.Void> createSystemEnv() => _systemEnvCreate();
  void destroySystemEnv(ffi.Pointer<ffi.Void> ops) => _systemEnvDestroy(ops);
  int systemEnvStartWatching(ffi.Pointer<ffi.Void> ops, NveDirectEventSink sink, {bool seedRetained = true, NveSurfaceToken? target}) =>
      _systemEnvStartWatching(ops, sink, seedRetained ? 1 : 0, target ?? nveSurfaceToken());
  void systemEnvStopWatching(ffi.Pointer<ffi.Void> ops) => _systemEnvStopWatching(ops);
  int systemEnvNotifyThemeChanged(ffi.Pointer<ffi.Void> ops, {NveSurfaceToken? target}) =>
      _systemEnvNotifyTheme(ops, target ?? nveSurfaceToken());
  int systemEnvNotifyLocaleChanged(ffi.Pointer<ffi.Void> ops, {NveSurfaceToken? target}) =>
      _systemEnvNotifyLocale(ops, target ?? nveSurfaceToken());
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
