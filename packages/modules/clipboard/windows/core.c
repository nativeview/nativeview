#include "core.h"

#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

static int32_t validate_utf8_no_nul(const uint8_t* utf8, size_t utf8_len) {
  size_t needed = 0u;
  return nv_clip_win_encode_utf16(utf8, utf8_len, NULL, 0u, &needed);
}

#if defined(_WIN32)

static int open_clipboard_retry(HWND owner) {
  enum { kOpenAttempts = 10 };
  const DWORD kRetryDelayMs = 5u;
  for (int i = 0; i < kOpenAttempts; ++i) {
    if (OpenClipboard(owner) != FALSE) {
      return 1;
    }
    Sleep(kRetryDelayMs);
  }
  return 0;
}

int32_t nv_clip_win_read_text(
    void* owner_hwnd,
    nv_clip_win_bytes_cb on_bytes,
    void* ctx) {
  if (on_bytes == NULL) return NV_CLIP_WIN_INVALID_ARG;
  if (IsClipboardFormatAvailable(CF_UNICODETEXT) == FALSE) {
    return NV_CLIP_WIN_OK_NONE;
  }
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    return NV_CLIP_WIN_IO_ERROR;
  }

  HANDLE handle = GetClipboardData(CF_UNICODETEXT);
  if (handle == NULL) {
    CloseClipboard();
    return NV_CLIP_WIN_OK_NONE;
  }
  const SIZE_T byte_size = GlobalSize(handle);
  if (byte_size < sizeof(uint16_t)) {
    CloseClipboard();
    return NV_CLIP_WIN_OK_NONE;
  }
  const uint16_t* wide = (const uint16_t*)GlobalLock((HGLOBAL)handle);
  if (wide == NULL) {
    CloseClipboard();
    return NV_CLIP_WIN_IO_ERROR;
  }

  const size_t code_units = (size_t)(byte_size / sizeof(uint16_t));
  size_t utf8_len = 0u;
  int32_t st = nv_clip_win_decode_utf16(wide, code_units, NULL, 0u, &utf8_len);
  if (st != NV_CLIP_WIN_OK) {
    GlobalUnlock((HGLOBAL)handle);
    CloseClipboard();
    return st;
  }

  uint8_t stack_buf[4096];
  uint8_t* buf = stack_buf;
  uint8_t* heap_buf = NULL;
  if (utf8_len > sizeof(stack_buf)) {
    heap_buf = (uint8_t*)malloc(utf8_len);
    if (heap_buf == NULL) {
      GlobalUnlock((HGLOBAL)handle);
      CloseClipboard();
      return NV_CLIP_WIN_INTERNAL_ERROR;
    }
    buf = heap_buf;
  }

  size_t written = 0u;
  st = nv_clip_win_decode_utf16(wide, code_units, buf, utf8_len, &written);
  GlobalUnlock((HGLOBAL)handle);
  CloseClipboard();
  if (st != NV_CLIP_WIN_OK) {
    free(heap_buf);
    return st;
  }

  static const uint8_t kEmpty = 0u;
  on_bytes(ctx, written > 0u ? buf : &kEmpty, written);
  free(heap_buf);
  return NV_CLIP_WIN_OK;
}

int32_t nv_clip_win_write_text(
    void* owner_hwnd,
    const uint8_t* text,
    size_t text_len) {
  size_t wide_len = 0u;
  int32_t st = nv_clip_win_encode_utf16(text, text_len, NULL, 0u, &wide_len);
  if (st != NV_CLIP_WIN_OK) {
    return st;
  }
  if (wide_len > (SIZE_MAX / sizeof(uint16_t))) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  const size_t bytes = wide_len * sizeof(uint16_t);

  HGLOBAL mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
  if (mem == NULL) {
    return NV_CLIP_WIN_IO_ERROR;
  }
  uint16_t* dst = (uint16_t*)GlobalLock(mem);
  if (dst == NULL) {
    GlobalFree(mem);
    return NV_CLIP_WIN_IO_ERROR;
  }
  size_t written = 0u;
  st = nv_clip_win_encode_utf16(text, text_len, dst, wide_len, &written);
  GlobalUnlock(mem);
  if (st != NV_CLIP_WIN_OK) {
    GlobalFree(mem);
    return st;
  }

  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    GlobalFree(mem);
    return NV_CLIP_WIN_IO_ERROR;
  }
  if (EmptyClipboard() == FALSE) {
    CloseClipboard();
    GlobalFree(mem);
    return NV_CLIP_WIN_IO_ERROR;
  }
  if (SetClipboardData(CF_UNICODETEXT, mem) == NULL) {
    CloseClipboard();
    GlobalFree(mem);
    return NV_CLIP_WIN_IO_ERROR;
  }
  /* OS owns HGLOBAL after successful SetClipboardData. */
  CloseClipboard();
  return NV_CLIP_WIN_OK;
}

