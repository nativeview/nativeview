#include "nve_clipboard_win_core.h"

#include <limits.h>
#include <stdlib.h>

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

int32_t nve_clip_win_encode_utf16(
    const uint8_t* utf8,
    size_t utf8_len,
    uint16_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  if (out_len == NULL || (utf8 == NULL && utf8_len > 0u)) {
    return NVE_CLIP_WIN_INVALID_ARG;
  }
  size_t units = 0u;
  size_t i = 0u;
  while (i < utf8_len) {
    const uint8_t b0 = utf8[i];
    if (b0 == 0u) {
      return NVE_CLIP_WIN_INVALID_ARG;
    }
    uint32_t cp = 0u;
    if (b0 < 0x80u) {
      cp = b0;
      ++i;
    } else {
      size_t need = 0u;
      uint8_t lo = 0x80u;
      uint8_t hi = 0xBFu;
      if (b0 >= 0xC2u && b0 <= 0xDFu) {
        need = 1u;
        cp = (uint32_t)(b0 & 0x1Fu);
      } else if (b0 >= 0xE0u && b0 <= 0xEFu) {
        need = 2u;
        cp = (uint32_t)(b0 & 0x0Fu);
        if (b0 == 0xE0u) lo = 0xA0u;
        if (b0 == 0xEDu) hi = 0x9Fu;
      } else if (b0 >= 0xF0u && b0 <= 0xF4u) {
        need = 3u;
        cp = (uint32_t)(b0 & 0x07u);
        if (b0 == 0xF0u) lo = 0x90u;
        if (b0 == 0xF4u) hi = 0x8Fu;
      } else {
        return NVE_CLIP_WIN_INVALID_ARG;
      }
      if (need > utf8_len - i - 1u) {
        return NVE_CLIP_WIN_INVALID_ARG;
      }
      const uint8_t b1 = utf8[i + 1u];
      if (b1 < lo || b1 > hi) {
        return NVE_CLIP_WIN_INVALID_ARG;
      }
      cp = (cp << 6u) | (uint32_t)(b1 & 0x3Fu);
      for (size_t k = 2u; k <= need; ++k) {
        const uint8_t bk = utf8[i + k];
        if ((bk & 0xC0u) != 0x80u) {
          return NVE_CLIP_WIN_INVALID_ARG;
        }
        cp = (cp << 6u) | (uint32_t)(bk & 0x3Fu);
      }
      i += need + 1u;
    }

    if (cp >= 0x10000u) {
      const uint32_t v = cp - 0x10000u;
      if (out_buf != NULL) {
        if (units + 2u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
        out_buf[units] = (uint16_t)(0xD800u + (v >> 10u));
        out_buf[units + 1u] = (uint16_t)(0xDC00u + (v & 0x3FFu));
      }
      units += 2u;
    } else {
      if (out_buf != NULL) {
        if (units + 1u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
        out_buf[units] = (uint16_t)cp;
      }
      units += 1u;
    }
  }

  if (out_buf != NULL) {
    if (units + 1u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
    out_buf[units] = 0u;
  }
  *out_len = units + 1u;
  return NVE_CLIP_WIN_OK;
}

int32_t nve_clip_win_decode_utf16(
    const uint16_t* wide,
    size_t wide_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  if (out_len == NULL || (wide == NULL && wide_len > 0u)) {
    return NVE_CLIP_WIN_INVALID_ARG;
  }
  size_t len = 0u;
  while (len < wide_len && wide[len] != 0u) {
    ++len;
  }

  size_t bytes = 0u;
  for (size_t i = 0u; i < len; ++i) {
    uint32_t cp = wide[i];
    if (cp >= 0xD800u && cp <= 0xDBFFu) {
      if (i + 1u >= len || wide[i + 1u] < 0xDC00u || wide[i + 1u] > 0xDFFFu) {
        return NVE_CLIP_WIN_CODEC;
      }
      cp = 0x10000u + ((cp - 0xD800u) << 10u) + ((uint32_t)wide[i + 1u] - 0xDC00u);
      ++i;
    } else if (cp >= 0xDC00u && cp <= 0xDFFFu) {
      return NVE_CLIP_WIN_CODEC;
    }

    if (cp < 0x80u) {
      if (out_buf != NULL) {
        if (bytes + 1u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)cp;
      }
      bytes += 1u;
    } else if (cp < 0x800u) {
      if (out_buf != NULL) {
        if (bytes + 2u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)(0xC0u | (cp >> 6u));
        out_buf[bytes + 1u] = (uint8_t)(0x80u | (cp & 0x3Fu));
      }
      bytes += 2u;
    } else if (cp < 0x10000u) {
      if (out_buf != NULL) {
        if (bytes + 3u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)(0xE0u | (cp >> 12u));
        out_buf[bytes + 1u] = (uint8_t)(0x80u | ((cp >> 6u) & 0x3Fu));
        out_buf[bytes + 2u] = (uint8_t)(0x80u | (cp & 0x3Fu));
      }
      bytes += 3u;
    } else {
      if (out_buf != NULL) {
        if (bytes + 4u > out_cap) return NVE_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)(0xF0u | (cp >> 18u));
        out_buf[bytes + 1u] = (uint8_t)(0x80u | ((cp >> 12u) & 0x3Fu));
        out_buf[bytes + 2u] = (uint8_t)(0x80u | ((cp >> 6u) & 0x3Fu));
        out_buf[bytes + 3u] = (uint8_t)(0x80u | (cp & 0x3Fu));
      }
      bytes += 4u;
    }
  }

  *out_len = bytes;
  return NVE_CLIP_WIN_OK;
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

int32_t nve_clip_win_read_text(
    void* owner_hwnd,
    nve_clip_win_bytes_cb on_bytes,
    void* ctx) {
  if (on_bytes == NULL) return NVE_CLIP_WIN_INVALID_ARG;
  if (IsClipboardFormatAvailable(CF_UNICODETEXT) == FALSE) {
    return NVE_CLIP_WIN_OK_NONE;
  }
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    return NVE_CLIP_WIN_IO_ERROR;
  }

  HANDLE handle = GetClipboardData(CF_UNICODETEXT);
  if (handle == NULL) {
    CloseClipboard();
    return NVE_CLIP_WIN_OK_NONE;
  }
  const SIZE_T byte_size = GlobalSize(handle);
  if (byte_size < sizeof(uint16_t)) {
    CloseClipboard();
    return NVE_CLIP_WIN_OK_NONE;
  }
  const uint16_t* wide = (const uint16_t*)GlobalLock((HGLOBAL)handle);
  if (wide == NULL) {
    CloseClipboard();
    return NVE_CLIP_WIN_IO_ERROR;
  }

  const size_t code_units = (size_t)(byte_size / sizeof(uint16_t));
  size_t utf8_len = 0u;
  int32_t st = nve_clip_win_decode_utf16(wide, code_units, NULL, 0u, &utf8_len);
  if (st != NVE_CLIP_WIN_OK) {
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
      return NVE_CLIP_WIN_INTERNAL_ERROR;
    }
    buf = heap_buf;
  }

  size_t written = 0u;
  st = nve_clip_win_decode_utf16(wide, code_units, buf, utf8_len, &written);
  GlobalUnlock((HGLOBAL)handle);
  CloseClipboard();
  if (st != NVE_CLIP_WIN_OK) {
    free(heap_buf);
    return st;
  }

  static const uint8_t kEmpty = 0u;
  on_bytes(ctx, written > 0u ? buf : &kEmpty, written);
  free(heap_buf);
  return NVE_CLIP_WIN_OK;
}

int32_t nve_clip_win_write_text(
    void* owner_hwnd,
    const uint8_t* text,
    size_t text_len) {
  size_t wide_len = 0u;
  int32_t st = nve_clip_win_encode_utf16(text, text_len, NULL, 0u, &wide_len);
  if (st != NVE_CLIP_WIN_OK) {
    return st;
  }
  if (wide_len > (SIZE_MAX / sizeof(uint16_t))) {
    return NVE_CLIP_WIN_INVALID_ARG;
  }
  const size_t bytes = wide_len * sizeof(uint16_t);

  HGLOBAL mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
  if (mem == NULL) {
    return NVE_CLIP_WIN_IO_ERROR;
  }
  uint16_t* dst = (uint16_t*)GlobalLock(mem);
  if (dst == NULL) {
    GlobalFree(mem);
    return NVE_CLIP_WIN_IO_ERROR;
  }
  size_t written = 0u;
  st = nve_clip_win_encode_utf16(text, text_len, dst, wide_len, &written);
  GlobalUnlock(mem);
  if (st != NVE_CLIP_WIN_OK) {
    GlobalFree(mem);
    return st;
  }

  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    GlobalFree(mem);
    return NVE_CLIP_WIN_IO_ERROR;
  }
  if (EmptyClipboard() == FALSE) {
    CloseClipboard();
    GlobalFree(mem);
    return NVE_CLIP_WIN_IO_ERROR;
  }
  if (SetClipboardData(CF_UNICODETEXT, mem) == NULL) {
    CloseClipboard();
    GlobalFree(mem);
    return NVE_CLIP_WIN_IO_ERROR;
  }
  /* OS owns HGLOBAL after successful SetClipboardData. */
  CloseClipboard();
  return NVE_CLIP_WIN_OK;
}

