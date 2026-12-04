/* Canonical Apple (macOS NSFileManager/NSOpenPanel/NSSavePanel & iOS NSFileManager/
 * UIDocumentPickerViewController) C-ABI filesystem core.
 * Compiled identically by SwiftPM (`NativeViewFilesystemAppleCore`), CMake (`nv_filesystem_apple`),
 * `hosts/ios-shell/CMakeLists.txt`, `scripts/check-suites.sh`, and Cargo (`nativeview-filesystem` `build.rs`). */
#ifndef NV_FILESYSTEM_APPLE_CORE_H
#define NV_FILESYSTEM_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_FS_APPLE_OK 0
#define NV_FS_APPLE_UNSUPPORTED -2
#define NV_FS_APPLE_PERMISSION_DENIED -3
#define NV_FS_APPLE_INVALID_ARG -4
#define NV_FS_APPLE_CANCELLED -6
#define NV_FS_APPLE_IO_ERROR -7
#define NV_FS_APPLE_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_FILESYSTEM_APPLE_RUST_BUILD
#define nv_fs_apple_sanitize_extension nv_fs_apple_rs_sanitize_extension
#define nv_fs_apple_standard_path nv_fs_apple_rs_standard_path
#define nv_fs_apple_host_create nv_fs_apple_rs_host_create
#define nv_fs_apple_host_destroy nv_fs_apple_rs_host_destroy
#define nv_fs_apple_pick_files_async nv_fs_apple_rs_pick_files_async
#define nv_fs_apple_save_file_async nv_fs_apple_rs_save_file_async
#define nv_fs_apple_cancel nv_fs_apple_rs_cancel
#define nv_fs_apple_pick_files_sync nv_fs_apple_rs_pick_files_sync
#define nv_fs_apple_save_file_sync nv_fs_apple_rs_save_file_sync
#endif

typedef struct NvFsAppleFilter {
  const char* name;
  size_t name_len;
  const char* const* extensions;
  const size_t* extension_lens;
  size_t extension_count;
} NvFsAppleFilter;

typedef struct NvFsApplePickOpts {
  const char* title;
  size_t title_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NvFsAppleFilter* filters;
  size_t filter_count;
  uint8_t allow_multiple;
  uint8_t pick_directories;
  /* Optional `NSWindow*` (macOS sheet modal) or `UIViewController*` (iOS presenter).
   * NULL uses app-modal fallback (macOS) or active key-window top VC (iOS). */
  void* parent_handle;
} NvFsApplePickOpts;

typedef struct NvFsAppleSaveOpts {
  const char* title;
  size_t title_len;
  const char* default_name;
  size_t default_name_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NvFsAppleFilter* filters;
  size_t filter_count;
  /* Optional `NSWindow*` (macOS sheet modal) or `UIViewController*` (iOS presenter). */
  void* parent_handle;
} NvFsAppleSaveOpts;

/* Invoked synchronously with UTF-8 path bytes while the pointer remains valid. */
typedef void (*nv_fs_apple_str_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Invoked when `pick_files` completes or is cancelled. `paths`/`lens` are valid during the call. */
typedef void (*nv_fs_apple_pick_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* const* paths,
    const size_t* lens,
    size_t count);

/* Invoked when `save_file` completes or is cancelled (`has_path == 0` when dismissed/cancelled). */
typedef void (*nv_fs_apple_save_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* path,
    size_t path_len,
    uint8_t has_path);

typedef struct NvFsAppleHost NvFsAppleHost;

/* Normalizes a filter extension (`".png"`, `"*.png"`, `"png"`) via shared `filesystem_helpers_c.h`. */
uint8_t nv_fs_apple_sanitize_extension(
    const uint8_t* raw,
    size_t raw_len,
    size_t* out_start,
    size_t* out_len);

/* Resolves a `StandardPathKind` (`1..=6`) via `NSFileManager` / `NSTemporaryDirectory`. */
int32_t nv_fs_apple_standard_path(uint8_t kind, nv_fs_apple_str_cb on_path, void* ctx);

/* Creates / destroys an async Apple filesystem host managing pending dialogs & cancellation. */
NvFsAppleHost* nv_fs_apple_host_create(void);
void nv_fs_apple_host_destroy(NvFsAppleHost* host);

/* Opens a non-blocking native file/directory picker with `request_id` cancellation. */
void nv_fs_apple_pick_files_async(
    NvFsAppleHost* host,
    uint64_t request_id,
    const NvFsApplePickOpts* opts,
    nv_fs_apple_pick_done_cb on_done,
    void* ctx);

/* Opens a non-blocking native save-file dialog with `request_id` cancellation. */
void nv_fs_apple_save_file_async(
    NvFsAppleHost* host,
    uint64_t request_id,
    const NvFsAppleSaveOpts* opts,
    nv_fs_apple_save_done_cb on_done,
    void* ctx);

/* Cancels a pending `request_id`, invoking its callback synchronously with `NV_FS_APPLE_CANCELLED`
 * and scheduling main-thread dismissal of any presented panel/picker. */
void nv_fs_apple_cancel(NvFsAppleHost* host, uint64_t request_id);

/* Blocking modal file/directory picker for synchronous Rust callers (`skia-shell` on macOS).
 * Dispatches to main thread safely without deadlocking when already on main.
 * Returns `NV_FS_APPLE_UNSUPPORTED` on iOS/tvOS/watchOS. */
int32_t nv_fs_apple_pick_files_sync(
    const NvFsApplePickOpts* opts,
    nv_fs_apple_pick_done_cb on_done,
    void* ctx);

/* Blocking modal save-file dialog for synchronous Rust callers (`skia-shell` on macOS). */
int32_t nv_fs_apple_save_file_sync(
    const NvFsAppleSaveOpts* opts,
    nv_fs_apple_save_done_cb on_done,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_FILESYSTEM_APPLE_CORE_H */
