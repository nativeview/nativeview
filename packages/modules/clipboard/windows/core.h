/* Canonical hardened Win32 CF_UNICODETEXT C-ABI clipboard core.
 * Compiled identically by CMake (`nv_clipboard_win`) and Cargo (`nativeview-clipboard` `build.rs`).
 * Portable UTF-8 <-> UTF-16LE codecs compile and test on every OS. */
#ifndef NV_CLIPBOARD_WIN_CORE_H
#define NV_CLIPBOARD_WIN_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Status codes match `NvModStatus` (`NV_MOD_*` in nv_abi.generated.h). */
#define NV_CLIP_WIN_OK 0
#define NV_CLIP_WIN_OK_NONE 1
#define NV_CLIP_WIN_UNSUPPORTED -2
#define NV_CLIP_WIN_INVALID_ARG -4
#define NV_CLIP_WIN_IO_ERROR -7
#define NV_CLIP_WIN_INTERNAL_ERROR -8
#define NV_CLIP_WIN_CODEC -11

/* Format tags match `ClipboardFormat` in `src/spec.rs`. */
#define NV_CLIP_WIN_FMT_PLAIN_TEXT 1u
#define NV_CLIP_WIN_FMT_HTML 2u
#define NV_CLIP_WIN_FMT_RTF 3u

/* Cargo builds rename symbols so static Rust + C++ host linkage can never collide. */
#ifdef NV_CLIP_WIN_RUST_BUILD
#define nv_clip_win_encode_utf16 nv_clip_win_rs_encode_utf16
#define nv_clip_win_decode_utf16 nv_clip_win_rs_decode_utf16
#define nv_clip_win_encode_cf_html nv_clip_win_rs_encode_cf_html
#define nv_clip_win_decode_cf_html nv_clip_win_rs_decode_cf_html
#define nv_clip_win_read_text nv_clip_win_rs_read_text
#define nv_clip_win_write_text nv_clip_win_rs_write_text
#define nv_clip_win_has_text nv_clip_win_rs_has_text
#define nv_clip_win_clear nv_clip_win_rs_clear
#define nv_clip_win_read_format nv_clip_win_rs_read_format
#define nv_clip_win_write_rich nv_clip_win_rs_write_rich
#define nv_clip_win_has_format nv_clip_win_rs_has_format
#endif

/* Invoked synchronously while decoded UTF-8 bytes remain valid (outside OpenClipboard lock). */
typedef void (*nv_clip_win_bytes_cb)(void* ctx, const uint8_t* ptr, size_t len);

/* Encodes strict UTF-8 (no embedded NUL) into NUL-terminated UTF-16LE.
 * When `out_buf == NULL`, writes required code-unit count (including trailing NUL) to `*out_len`.
 * Returns `NV_CLIP_WIN_INVALID_ARG` on embedded NUL, ill-formed UTF-8, or insufficient `out_cap`. */
int32_t nv_clip_win_encode_utf16(
    const uint8_t* utf8,
    size_t utf8_len,
    uint16_t* out_buf,
    size_t out_cap,
    size_t* out_len);

/* Decodes UTF-16LE up to the first NUL within `wide[0..wide_len)` into strict UTF-8.
 * When `out_buf == NULL`, writes required byte count to `*out_len`.
 * Returns `NV_CLIP_WIN_CODEC` on unpaired UTF-16 surrogates. */
int32_t nv_clip_win_decode_utf16(
    const uint16_t* wide,
    size_t wide_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len);

/* Encodes strict UTF-8 HTML (no embedded NUL) into NUL-terminated Windows `CF_HTML` framing.
 * When `out_buf == NULL`, writes required byte count (including trailing NUL) to `*out_len`. */
int32_t nv_clip_win_encode_cf_html(
    const uint8_t* html,
    size_t html_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len);

/* Decodes Windows `CF_HTML` bytes into the UTF-8 HTML fragment (without trailing NUL).
 * When `out_buf == NULL`, writes required byte count to `*out_len`. */
int32_t nv_clip_win_decode_cf_html(
    const uint8_t* cf_html,
    size_t cf_html_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len);

/* Reads UTF-8 text from Win32 `CF_UNICODETEXT` with retry + GlobalSize bounds check.
 * Returns `NV_CLIP_WIN_OK` after calling `on_bytes`, `NV_CLIP_WIN_OK_NONE` when absent,
 * or `NV_CLIP_WIN_UNSUPPORTED` on non-Windows hosts. */
int32_t nv_clip_win_read_text(
    void* owner_hwnd,
    nv_clip_win_bytes_cb on_bytes,
    void* ctx);

/* Writes UTF-8 text to Win32 `CF_UNICODETEXT` with retry + EmptyClipboard check.
 * Validates UTF-8 & rejects embedded NUL portably before touching Win32. */
int32_t nv_clip_win_write_text(
    void* owner_hwnd,
    const uint8_t* text,
    size_t text_len);

/* Reports whether Win32 `CF_UNICODETEXT` holds non-empty text (`*out_has = 0` or `1`). */
int32_t nv_clip_win_has_text(void* owner_hwnd, uint8_t* out_has);

/* Empties the Win32 clipboard with retry + EmptyClipboard error check. */
int32_t nv_clip_win_clear(void* owner_hwnd);

/* Reads a specific format (`PLAIN_TEXT` / `HTML` / `RTF`) from Win32 clipboard. */
int32_t nv_clip_win_read_format(
    void* owner_hwnd,
    uint8_t format,
    nv_clip_win_bytes_cb on_bytes,
    void* ctx);

/* Writes multiple representations simultaneously (`CF_UNICODETEXT`, `HTML Format`,
 * `Rich Text Format`) in one Win32 clipboard transaction. */
int32_t nv_clip_win_write_rich(
    void* owner_hwnd,
    const uint8_t* plain,
    size_t plain_len,
    uint8_t has_plain,
    const uint8_t* html,
    size_t html_len,
    uint8_t has_html,
    const uint8_t* rtf,
    size_t rtf_len,
    uint8_t has_rtf);

/* Reports whether Win32 clipboard holds the requested format (`*out_has = 0` or `1`). */
int32_t nv_clip_win_has_format(void* owner_hwnd, uint8_t format, uint8_t* out_has);

#ifdef __cplusplus
}
#endif

#endif /* NV_CLIPBOARD_WIN_CORE_H */