int32_t nve_clip_win_has_text(void* owner_hwnd, uint8_t* out_has) {
  if (out_has == NULL) return NVE_CLIP_WIN_INVALID_ARG;
  *out_has = 0u;
  if (IsClipboardFormatAvailable(CF_UNICODETEXT) == FALSE) {
    return NVE_CLIP_WIN_OK;
  }
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    /* Format advertised even under transient contention. */
    *out_has = 1u;
    return NVE_CLIP_WIN_OK;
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
  return NVE_CLIP_WIN_OK;
}

int32_t nve_clip_win_clear(void* owner_hwnd) {
  if (!open_clipboard_retry((HWND)owner_hwnd)) {
    return NVE_CLIP_WIN_IO_ERROR;
  }
  const BOOL emptied = EmptyClipboard();
  CloseClipboard();
  return emptied != FALSE ? NVE_CLIP_WIN_OK : NVE_CLIP_WIN_IO_ERROR;
}

#else

int32_t nve_clip_win_read_text(
    void* owner_hwnd,
    nve_clip_win_bytes_cb on_bytes,
    void* ctx) {
  (void)owner_hwnd;
  (void)ctx;
  if (on_bytes == NULL) return NVE_CLIP_WIN_INVALID_ARG;
  return NVE_CLIP_WIN_UNSUPPORTED;
}

int32_t nve_clip_win_write_text(
    void* owner_hwnd,
    const uint8_t* text,
    size_t text_len) {
  (void)owner_hwnd;
  size_t needed = 0u;
  const int32_t st = nve_clip_win_encode_utf16(text, text_len, NULL, 0u, &needed);
  if (st != NVE_CLIP_WIN_OK) return st;
  return NVE_CLIP_WIN_UNSUPPORTED;
}

int32_t nve_clip_win_has_text(void* owner_hwnd, uint8_t* out_has) {
  (void)owner_hwnd;
  if (out_has == NULL) return NVE_CLIP_WIN_INVALID_ARG;
  *out_has = 0u;
  return NVE_CLIP_WIN_UNSUPPORTED;
}

int32_t nve_clip_win_clear(void* owner_hwnd) {
  (void)owner_hwnd;
  return NVE_CLIP_WIN_UNSUPPORTED;
}

#endif
