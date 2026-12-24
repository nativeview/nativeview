# `nativeview-filesystem-web`

Browser leaf of `nativeview-filesystem` bridging `FilesystemSpec` onto browser storage and picker APIs.

## Behavior

- **Capabilities (`capabilities`)**: Feature-detects OPFS (`navigator.storage.getDirectory`), File System Access pickers (`showOpenFilePicker`, `showDirectoryPicker`, `showSaveFilePicker`), DOM `<input type="file">` fallback, and IndexedDB persistence.
- **Standard paths (`standard_path`)**: Resolves `Data`, `Cache`, `Config`, and `Temp` to `opfs://data`, `opfs://cache`, `opfs://config`, and `opfs://temp`. `Documents` and `Downloads` return `Err(NvModStatus::Unsupported)`.
- **Pickers (`pick_files`, `save_file`)**: Uses the File System Access API on Chromium browsers (`nv-file://` URIs) and falls back to hidden `<input type="file">` / deferred `<a download>` (`nv-download://` URIs) on Firefox, Safari, and cross-origin frames. A dismissed open dialog is an empty list.
- **URI file I/O (`read_file`, `write_file`, `delete_file`)**: Reads, writes, and deletes `opfs://`, `nv-file://`, and `nv-download://` URIs. A URI that names a directory is `NvModStatus::IoError`; empty URIs, NUL bytes, and `..` path-traversal segments are `NvModStatus::InvalidArg`.
- **Grants (`persist_grant`, `resolve_grant`, `check_grant`, `request_grant`, `release_grant`)**: OPFS URIs are implicitly granted. File System Access handles persist across reloads in IndexedDB (`nv-grant://` tokens) and query/request permission via `queryPermission` / `requestPermission`.
- **Non-`wasm32` targets**: `WebFilesystem` aliases `nativeview_filesystem::MemoryFilesystem` so cross-platform hosts compile against one type.
