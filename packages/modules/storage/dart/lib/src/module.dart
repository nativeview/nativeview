import 'dart:convert' show utf8;
import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

typedef _SetDataDirNative = ffi.Int32 Function(ffi.Pointer<ffi.Uint8>, ffi.Size);
typedef _SetDataDirDart = int Function(ffi.Pointer<ffi.Uint8>, int);
typedef _ReregisterNative = ffi.Int32 Function();
typedef _ReregisterDart = int Function();
typedef _UnregisterNative = ffi.Void Function();
typedef _UnregisterDart = void Function();

/// Dynamic native loader for the standalone `libnativeview_storage` library.
///
/// Opening `libnativeview_storage` dynamically links `libnv_runtime` and auto-registers the Rust
/// `DirectStorageEngine` on `libnv_runtime`'s router via its load-time constructor.
final class StorageModule {
  StorageModule._(this.library);

  /// The loaded `libnativeview_storage` dynamic library (also usable with `StorageClient.resolve`).
  final ffi.DynamicLibrary library;

  /// Loads `libnativeview_storage` from [path], auto-registering it on `libnv_runtime`.
  factory StorageModule.load(String path) => StorageModule._(ffi.DynamicLibrary.open(path));

  /// Configures the on-disk WAL root directory (`null` switches to in-memory) and re-registers
  /// a fresh `DirectStorageEngine` on `libnv_runtime`.
  void setDataDir(String? path) {
    final fn = library.lookupFunction<_SetDataDirNative, _SetDataDirDart>(
      'nv_mod_storage_set_data_dir',
    );
    if (path == null || path.isEmpty) {
      final rc = fn(ffi.nullptr, 0);
      if (rc != ModStatus.ok.code) {
        throw DirectException(rc, 'nv_mod_storage_set_data_dir failed');
      }
      return;
    }
    final bytes = utf8.encode(path);
    final ptr = NativeHeap.zeroed<ffi.Uint8>(bytes.length);
    try {
      ptr.asTypedList(bytes.length).setAll(0, bytes);
      final rc = fn(ptr, bytes.length);
      if (rc != ModStatus.ok.code) {
        throw DirectException(rc, 'nv_mod_storage_set_data_dir failed');
      }
    } finally {
      NativeHeap.free(ptr);
    }
  }

  /// Re-opens and re-registers a fresh `DirectStorageEngine` on the current WAL directory.
  void reregister() {
    final fn = library.lookupFunction<_ReregisterNative, _ReregisterDart>(
      'nv_mod_storage_reregister_runtime',
    );
    final rc = fn();
    if (rc != ModStatus.ok.code) {
      throw DirectException(rc, 'nv_mod_storage_reregister_runtime failed');
    }
  }

  /// Unregisters the storage service from `libnv_runtime` and drains active leases.
  void unregister() {
    final fn = library.lookupFunction<_UnregisterNative, _UnregisterDart>(
      'nv_mod_storage_unregister_runtime',
    );
    fn();
  }
}
