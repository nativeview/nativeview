/* Canonical Apple (macOS NSPasteboard / iOS & visionOS UIPasteboard) C-ABI clipboard core.
 * Compiled identically by SwiftPM (`NativeViewClipboardAppleCore`), CMake (`nv_clipboard_apple`),
 * `hosts/ios-shell/CMakeLists.txt`, and Cargo (`nativeview-clipboard` `build.rs`). */
#ifndef NV_CLIPBOARD_APPLE_CORE_H
#define NV_CLIPBOARD_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_CLIP_APPLE_OK 0
#define NV_CLIP_APPLE_OK_NONE 1
#define NV_CLIP_APPLE_UNSUPPORTED -2
#define NV_CLIP_APPLE_INVALID_ARG -4
#define NV_CLIP_APPLE_IO_ERROR -7
#define NV_CLIP_APPLE_INTERNAL_ERROR -8
#define NV_CLIP_APPLE_CODEC -11

/* Format tags match `ClipboardFormat` in `src/spec.rs`. */
#define NV_CLIP_APPLE_FMT_PLAIN_TEXT 1u
#define NV_CLIP_APPLE_FMT_HTML 2u
#define NV_CLIP_APPLE_FMT_RTF 3u
#define NV_CLIP_APPLE_FMT_IMAGE_PNG 4u
#define NV_CLIP_APPLE_FMT_FILE_LIST 5u

/* Payload bounds live in single-source `nv_clipboard_policy.generated.h` (`CLIPBOARD_POLICY`). */
size_t nv_clip_apple_max_file_list_count(void);

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NV_CLIP_APPLE_RUST_BUILD
#define nv_clip_apple_read_text nv_clip_apple_rs_read_text
#define nv_clip_apple_write_text nv_clip_apple_rs_write_text
#define nv_clip_apple_has_text nv_clip_apple_rs_has_text
#define nv_clip_apple_clear nv_clip_apple_rs_clear
#define nv_clip_apple_release_named nv_clip_apple_rs_release_named
#define nv_clip_apple_read_format nv_clip_apple_rs_read_format
#define nv_clip_apple_write_rich nv_clip_apple_rs_write_rich
#define nv_clip_apple_has_format nv_clip_apple_rs_has_format
#define nv_clip_apple_read_image_png nv_clip_apple_rs_read_image_png
#define nv_clip_apple_write_image_png nv_clip_apple_rs_write_image_png
#define nv_clip_apple_read_files nv_clip_apple_rs_read_files
#define nv_clip_apple_write_files nv_clip_apple_rs_write_files
#define nv_clip_apple_max_file_list_count nv_clip_apple_rs_max_file_list_count
#endif

/* Invoked synchronously while UTF-8 bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nv_clip_apple_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Reads UTF-8 text from the general pasteboard (`pb_name == NULL || pb_name_len == 0`) or a
 * named pasteboard. Returns `NV_CLIP_APPLE_OK` after calling `on_bytes`, or
 * `NV_CLIP_APPLE_OK_NONE` when no string is present. Preserves full UTF-8 without NUL truncation. */
int32_t nv_clip_apple_read_text(
    const uint8_t* pb_name,
    size_t pb_name_len,
    nv_clip_apple_bytes_cb on_bytes,
    void* ctx);

/* Writes UTF-8 text into the general or named pasteboard. Rejects embedded NUL bytes and
 * ill-formed UTF-8 with `NV_CLIP_APPLE_INVALID_ARG`. */
int32_t nv_clip_apple_write_text(
    const uint8_t* pb_name,
    size_t pb_name_len,
    const uint8_t* text,
    size_t text_len);

/* Reports whether the pasteboard holds text (`*out_has = 0` or `1`).
 * - macOS: checks `NSString.length > 0` inside `@autoreleasepool` without copying UTF-8 bytes.
 * - iOS/visionOS: checks `pb.hasStrings` ONLY (never reads `pb.string`, avoiding paste prompts). */
int32_t nv_clip_apple_has_text(
    const uint8_t* pb_name,
    size_t pb_name_len,
    uint8_t* out_has);

/* Reads a specific representation (`NV_CLIP_APPLE_FMT_PLAIN_TEXT`, `HTML`, or `RTF`) from the
 * pasteboard. Returns `NV_CLIP_APPLE_OK_NONE` when that representation is absent. */
int32_t nv_clip_apple_read_format(
    const uint8_t* pb_name,
    size_t pb_name_len,
    uint8_t format,
    nv_clip_apple_bytes_cb on_bytes,
    void* ctx);

/* Writes multiple representations simultaneously (`public.utf8-plain-text`, `public.html`,
 * `public.rtf`) into a single pasteboard item so rich editors receive HTML/RTF and plain editors
 * receive plain text. Rejects empty payloads (all `has_* == 0`) or embedded NULs. */
int32_t nv_clip_apple_write_rich(
    const uint8_t* pb_name,
    size_t pb_name_len,
    const uint8_t* plain,
    size_t plain_len,
    uint8_t has_plain,
    const uint8_t* html,
    size_t html_len,
    uint8_t has_html,
    const uint8_t* rtf,
    size_t rtf_len,
    uint8_t has_rtf);

/* Reports whether the pasteboard currently holds the requested format (`*out_has = 0` or `1`). */
int32_t nv_clip_apple_has_format(
    const uint8_t* pb_name,
    size_t pb_name_len,
    uint8_t format,
    uint8_t* out_has);

/* Reads PNG bytes from the pasteboard (`NSPasteboardTypePNG` / `public.png`). */
int32_t nv_clip_apple_read_image_png(
    const uint8_t* pb_name,
    size_t pb_name_len,
    nv_clip_apple_bytes_cb on_bytes,
    void* ctx);

/* Writes validated PNG bytes (8-byte PNG signature, <= 64 MiB) to the pasteboard. */
int32_t nv_clip_apple_write_image_png(
    const uint8_t* pb_name,
    size_t pb_name_len,
    const uint8_t* png,
    size_t png_len);

/* Reads file paths as NUL-terminated UTF-8 entries (`path1\0path2\0`) from file URLs. */
int32_t nv_clip_apple_read_files(
    const uint8_t* pb_name,
    size_t pb_name_len,
    nv_clip_apple_bytes_cb on_bytes,
    void* ctx);

/* Writes NUL-terminated UTF-8 paths / `file://` URIs as file URLs onto the pasteboard. */
int32_t nv_clip_apple_write_files(
    const uint8_t* pb_name,
    size_t pb_name_len,
    const uint8_t* nul_paths,
    size_t total_len);

/* Clears the general or named pasteboard (`clearContents` on macOS, `items = @[]` on iOS). */
int32_t nv_clip_apple_clear(const uint8_t* pb_name, size_t pb_name_len);

/* Releases a named pasteboard globally on macOS (`releaseGlobally`). No-op on iOS or empty name. */
void nv_clip_apple_release_named(const uint8_t* pb_name, size_t pb_name_len);

#ifdef __cplusplus
}
#endif

#endif /* NV_CLIPBOARD_APPLE_CORE_H */
