# `nativeview_storage_dart`

Dart and Flutter Direct-FFI client package for `nativeview-storage` (crash-safe Rust WAL binary key-value store).

- `package:nativeview_storage_dart/nativeview_storage_dart.dart` (or `ffi.dart`): exports generated `StorageDirectClient`, `StorageBatch`, `HybridStorageSpec`, and `StorageStore`.
- `package:nativeview_storage_dart/web.dart`: web-safe pure-Dart validation and `InMemoryStorageStore` with zero `dart:ffi` imports.

## Run Tests

```bash
cd packages/modules/storage/dart
dart analyze
dart test
```

To also run the live Rust WAL `dart:ffi` round-trip test:

```bash
cargo build --manifest-path packages/modules/storage/example/cxx/ffi/Cargo.toml
NV_STORAGE_DYLIB="$PWD/packages/modules/storage/example/cxx/ffi/target/debug/libnv_storage_cxx_example.dylib" \
  dart test packages/modules/storage/dart/test/verification_test.dart
```
