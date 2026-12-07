#include "core.h"

#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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

int32_t nv_clip_win_validate_utf8_no_nul(const uint8_t* utf8, size_t utf8_len) {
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
  const int32_t valid = nv_clip_win_validate_utf8_no_nul(html, html_len);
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
  if (nv_clip_win_validate_utf8_no_nul(cf_html, len) != NV_CLIP_WIN_OK) {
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
  if (nv_clip_win_validate_utf8_no_nul(cf_html + slice_start, frag_len) != NV_CLIP_WIN_OK) {
    return NV_CLIP_WIN_CODEC;
  }
  if (out_buf != NULL) {
    if (out_cap < frag_len) return NV_CLIP_WIN_INVALID_ARG;
    if (frag_len > 0u) memcpy(out_buf, cf_html + slice_start, frag_len);
  }
  *out_len = frag_len;
  return NV_CLIP_WIN_OK;
}

int32_t nv_clip_win_validate_png(const uint8_t* png, size_t png_len) {
  if (png == NULL || png_len < (size_t)NV_CLIPBOARD_PNG_SIGNATURE_COUNT ||
      png_len > (size_t)NV_CLIPBOARD_MAX_IMAGE_PNG_BYTES) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  return memcmp(png, NV_CLIPBOARD_PNG_SIGNATURE, (size_t)NV_CLIPBOARD_PNG_SIGNATURE_COUNT) == 0
             ? NV_CLIP_WIN_OK
             : NV_CLIP_WIN_INVALID_ARG;
}

static uint32_t read_le32(const uint8_t* src) {
  return (uint32_t)src[0] | ((uint32_t)src[1] << 8u) | ((uint32_t)src[2] << 16u) |
         ((uint32_t)src[3] << 24u);
}

static uint16_t read_le16(const uint8_t* src) {
  return (uint16_t)((uint16_t)src[0] | ((uint16_t)src[1] << 8u));
}

int32_t nv_clip_win_encode_hdrop(
    const uint8_t* nul_paths,
    size_t total_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  enum { kDropFilesHeaderBytes = 20u };
  if (out_len == NULL || nul_paths == NULL || total_len == 0u) {
    return NV_CLIP_WIN_INVALID_ARG;
  }

  size_t total_units = 0u;
  size_t count = 0u;
  size_t i = 0u;
  while (i < total_len) {
    const uint8_t* nul = (const uint8_t*)memchr(nul_paths + i, 0, total_len - i);
    const size_t end = (nul != NULL) ? (size_t)(nul - nul_paths) : total_len;
    const size_t seg_len = end - i;
    if (seg_len == 0u || count >= NV_CLIP_WIN_MAX_FILE_LIST_COUNT) {
      return NV_CLIP_WIN_INVALID_ARG;
    }
    size_t seg_units = 0u;
    const int32_t st = nv_clip_win_encode_utf16(nul_paths + i, seg_len, NULL, 0u, &seg_units);
    if (st != NV_CLIP_WIN_OK) return st;
    if (seg_units > (SIZE_MAX / 2u) - (kDropFilesHeaderBytes / 2u) - total_units - 1u) {
      return NV_CLIP_WIN_INVALID_ARG;
    }
    total_units += seg_units;
    ++count;
    i = (end < total_len) ? (end + 1u) : total_len;
  }
  if (count == 0u) return NV_CLIP_WIN_INVALID_ARG;

  /* 20-byte DROPFILES header + UTF-16LE NUL-terminated entries + trailing extra NUL unit. */
  const size_t needed_bytes = kDropFilesHeaderBytes + (total_units + 1u) * 2u;
  if (out_buf == NULL) {
    *out_len = needed_bytes;
    return NV_CLIP_WIN_OK;
  }
  if (out_cap < needed_bytes) {
    return NV_CLIP_WIN_INVALID_ARG;
  }

  memset(out_buf, 0, kDropFilesHeaderBytes);
  out_buf[0] = (uint8_t)kDropFilesHeaderBytes; /* pFiles = 20 (little-endian u32) */
  out_buf[16] = 1u;                            /* fWide = TRUE (little-endian u32) */

  size_t byte_pos = kDropFilesHeaderBytes;
  uint16_t stack_wide[512];
  i = 0u;
  while (i < total_len) {
    const uint8_t* nul = (const uint8_t*)memchr(nul_paths + i, 0, total_len - i);
    const size_t end = (nul != NULL) ? (size_t)(nul - nul_paths) : total_len;
    const size_t seg_len = end - i;
    size_t seg_units = 0u;
    int32_t st = nv_clip_win_encode_utf16(nul_paths + i, seg_len, NULL, 0u, &seg_units);
    if (st != NV_CLIP_WIN_OK) return st;

    uint16_t* wide = stack_wide;
    uint16_t* heap_wide = NULL;
    if (seg_units > (sizeof(stack_wide) / sizeof(stack_wide[0]))) {
      heap_wide = (uint16_t*)malloc(seg_units * sizeof(uint16_t));
      if (heap_wide == NULL) return NV_CLIP_WIN_INTERNAL_ERROR;
      wide = heap_wide;
    }
    size_t written = 0u;
    st = nv_clip_win_encode_utf16(nul_paths + i, seg_len, wide, seg_units, &written);
    if (st != NV_CLIP_WIN_OK) {
      free(heap_wide);
      return st;
    }
    for (size_t u = 0u; u < written; ++u) {
      out_buf[byte_pos] = (uint8_t)(wide[u] & 0xFFu);
      out_buf[byte_pos + 1u] = (uint8_t)((wide[u] >> 8u) & 0xFFu);
      byte_pos += 2u;
    }
    free(heap_wide);
    i = (end < total_len) ? (end + 1u) : total_len;
  }
  out_buf[byte_pos] = 0u;
  out_buf[byte_pos + 1u] = 0u;
  byte_pos += 2u;
  *out_len = byte_pos;
  return NV_CLIP_WIN_OK;
}

int32_t nv_clip_win_decode_hdrop(
    const uint8_t* hdrop,
    size_t hdrop_len,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len) {
  enum { kDropFilesHeaderBytes = 20u };
  if (out_len == NULL || (hdrop == NULL && hdrop_len > 0u)) {
    return NV_CLIP_WIN_INVALID_ARG;
  }
  if (hdrop_len < kDropFilesHeaderBytes) {
    return NV_CLIP_WIN_CODEC;
  }
  const uint32_t p_files = read_le32(hdrop + 0u);
  const uint32_t f_wide = read_le32(hdrop + 16u);
  if (p_files < kDropFilesHeaderBytes || (size_t)p_files > hdrop_len) {
    return NV_CLIP_WIN_CODEC;
  }

  size_t total_out = 0u;
  size_t count = 0u;
  if (f_wide != 0u) {
    const size_t avail_units = (hdrop_len - (size_t)p_files) / 2u;
    size_t u = 0u;
    uint16_t stack_wide[512];
    while (u < avail_units) {
      size_t end_u = u;
      while (end_u < avail_units && read_le16(hdrop + (size_t)p_files + end_u * 2u) != 0u) {
        ++end_u;
      }
      const size_t seg_units = end_u - u;
      if (seg_units == 0u) break; /* Double-NUL terminator */
      if (++count > NV_CLIP_WIN_MAX_FILE_LIST_COUNT) return NV_CLIP_WIN_CODEC;

      uint16_t* wide = stack_wide;
      uint16_t* heap_wide = NULL;
      if (seg_units > (sizeof(stack_wide) / sizeof(stack_wide[0]))) {
        heap_wide = (uint16_t*)malloc(seg_units * sizeof(uint16_t));
        if (heap_wide == NULL) return NV_CLIP_WIN_INTERNAL_ERROR;
        wide = heap_wide;
      }
      for (size_t k = 0u; k < seg_units; ++k) {
        wide[k] = read_le16(hdrop + (size_t)p_files + (u + k) * 2u);
      }
      size_t utf8_len = 0u;
      int32_t st = nv_clip_win_decode_utf16(wide, seg_units, NULL, 0u, &utf8_len);
      if (st != NV_CLIP_WIN_OK) {
        free(heap_wide);
        return NV_CLIP_WIN_CODEC;
      }
      if (out_buf != NULL) {
        if (total_out + utf8_len + 1u > out_cap) {
          free(heap_wide);
          return NV_CLIP_WIN_INVALID_ARG;
        }
        size_t written = 0u;
        st = nv_clip_win_decode_utf16(wide, seg_units, out_buf + total_out, utf8_len, &written);
        if (st != NV_CLIP_WIN_OK) {
          free(heap_wide);
          return NV_CLIP_WIN_CODEC;
        }
        out_buf[total_out + written] = 0u;
      }
      free(heap_wide);
      total_out += utf8_len + 1u;
      u = (end_u < avail_units) ? (end_u + 1u) : avail_units;
    }
  } else {
    size_t pos = (size_t)p_files;
    while (pos < hdrop_len) {
      size_t end = pos;
      while (end < hdrop_len && hdrop[end] != 0u) ++end;
      const size_t seg_len = end - pos;
      if (seg_len == 0u) break;
      if (++count > NV_CLIP_WIN_MAX_FILE_LIST_COUNT) return NV_CLIP_WIN_CODEC;
      if (nv_clip_win_validate_utf8_no_nul(hdrop + pos, seg_len) != NV_CLIP_WIN_OK) {
        return NV_CLIP_WIN_CODEC;
      }
      if (out_buf != NULL) {
        if (total_out + seg_len + 1u > out_cap) return NV_CLIP_WIN_INVALID_ARG;
        memcpy(out_buf + total_out, hdrop + pos, seg_len);
        out_buf[total_out + seg_len] = 0u;
      }
      total_out += seg_len + 1u;
      pos = (end < hdrop_len) ? (end + 1u) : hdrop_len;
    }
  }

  *out_len = total_out;
  return NV_CLIP_WIN_OK;
}
