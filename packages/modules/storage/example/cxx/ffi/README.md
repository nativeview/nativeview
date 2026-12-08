# `nativeview-storage-cxx-example-ffi`

Minimal standalone `cdylib` (`libnv_storage_cxx_example`) used by the C++20 Direct-FFI showcase in `packages/modules/storage/example/cxx`.

## Purpose

- Exports the generated `nv_mod_storage_*` C ABI symbols via `nativeview_storage::export_storage_direct!(ShowcaseStorage)`.
- Reads `NV_STORAGE_DATA_DIR` at initialization to persist namespaces in on-disk WAL files, or falls back to `DirectStorageEngine::in_memory()` when unset.
- Built automatically by CMake when configuring `packages/modules/storage/example/cxx/CMakeLists.txt`.