int32_t nv_clip_win_has_text(void* owner_hwnd, uint8_t* out_has) {
  if (out_has == NULL) return NV_CLIP_WIN_INVALID_ARG;
  *out_has = 0u;
  if (IsClipboardFormatAvailable(CF_UNICODETEXT) == FALSE) {
    return NV_CLIP_WIN_OK;
  }
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    /* Format advertised even under transient contention. */
    *out_has = 1u;
    return NV_CLIP_WIN_OK;
  }
  HANDLE handle = GetClipboardData(CF_UNICODETEXT);
  if (handle != NULL) {
    const SIZE_T byte_size = GlobalSize(handle);
    if (byte_size >= sizeof(uint16_t)) {
      const uint16_t* wide = (const uint16_t*)GlobalLock((HGLOBAL)handle);
      if (wide != NULL) {
        *out_has = (wide[0] != 0u) ? 1u : 0u;
        GlobalUnlock((HGLOBAL)handle);
      }
    }
  }
  CloseClipboard();
  return NV_CLIP_WIN_OK;
}

int32_t nv_clip_win_clear(void* owner_hwnd) {
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    return NV_CLIP_WIN_IO_ERROR;
  }
  const BOOL emptied = EmptyClipboard();
  CloseClipboard();
  return emptied != FALSE ? NV_CLIP_WIN_OK : NV_CLIP_WIN_IO_ERROR;
}

static UINT win_html_format_id(void) {
  return RegisterClipboardFormatW(L"HTML Format");
}

static UINT win_rtf_format_id(void) {
  return RegisterClipboardFormatW(L"Rich Text Format");
}

