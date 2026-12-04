/* Canonical Linux filesystem core: pure-C11 XDG standard paths (`XDG_*_HOME`, `user-dirs.dirs`,
 * `TMPDIR`, `HOME`) + `org.freedesktop.portal.FileChooser` (`OpenFile` / `SaveFile`) over pure
 * GIO GDBus (`NV_FILESYSTEM_LINUX_HAS_GIO`, zero GTK3/GTK4/Qt UI dependencies).
 * Shared across `LinuxFilesystemHost` (`libnv_os_modules`) and Rust `NativeFilesystem` (`skia-shell`). */
#ifndef NV_FILESYSTEM_LINUX_CORE_H
#define NV_FILESYSTEM_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_FS_LINUX_OK 0
#define NV_FS_LINUX_UNSUPPORTED -2
#define NV_FS_LINUX_PERMISSION_DENIED -3
#define NV_FS_LINUX_INVALID_ARG -4
#define NV_FS_LINUX_CANCELLED -6
#define NV_FS_LINUX_IO_ERROR -7
#define NV_FS_LINUX_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_FILESYSTEM_LINUX_RUST_BUILD
#define nv_fs_linux_parse_user_dir nv_fs_linux_rs_parse_user_dir
#define nv_fs_linux_standard_path nv_fs_linux_rs_standard_path
#define nv_fs_linux_cancel_create nv_fs_linux_rs_cancel_create
#define nv_fs_linux_cancel_trigger nv_fs_linux_rs_cancel_trigger
#define nv_fs_linux_cancel_destroy nv_fs_linux_rs_cancel_destroy
#define nv_fs_linux_pick_files nv_fs_linux_rs_pick_files
#define nv_fs_linux_save_file nv_fs_linux_rs_save_file
#endif

typedef struct NvFsLinuxFilter {
  const char* name;
  size_t name_len;
  const char* const* extensions;
  const size_t* extension_lens;
  size_t extension_count;
} NvFsLinuxFilter;

typedef struct NvFsLinuxPickOpts {
  const char* title;
  size_t title_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NvFsLinuxFilter* filters;
  size_t filter_count;
  uint8_t allow_multiple;
  uint8_t pick_directories;
  const char* parent_window; /* optional XDG portal parent_window handle ("x11:..." / "wayland:...") */
  size_t parent_window_len;
} NvFsLinuxPickOpts;

typedef struct NvFsLinuxSaveOpts {
  const char* title;
  size_t title_len;
  const char* default_name;
  size_t default_name_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NvFsLinuxFilter* filters;
  size_t filter_count;
  const char* parent_window;
  size_t parent_window_len;
} NvFsLinuxSaveOpts;

typedef struct NvFsLinuxCancel NvFsLinuxCancel;

typedef void (*nv_fs_linux_str_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef void (*nv_fs_linux_pick_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* const* paths,
    const size_t* lens,
    size_t count);
typedef void (*nv_fs_linux_save_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* path,
    size_t path_len,
    uint8_t has_path);

/* Portable `user-dirs.dirs` line parser (e.g. `XDG_DOCUMENTS_DIR="$HOME/Docs"`).
 * Returns 1 and invokes `on_path` if `key` is found, or 0 if absent/malformed. */
uint8_t nv_fs_linux_parse_user_dir(
    const char* content,
    const char* key,
    const char* home,
    nv_fs_linux_str_cb on_path,
    void* ctx);

/* Resolves a `StandardPathKind` (`1..=6`) via XDG env vars, `user-dirs.dirs`, `TMPDIR`, `HOME`. */
int32_t nv_fs_linux_standard_path(uint8_t kind, nv_fs_linux_str_cb on_path, void* ctx);

/* Thread-safe cancellation handle for portal file-chooser calls. */
NvFsLinuxCancel* nv_fs_linux_cancel_create(void);
void nv_fs_linux_cancel_trigger(NvFsLinuxCancel* cancel);
void nv_fs_linux_cancel_destroy(NvFsLinuxCancel* cancel);

/* Blocking `org.freedesktop.portal.FileChooser.OpenFile` over GIO GDBus (`NV_FILESYSTEM_LINUX_HAS_GIO`).
 * Returns `NV_FS_LINUX_UNSUPPORTED` when GIO or the portal service is unavailable. */
int32_t nv_fs_linux_pick_files(
    const NvFsLinuxPickOpts* opts,
    NvFsLinuxCancel* cancel,
    nv_fs_linux_pick_done_cb on_done,
    void* ctx);

/* Blocking `org.freedesktop.portal.FileChooser.SaveFile` over GIO GDBus. */
int32_t nv_fs_linux_save_file(
    const NvFsLinuxSaveOpts* opts,
    NvFsLinuxCancel* cancel,
    nv_fs_linux_save_done_cb on_done,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NV_FILESYSTEM_LINUX_CORE_H */
