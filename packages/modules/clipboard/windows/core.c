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

int32_t nv_clip_win_encode_utf16(
    const uint8_t* utf8,
    size_t utf8_len,
    uint16_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  if (out_len == NULL || (utf8 == NULL && utf8_len > 0u)) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  size_t units = 0u;
  size_t i = 0u;
  while (i < utf8_len) {
    const uint8_t b0 = utf8[i];
    if (b0 == 0u) {
      return NV_CLIP_WIN_INVALID_ARG;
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
        return NV_CLIP_WIN_INVALID_ARG;
      }
      if (need > utf8_len - i - 1u) {
        return NV_CLIP_WIN_INVALID_ARG;
      }
      const uint8_t b1 = utf8[i + 1u];
      if (b1 < lo || b1 > hi) {
        return NV_CLIP_WIN_INVALID_ARG;
      }
      cp = (cp << 6u) | (uint32_t)(b1 & 0x3Fu);
      for (size_t k = 2u; k <= need; ++k) {
        const uint8_t bk = utf8[i + k];
        if ((bk & 0xC0u) != 0x80u) {
          return NV_CLIP_WIN_INVALID_ARG;
        }
        cp = (cp << 6u) | (uint32_t)(bk & 0x3Fu);
      }
      i += need + 1u;
    }

    if (cp >= 0x10000u) {
      const uint32_t v = cp - 0x10000u;
      if (out_buf != NULL) {
        if (units + 2u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        out_buf[units] = (uint16_t)(0xD800u + (v >> 10u));
        out_buf[units + 1u] = (uint16_t)(0xDC00u + (v & 0x3FFu));
      }
      units += 2u;
    } else {
      if (out_buf != NULL) {
        if (units + 1u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        out_buf[units] = (uint16_t)cp;
      }
      units += 1u;
    }
  }

  if (out_buf != NULL) {
    if (units + 1u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
    out_buf[units] = 0u;
  }
  *out_len = units + 1u;
  return NV_CLIP_WIN_OK;
}

int32_t nv_clip_win_decode_utf16(
    const uint16_t* wide,
    size_t wide_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  if (out_len == NULL || (wide == NULL && wide_len > 0u)) {
    return NV_CLIP_WIN_INVALID_ARG;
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
        return NV_CLIP_WIN_CODEC;
      }
      cp = 0x10000u + ((cp - 0xD800u) << 10u) + ((uint32_t)wide[i + 1u] - 0xDC00u);
      ++i;
    } else if (cp >= 0xDC00u && cp <= 0xDFFFu) {
      return NV_CLIP_WIN_CODEC;
    }

    if (cp < 0x80u) {
      if (out_buf != NULL) {
        if (bytes + 1u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)cp;
      }
      bytes += 1u;
    } else if (cp < 0x800u) {
      if (out_buf != NULL) {
        if (bytes + 2u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)(0xC0u | (cp >> 6u));
        out_buf[bytes + 1u] = (uint8_t)(0x80u | (cp & 0x3Fu));
      }
      bytes += 2u;
    } else if (cp < 0x10000u) {
      if (out_buf != NULL) {
        if (bytes + 3u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)(0xE0u | (cp >> 12u));
        out_buf[bytes + 1u] = (uint8_t)(0x80u | ((cp >> 6u) & 0x3Fu));
        out_buf[bytes + 2u] = (uint8_t)(0x80u | (cp & 0x3Fu));
      }
      bytes += 3u;
    } else {
      if (out_buf != NULL) {
        if (bytes + 4u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        out_buf[bytes] = (uint8_t)(0xF0u | (cp >> 18u));
        out_buf[bytes + 1u] = (uint8_t)(0x80u | ((cp >> 12u) & 0x3Fu));
        out_buf[bytes + 2u] = (uint8_t)(0x80u | ((cp >> 6u) & 0x3Fu));
        out_buf[bytes + 3u] = (uint8_t)(0x80u | (cp & 0x3Fu));
      }
      bytes += 4u;
    }
  }

  *out_len = bytes;
  return NV_CLIP_WIN_OK;
}

static int32_t validate_utf8_no_nul(const uint8_t* utf8, size_t utf8_len) {
  size_t needed = 0u;
  return nv_clip_win_encode_utf16(utf8, utf8_len, NULL, 0u, &needed);
}

static const uint8_t* find_bytes(
    const uint8_t* hay,
    size_t hay_len,
    const char* needle,
    size_t needle_len) {
  if (needle_len == 0u || hay_len < needle_len) return NULL;
  for (size_t i = 0u; i + needle_len <= hay_len; ++i) {
    if (memcmp(hay + i, needle, needle_len) == 0) return hay + i;
  }
  return NULL;
}

int32_t nv_clip_win_encode_cf_html(
    const uint8_t* html,
    size_t html_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  if (out_len == NULL || (html == NULL && html_len > 0u)) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  const int32_t valid = validate_utf8_no_nul(html, html_len);
  if (valid != NV_CLIP_WIN_OK) return valid;

  static const char kStartMarker[] = "<!--StartFragment-->";
  static const char kEndMarker[] = "<!--EndFragment-->";
  static const char kPrefix[] = "<html>\r\n<body>\r\n<!--StartFragment-->";
  static const char kSuffix[] = "<!--EndFragment-->\r\n</body>\r\n</html>";
  const size_t kHeaderLen = 105u;
  const size_t kStartMarkerLen = sizeof(kStartMarker) - 1u;
  const size_t kEndMarkerLen = sizeof(kEndMarker) - 1u;
  const size_t kPrefixLen = sizeof(kPrefix) - 1u;
  const size_t kSuffixLen = sizeof(kSuffix) - 1u;

  int has_markers = 0;
  size_t frag_start = 0u;
  size_t frag_end = 0u;
  if (html != NULL && html_len > 0u) {
    const uint8_t* sm = find_bytes(html, html_len, kStartMarker, kStartMarkerLen);
    if (sm != NULL) {
      const size_t after_sm = (size_t)(sm - html) + kStartMarkerLen;
      const uint8_t* em = find_bytes(html + after_sm, html_len - after_sm, kEndMarker, kEndMarkerLen);
      if (em != NULL) {
        has_markers = 1;
        frag_start = after_sm;
        frag_end = (size_t)(em - html);
      }
    }
  }

  const size_t start_html = kHeaderLen;
  const size_t start_fragment = has_markers ? (start_html + frag_start) : (start_html + kPrefixLen);
  const size_t end_fragment = has_markers ? (start_html + frag_end) : (start_fragment + html_len);
  const size_t end_html = has_markers ? (start_html + html_len) : (end_fragment + kSuffixLen);
  const size_t total_with_nul = end_html + 1u;

  if (out_buf == NULL) {
    *out_len = total_with_nul;
    return NV_CLIP_WIN_OK;
  }
  if (out_cap < total_with_nul) {
    return NV_CLIP_WIN_INVALID_ARG;
  }

  char hdr[128];
  const int hdr_n = snprintf(
      hdr,
      sizeof(hdr),
      "Version:0.9\r\nStartHTML:%010zu\r\nEndHTML:%010zu\r\nStartFragment:%010zu\r\nEndFragment:%010zu\r\n",
      start_html,
      end_html,
      start_fragment,
      end_fragment);
  if (hdr_n != (int)kHeaderLen) {
    return NV_CLIP_WIN_INTERNAL_ERROR;
  }

  size_t pos = 0u;
  memcpy(out_buf + pos, hdr, kHeaderLen);
  pos += kHeaderLen;
  if (!has_markers) {
    memcpy(out_buf + pos, kPrefix, kPrefixLen);
    pos += kPrefixLen;
  }
  if (html_len > 0u) {
    memcpy(out_buf + pos, html, html_len);
    pos += html_len;
  }
  if (!has_markers) {
    memcpy(out_buf + pos, kSuffix, kSuffixLen);
    pos += kSuffixLen;
  }
  out_buf[pos] = 0u;
  *out_len = total_with_nul;
  return NV_CLIP_WIN_OK;
}

static int parse_cf_header_offset(
    const uint8_t* data,
    size_t len,
    const char* key,
    size_t* out_val) {
  const size_t key_len = strlen(key);
  size_t i = 0u;
  while (i < len) {
    size_t line_end = i;
    while (line_end < len && data[line_end] != '\n') ++line_end;
    size_t trimmed_end = line_end;
    if (trimmed_end > i && data[trimmed_end - 1u] == '\r') --trimmed_end;
    if (trimmed_end == i || data[i] == '<') break;
    if (trimmed_end > i + key_len && memcmp(data + i, key, key_len) == 0) {
      size_t p = i + key_len;
      while (p < trimmed_end && data[p] == ' ') ++p;
      if (p >= trimmed_end || data[p] < '0' || data[p] > '9') return 0;
      size_t val = 0u;
      while (p < trimmed_end && data[p] >= '0' && data[p] <= '9') {
        const size_t d = (size_t)(data[p] - '0');
        if (val > (SIZE_MAX - d) / 10u) return 0;
        val = val * 10u + d;
        ++p;
      }
      *out_val = val;
      return 1;
    }
    i = (line_end < len) ? (line_end + 1u) : len;
  }
  return 0;
}

int32_t nv_clip_win_decode_cf_html(
    const uint8_t* cf_html,
    size_t cf_html_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  if (out_len == NULL || (cf_html == NULL && cf_html_len > 0u)) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  size_t len = 0u;
  while (len < cf_html_len && cf_html[len] != 0u) ++len;
  if (len == 0u) {
    *out_len = 0u;
    return NV_CLIP_WIN_OK;
  }
  if (validate_utf8_no_nul(cf_html, len) != NV_CLIP_WIN_OK) {
    return NV_CLIP_WIN_CODEC;
  }

  size_t sf = 0u;
  size_t ef = 0u;
  size_t slice_start = 0u;
  size_t slice_end = len;
  if (parse_cf_header_offset(cf_html, len, "StartFragment:", &sf) &&
      parse_cf_header_offset(cf_html, len, "EndFragment:", &ef)) {
    if (sf > ef || ef > len) return NV_CLIP_WIN_CODEC;
    slice_start = sf;
    slice_end = ef;
  } else {
    static const char kStartMarker[] = "<!--StartFragment-->";
    static const char kEndMarker[] = "<!--EndFragment-->";
    const size_t sm_len = sizeof(kStartMarker) - 1u;
    const size_t em_len = sizeof(kEndMarker) - 1u;
    const uint8_t* sm = find_bytes(cf_html, len, kStartMarker, sm_len);
    const uint8_t* em = sm != NULL
        ? find_bytes(sm + sm_len, len - (size_t)(sm - cf_html) - sm_len, kEndMarker, em_len)
        : NULL;
    if (sm != NULL && em != NULL) {
      slice_start = (size_t)(sm - cf_html) + sm_len;
      slice_end = (size_t)(em - cf_html);
    } else if (parse_cf_header_offset(cf_html, len, "StartHTML:", &sf) &&
               parse_cf_header_offset(cf_html, len, "EndHTML:", &ef)) {
      if (sf > ef || ef > len) return NV_CLIP_WIN_CODEC;
      slice_start = sf;
      slice_end = ef;
    }
  }

  const size_t frag_len = slice_end - slice_start;
  if (validate_utf8_no_nul(cf_html + slice_start, frag_len) != NV_CLIP_WIN_OK) {
    return NV_CLIP_WIN_CODEC;
  }
  if (out_buf != NULL) {
    if (out_cap < frag_len) return NV_CLIP_WIN_INVALID_ARG;
    if (frag_len > 0u) memcpy(out_buf, cf_html + slice_start, frag_len);
  }
  *out_len = frag_len;
  return NV_CLIP_WIN_OK;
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