int32_t nv_clip_win_read_format(
    void* owner_hwnd,
    uint8_t format,
    nv_clip_win_bytes_cb on_bytes,
    void* ctx) {
  if (on_bytes == NULL) return NV_CLIP_WIN_INVALID_ARG;
  if (format == NV_CLIP_WIN_FMT_PLAIN_TEXT) {
    return nv_clip_win_read_text(owner_hwnd, on_bytes, ctx);
  }
  UINT cf = 0u;
  if (format == NV_CLIP_WIN_FMT_HTML) {
    cf = win_html_format_id();
  } else if (format == NV_CLIP_WIN_FMT_RTF) {
    cf = win_rtf_format_id();
  } else {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  if (cf == 0u || IsClipboardFormatAvailable(cf) == FALSE) {
    return NV_CLIP_WIN_OK_NONE;
  }
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    return NV_CLIP_WIN_IO_ERROR;
  }
  HANDLE handle = GetClipboardData(cf);
  if (handle == NULL) {
    CloseClipboard();
    return NV_CLIP_WIN_OK_NONE;
  }
  const SIZE_T raw_size = GlobalSize(handle);
  if (raw_size == 0u) {
    CloseClipboard();
    return NV_CLIP_WIN_OK_NONE;
  }
  const uint8_t* raw = (const uint8_t*)GlobalLock((HGLOBAL)handle);
  if (raw == NULL) {
    CloseClipboard();
    return NV_CLIP_WIN_IO_ERROR;
  }
  uint8_t* copy = (uint8_t*)malloc((size_t)raw_size);
  if (copy == NULL) {
    GlobalUnlock((HGLOBAL)handle);
    CloseClipboard();
    return NV_CLIP_WIN_INTERNAL_ERROR;
  }
  memcpy(copy, raw, (size_t)raw_size);
  GlobalUnlock((HGLOBAL)handle);
  CloseClipboard();

  static const uint8_t kEmpty = 0u;
  if (format == NV_CLIP_WIN_FMT_HTML) {
    size_t out_len = 0u;
    int32_t st = nv_clip_win_decode_cf_html(copy, (size_t)raw_size, NULL, 0u, &out_len);
    if (st != NV_CLIP_WIN_OK) {
      free(copy);
      return st;
    }
    uint8_t* decoded = out_len > 0u ? (uint8_t*)malloc(out_len) : NULL;
    if (out_len > 0u && decoded == NULL) {
      free(copy);
      return NV_CLIP_WIN_INTERNAL_ERROR;
    }
    size_t written = 0u;
    st = nv_clip_win_decode_cf_html(copy, (size_t)raw_size, decoded, out_len, &written);
    free(copy);
    if (st != NV_CLIP_WIN_OK) {
      free(decoded);
      return st;
    }
    on_bytes(ctx, written > 0u ? decoded : &kEmpty, written);
    free(decoded);
    return NV_CLIP_WIN_OK;
  }

  size_t rtf_len = 0u;
  while (rtf_len < (size_t)raw_size && copy[rtf_len] != 0u) ++rtf_len;
  on_bytes(ctx, rtf_len > 0u ? copy : &kEmpty, rtf_len);
  free(copy);
  return NV_CLIP_WIN_OK;
}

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
    uint8_t has_rtf) {
  if (!has_plain && !has_html && !has_rtf) return NV_CLIP_WIN_INVALID_ARG;
  HGLOBAL plain_mem = NULL;
  HGLOBAL html_mem = NULL;
  HGLOBAL rtf_mem = NULL;
  UINT cf_html = 0u;
  UINT cf_rtf = 0u;

  if (has_plain) {
    size_t wide_len = 0u;
    int32_t st = nv_clip_win_encode_utf16(plain, plain_len, NULL, 0u, &wide_len);
    if (st != NV_CLIP_WIN_OK) return st;
    plain_mem = GlobalAlloc(GMEM_MOVEABLE, wide_len * sizeof(uint16_t));
    if (plain_mem == NULL) return NV_CLIP_WIN_IO_ERROR;
    uint16_t* dst = (uint16_t*)GlobalLock(plain_mem);
    if (dst == NULL) {
      GlobalFree(plain_mem);
      return NV_CLIP_WIN_IO_ERROR;
    }
    size_t written = 0u;
    st = nv_clip_win_encode_utf16(plain, plain_len, dst, wide_len, &written);
    GlobalUnlock(plain_mem);
    if (st != NV_CLIP_WIN_OK) {
      GlobalFree(plain_mem);
      return st;
    }
  }

  if (has_html) {
    cf_html = win_html_format_id();
    size_t cf_len = 0u;
    int32_t st = nv_clip_win_encode_cf_html(html, html_len, NULL, 0u, &cf_len);
    if (st != NV_CLIP_WIN_OK || cf_html == 0u) {
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return st != NV_CLIP_WIN_OK ? st : NV_CLIP_WIN_IO_ERROR;
    }
    html_mem = GlobalAlloc(GMEM_MOVEABLE, cf_len);
    if (html_mem == NULL) {
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return NV_CLIP_WIN_IO_ERROR;
    }
    uint8_t* dst = (uint8_t*)GlobalLock(html_mem);
    if (dst == NULL) {
      GlobalFree(html_mem);
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return NV_CLIP_WIN_IO_ERROR;
    }
    size_t written = 0u;
    st = nv_clip_win_encode_cf_html(html, html_len, dst, cf_len, &written);
    GlobalUnlock(html_mem);
    if (st != NV_CLIP_WIN_OK) {
      GlobalFree(html_mem);
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return st;
    }
  }

  if (has_rtf) {
    cf_rtf = win_rtf_format_id();
    int32_t st = validate_utf8_no_nul(rtf, rtf_len);
    if (st != NV_CLIP_WIN_OK || cf_rtf == 0u) {
      if (html_mem != NULL) GlobalFree(html_mem);
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return st != NV_CLIP_WIN_OK ? st : NV_CLIP_WIN_IO_ERROR;
    }
    rtf_mem = GlobalAlloc(GMEM_MOVEABLE, rtf_len + 1u);
    if (rtf_mem == NULL) {
      if (html_mem != NULL) GlobalFree(html_mem);
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return NV_CLIP_WIN_IO_ERROR;
    }
    uint8_t* dst = (uint8_t*)GlobalLock(rtf_mem);
    if (dst == NULL) {
      GlobalFree(rtf_mem);
      if (html_mem != NULL) GlobalFree(html_mem);
      if (plain_mem != NULL) GlobalFree(plain_mem);
      return NV_CLIP_WIN_IO_ERROR;
    }
    if (rtf_len > 0u) memcpy(dst, rtf, rtf_len);
    dst[rtf_len] = 0u;
    GlobalUnlock(rtf_mem);
  }

  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    if (rtf_mem != NULL) GlobalFree(rtf_mem);
    if (html_mem != NULL) GlobalFree(html_mem);
    if (plain_mem != NULL) GlobalFree(plain_mem);
    return NV_CLIP_WIN_IO_ERROR;
  }
  if (EmptyClipboard() == FALSE) {
    CloseClipboard();
    if (rtf_mem != NULL) GlobalFree(rtf_mem);
    if (html_mem != NULL) GlobalFree(html_mem);
    if (plain_mem != NULL) GlobalFree(plain_mem);
    return NV_CLIP_WIN_IO_ERROR;
  }
  int ok = 1;
  if (plain_mem != NULL) {
    if (SetClipboardData(CF_UNICODETEXT, plain_mem) == NULL) {
      GlobalFree(plain_mem);
      ok = 0;
    }
  }
  if (html_mem != NULL) {
    if (ok && SetClipboardData(cf_html, html_mem) != NULL) {
      /* owned by OS */
    } else {
      GlobalFree(html_mem);
      ok = 0;
    }
  }
  if (rtf_mem != NULL) {
    if (ok && SetClipboardData(cf_rtf, rtf_mem) != NULL) {
      /* owned by OS */
    } else {
      GlobalFree(rtf_mem);
      ok = 0;
    }
  }
  CloseClipboard();
  return ok ? NV_CLIP_WIN_OK : NV_CLIP_WIN_IO_ERROR;
}

