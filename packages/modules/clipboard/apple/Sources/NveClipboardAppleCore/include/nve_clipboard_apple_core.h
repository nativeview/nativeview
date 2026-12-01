/* Canonical Apple (macOS NSPasteboard / iOS & visionOS UIPasteboard) C-ABI clipboard core.
 * Compiled identically by SwiftPM (`NveClipboardAppleCore`), CMake (`nve_clipboard_apple`),
 * `hosts/ios-shell/run-simulator.sh`, and Cargo (`nve-clipboard` `build.rs`). */
#ifndef NVE_CLIPBOARD_APPLE_CORE_H
#define NVE_CLIPBOARD_APPLE_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NveModStatus` (`NVE_MOD_*` in nve_abi.generated.h). */
#define NVE_CLIP_APPLE_OK 0
#define NVE_CLIP_APPLE_OK_NONE 1
#define NVE_CLIP_APPLE_UNSUPPORTED -2
#define NVE_CLIP_APPLE_INVALID_ARG -4
#define NVE_CLIP_APPLE_IO_ERROR -7
#define NVE_CLIP_APPLE_INTERNAL_ERROR -8
#define NVE_CLIP_APPLE_CODEC -11

/* Cargo builds rename symbols so static Rust + Swift/ObjC host linkage can never collide. */
#ifdef NVE_CLIP_APPLE_RUST_BUILD
#define nve_clip_apple_read_text nve_clip_apple_rs_read_text
#define nve_clip_apple_write_text nve_clip_apple_rs_write_text
#define nve_clip_apple_has_text nve_clip_apple_rs_has_text
#define nve_clip_apple_clear nve_clip_apple_rs_clear
#define nve_clip_apple_release_named nve_clip_apple_rs_release_named
#endif

/* Invoked synchronously while UTF-8 bytes remain valid (`ptr` is non-NULL; `len` may be 0). */
typedef void (*nve_clip_apple_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Reads UTF-8 text from the general pasteboard (`pb_name == NULL || pb_name_len == 0`) or a
 * named pasteboard. Returns `NVE_CLIP_APPLE_OK` after calling `on_bytes`, or
 * `NVE_CLIP_APPLE_OK_NONE` when no string is present. Preserves full UTF-8 without NUL truncation. */
int32_t nve_clip_apple_read_text(
    const uint8_t* pb_name,
    size_t pb_name_len,
    nve_clip_apple_bytes_cb on_bytes,
    void* ctx);

/* Writes UTF-8 text into the general or named pasteboard. Rejects embedded NUL bytes and
 * ill-formed UTF-8 with `NVE_CLIP_APPLE_INVALID_ARG`. */
int32_t nve_clip_apple_write_text(
    const uint8_t* pb_name,
    size_t pb_name_len,
    const uint8_t* text,
    size_t text_len);

/* Reports whether the pasteboard holds text (`*out_has = 0` or `1`).
 * - macOS: checks `NSString.length > 0` inside `@autoreleasepool` without copying UTF-8 bytes.
 * - iOS/visionOS: checks `pb.hasStrings` ONLY (never reads `pb.string`, avoiding paste prompts). */
int32_t nve_clip_apple_has_text(
    const uint8_t* pb_name,
    size_t pb_name_len,
    uint8_t* out_has);

/* Clears the general or named pasteboard (`clearContents` on macOS, `items = @[]` on iOS). */
int32_t nve_clip_apple_clear(const uint8_t* pb_name, size_t pb_name_len);

/* Releases a named pasteboard globally on macOS (`releaseGlobally`). No-op on iOS or empty name. */
void nve_clip_apple_release_named(const uint8_t* pb_name, size_t pb_name_len);

#ifdef __cplusplus
}
#endif

#endif /* NVE_CLIPBOARD_APPLE_CORE_H */
