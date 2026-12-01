/* Canonical Linux filesystem core: pure-C11 XDG standard paths (`XDG_*_HOME`, `user-dirs.dirs`,
 * `TMPDIR`, `HOME`) + `org.freedesktop.portal.FileChooser` (`OpenFile` / `SaveFile`) over pure
 * GIO GDBus (`NVE_FILESYSTEM_LINUX_HAS_GIO`, zero GTK3/GTK4/Qt UI dependencies).
 * Shared across `LinuxFilesystemHost` (`libnve_os_modules`) and Rust `NativeFilesystem` (`skia-shell`). */
#ifndef NVE_FILESYSTEM_LINUX_CORE_H
#define NVE_FILESYSTEM_LINUX_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_FS_LINUX_OK 0
#define NVE_FS_LINUX_UNSUPPORTED -2
#define NVE_FS_LINUX_PERMISSION_DENIED -3
#define NVE_FS_LINUX_INVALID_ARG -4
#define NVE_FS_LINUX_CANCELLED -6
#define NVE_FS_LINUX_IO_ERROR -7
#define NVE_FS_LINUX_INTERNAL_ERROR -8

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NVE_FILESYSTEM_LINUX_RUST_BUILD
#define nve_fs_linux_parse_user_dir nve_fs_linux_rs_parse_user_dir
#define nve_fs_linux_standard_path nve_fs_linux_rs_standard_path
#define nve_fs_linux_cancel_create nve_fs_linux_rs_cancel_create
#define nve_fs_linux_cancel_trigger nve_fs_linux_rs_cancel_trigger
#define nve_fs_linux_cancel_destroy nve_fs_linux_rs_cancel_destroy
#define nve_fs_linux_pick_files nve_fs_linux_rs_pick_files
#define nve_fs_linux_save_file nve_fs_linux_rs_save_file
#endif

typedef struct NveFsLinuxFilter {
  const char* name;
  size_t name_len;
  const char* const* extensions;
  const size_t* extension_lens;
  size_t extension_count;
} NveFsLinuxFilter;

typedef struct NveFsLinuxPickOpts {
  const char* title;
  size_t title_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NveFsLinuxFilter* filters;
  size_t filter_count;
  uint8_t allow_multiple;
  uint8_t pick_directories;
  const char* parent_window; /* optional XDG portal parent_window handle ("x11:..." / "wayland:...") */
  size_t parent_window_len;
} NveFsLinuxPickOpts;

typedef struct NveFsLinuxSaveOpts {
  const char* title;
  size_t title_len;
  const char* default_name;
  size_t default_name_len;
  const char* initial_dir;
  size_t initial_dir_len;
  const NveFsLinuxFilter* filters;
  size_t filter_count;
  const char* parent_window;
  size_t parent_window_len;
} NveFsLinuxSaveOpts;

typedef struct NveFsLinuxCancel NveFsLinuxCancel;

typedef void (*nve_fs_linux_str_cb)(void* ctx, const uint8_t* ptr, size_t len);
typedef void (*nve_fs_linux_pick_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* const* paths,
    const size_t* lens,
    size_t count);
typedef void (*nve_fs_linux_save_done_cb)(
    void* ctx,
    int32_t status,
    const uint8_t* path,
    size_t path_len,
    uint8_t has_path);

/* Portable `user-dirs.dirs` line parser (e.g. `XDG_DOCUMENTS_DIR="$HOME/Docs"`).
 * Returns 1 and invokes `on_path` if `key` is found, or 0 if absent/malformed. */
uint8_t nve_fs_linux_parse_user_dir(
    const char* content,
    const char* key,
    const char* home,
    nve_fs_linux_str_cb on_path,
    void* ctx);

/* Resolves a `StandardPathKind` (`1..=6`) via XDG env vars, `user-dirs.dirs`, `TMPDIR`, `HOME`. */
int32_t nve_fs_linux_standard_path(uint8_t kind, nve_fs_linux_str_cb on_path, void* ctx);

/* Thread-safe cancellation handle for portal file-chooser calls. */
NveFsLinuxCancel* nve_fs_linux_cancel_create(void);
void nve_fs_linux_cancel_trigger(NveFsLinuxCancel* cancel);
void nve_fs_linux_cancel_destroy(NveFsLinuxCancel* cancel);

/* Blocking `org.freedesktop.portal.FileChooser.OpenFile` over GIO GDBus (`NVE_FILESYSTEM_LINUX_HAS_GIO`).
 * Returns `NVE_FS_LINUX_UNSUPPORTED` when GIO or the portal service is unavailable. */
int32_t nve_fs_linux_pick_files(
    const NveFsLinuxPickOpts* opts,
    NveFsLinuxCancel* cancel,
    nve_fs_linux_pick_done_cb on_done,
    void* ctx);

/* Blocking `org.freedesktop.portal.FileChooser.SaveFile` over GIO GDBus. */
int32_t nve_fs_linux_save_file(
    const NveFsLinuxSaveOpts* opts,
    NveFsLinuxCancel* cancel,
    nve_fs_linux_save_done_cb on_done,
    void* ctx);

#ifdef __cplusplus
}
#endif

#endif /* NVE_FILESYSTEM_LINUX_CORE_H */