int32_t nv_clip_win_has_format(void* owner_hwnd, uint8_t format, uint8_t* out_has) {
  if (out_has == NULL) return NV_CLIP_WIN_INVALID_ARG;
  *out_has = 0u;
  if (format == NV_CLIP_WIN_FMT_PLAIN_TEXT) {
    return nv_clip_win_has_text(owner_hwnd, out_has);
  }
  UINT cf = 0u;
  if (format == NV_CLIP_WIN_FMT_HTML) {
    cf = win_html_format_id();
  } else if (format == NV_CLIP_WIN_FMT_RTF) {
    cf = win_rtf_format_id();
  } else {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  *out_has = (cf != 0u && IsClipboardFormatAvailable(cf) != FALSE) ? 1u : 0u;
  return NV_CLIP_WIN_OK;
}

#else

int32_t nv_clip_win_read_text(
    void* owner_hwnd,
    nv_clip_win_bytes_cb on_bytes,
    void* ctx) {
  (void)owner_hwnd;
  (void)ctx;
  if (on_bytes == NULL) return NV_CLIP_WIN_INVALID_ARG;
  return NV_CLIP_WIN_UNSUPPORTED;
}

int32_t nv_clip_win_write_text(
    void* owner_hwnd,
    const uint8_t* text,
    size_t text_len) {
  (void)owner_hwnd;
  size_t needed = 0u;
  const int32_t st = nv_clip_win_encode_utf16(text, text_len, NULL, 0u, &needed);
  if (st != NV_CLIP_WIN_OK) return st;
  return NV_CLIP_WIN_UNSUPPORTED;
}

int32_t nv_clip_win_has_text(void* owner_hwnd, uint8_t* out_has) {
  (void)owner_hwnd;
  if (out_has == NULL) return NV_CLIP_WIN_INVALID_ARG;
  *out_has = 0u;
  return NV_CLIP_WIN_UNSUPPORTED;
}

int32_t nv_clip_win_clear(void* owner_hwnd) {
  (void)owner_hwnd;
  return NV_CLIP_WIN_UNSUPPORTED;
}

int32_t nv_clip_win_read_format(
    void* owner_hwnd,
    uint8_t format,
    nv_clip_win_bytes_cb on_bytes,
    void* ctx) {
  (void)owner_hwnd;
  (void)ctx;
  if (on_bytes == NULL) return NV_CLIP_WIN_INVALID_ARG;
  if (format < NV_CLIP_WIN_FMT_PLAIN_TEXT || format > NV_CLIP_WIN_FMT_RTF) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  return NV_CLIP_WIN_UNSUPPORTED;
}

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
    uint8_t has_rtf) {
  (void)owner_hwnd;
  if (!has_plain && !has_html && !has_rtf) return NV_CLIP_WIN_INVALID_ARG;
  if (has_plain) {
    int32_t st = validate_utf8_no_nul(plain, plain_len);
    if (st != NV_CLIP_WIN_OK) return st;
  }
  if (has_html) {
    int32_t st = validate_utf8_no_nul(html, html_len);
    if (st != NV_CLIP_WIN_OK) return st;
  }
  if (has_rtf) {
    int32_t st = validate_utf8_no_nul(rtf, rtf_len);
    if (st != NV_CLIP_WIN_OK) return st;
  }
  return NV_CLIP_WIN_UNSUPPORTED;
}

int32_t nv_clip_win_has_format(void* owner_hwnd, uint8_t format, uint8_t* out_has) {
  (void)owner_hwnd;
  if (out_has == NULL) return NV_CLIP_WIN_INVALID_ARG;
  *out_has = 0u;
  if (format < NV_CLIP_WIN_FMT_PLAIN_TEXT || format > NV_CLIP_WIN_FMT_RTF) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  return NV_CLIP_WIN_UNSUPPORTED;
}

#endif
