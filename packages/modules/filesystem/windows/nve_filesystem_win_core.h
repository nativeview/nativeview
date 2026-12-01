/* Canonical Win32 filesystem core (`SHGetKnownFolderPath` / `GetTempPathW` + COM STA
 * `IFileOpenDialog` / `IFileSaveDialog` with `IFileDialogEvents` HWND capture & `WM_CLOSE` cancel).
 * Compiled identically by CMake (`nve_filesystem_win`) and Cargo (`nve-filesystem` `build.rs`). */
#ifndef NVE_FILESYSTEM_WIN_CORE_H
#define NVE_FILESYSTEM_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_FS_WIN_OK 0
#define NVE_FS_WIN_UNSUPPORTED -2
#define NVE_FS_WIN_PERMISSION_DENIED -3
#define NVE_FS_WIN_INVALID_ARG -4
#define NVE_FS_WIN_CANCELLED -6
#define NVE_FS_WIN_IO_ERROR -7
#define NVE_FS_WIN_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_FILESYSTEM_WIN_RUST_BUILD
#define nve_fs_win_standard_path nve_fs_win_rs_standard_path
#define nve_fs_win_cancel_token_init nve_fs_win_rs_cancel_token_init
#define nve_fs_win_cancel_request nve_fs_win_rs_cancel_request
#define nve_fs_win_pick_files nve_fs_win_rs_pick_files
#define nve_fs_win_save_file nve_fs_win_rs_save_file
#endif

typedef struct NveFsWinFilter {
  const char* name;
  size_t name_len;
  const char* const* extensions;
  const size_t* extension_lens;
  size_t extension_count;
} NveFsWinFilter;

typedef struct NveFsWinPickOpts {
  const char* title;
  size_t title_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NveFsWinFilter* filters;
  size_t filter_count;
  uint8_t allow_multiple;
  uint8_t pick_directories;
  void* owner_hwnd; /* optional HWND, NULL for unowned modal */
} NveFsWinPickOpts;

typedef struct NveFsWinSaveOpts {
  const char* title;
  size_t title_len;
  const char* default_name;
  size_t default_name_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NveFsWinFilter* filters;
  size_t filter_count;
  void* owner_hwnd; /* optional HWND, NULL for unowned modal */
} NveFsWinSaveOpts;

/* Thread-safe cancellation token bridging callers and a running Win32 `IFileDialog`. */
typedef struct NveFsWinCancelToken {
  volatile long cancelled;
  void* volatile dialog_hwnd;
} NveFsWinCancelToken;

typedef void (*nve_fs_win_str_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef void (*nve_fs_win_pick_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* const* paths,
    const size_t* lens,
    size_t count);
typedef void (*nve_fs_win_save_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* path,
    size_t path_len,
    uint8_t has_path);

void nve_fs_win_cancel_token_init(NveFsWinCancelToken* token);

/* Marks `token` cancelled and posts `WM_CLOSE` to the live dialog HWND if already visible. */
void nve_fs_win_cancel_request(NveFsWinCancelToken* token);

/* Resolves a `StandardPathKind` (`1..=6`) via `SHGetKnownFolderPath` / `GetTempPathW`. */
int32_t nve_fs_win_standard_path(uint8_t kind, nve_fs_win_str_cb on_path, void* ctx);

/* Blocking COM STA `IFileOpenDialog` invocation (spawns a temporary STA thread if called on an
 * MTA thread so Rust/C++ callers never fail with `RPC_E_CHANGED_MODE`). */
int32_t nve_fs_win_pick_files(
    const NveFsWinPickOpts* opts,
    NveFsWinCancelToken* cancel,
    nve_fs_win_pick_done_cb on_done,
    void* ctx);

/* Blocking COM STA `IFileSaveDialog` invocation. */
int32_t nve_fs_win_save_file(
    const NveFsWinSaveOpts* opts,
    NveFsWinCancelToken* cancel,
    nve_fs_win_save_done_cb on_done,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NVE_FILESYSTEM_WIN_CORE_H */
