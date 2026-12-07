#ifndef NV_NOTIFICATIONS_VALIDATION_H
#define NV_NOTIFICATIONS_VALIDATION_H

#if defined(__has_include) && \
    __has_include(<nv/notifications/nv_notifications_policy.generated.h>)
#include <nv/notifications/nv_notifications_policy.generated.h>
#else
#include "nv_notifications_policy.generated.h"
#endif

#include <stddef.h>
#include <stdint.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Strict RFC 3629 UTF-8 decoder: rejects overlongs, UTF-16 surrogates, and > U+10FFFF. */
static inline int nv_notif_decode_utf8_next(
    const uint8_t* ptr,
    size_t len,
    size_t* io_pos,
    uint32_t* out_cp) {
  size_t i = *io_pos;
  if (i >= len) return 0;
  uint8_t b0 = ptr[i];
  if (b0 < 0x80u) {
    *out_cp = (uint32_t)b0;
    *io_pos = i + 1u;
    return 1;
  }
  if ((b0 & 0xE0u) == 0xC0u) {
    if (i + 1u >= len) return 0;
    uint8_t b1 = ptr[i + 1u];
    if ((b1 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = (((uint32_t)(b0 & 0x1Fu)) << 6) | (uint32_t)(b1 & 0x3Fu);
    if (cp < 0x80u) return 0;
    *out_cp = cp;
    *io_pos = i + 2u;
    return 1;
  }
  if ((b0 & 0xF0u) == 0xE0u) {
    if (i + 2u >= len) return 0;
    uint8_t b1 = ptr[i + 1u];
    uint8_t b2 = ptr[i + 2u];
    if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = (((uint32_t)(b0 & 0x0Fu)) << 12) | (((uint32_t)(b1 & 0x3Fu)) << 6) |
                  (uint32_t)(b2 & 0x3Fu);
    if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) return 0;
    *out_cp = cp;
    *io_pos = i + 3u;
    return 1;
  }
  if ((b0 & 0xF8u) == 0xF0u) {
    if (i + 3u >= len) return 0;
    uint8_t b1 = ptr[i + 1u];
    uint8_t b2 = ptr[i + 2u];
    uint8_t b3 = ptr[i + 3u];
    if ((b1 & 0xC0u) != 0x80u || (b2 & 0xC0u) != 0x80u || (b3 & 0xC0u) != 0x80u) return 0;
    uint32_t cp = (((uint32_t)(b0 & 0x07u)) << 18) | (((uint32_t)(b1 & 0x3Fu)) << 12) |
                  (((uint32_t)(b2 & 0x3Fu)) << 6) | (uint32_t)(b3 & 0x3Fu);
    if (cp < 0x10000u || cp > 0x10FFFFu) return 0;
    *out_cp = cp;
    *io_pos = i + 4u;
    return 1;
  }
  return 0;
}

static inline int nv_notif_is_ascii_control(uint8_t b) {
  return (b < 0x20u || b == 0x7Fu) ? 1 : 0;
}

static inline int nv_notif_is_body_disallowed_control(uint8_t b) {
  return ((b < 0x20u && b != (uint8_t)'\n' && b != (uint8_t)'\t') || b == 0x7Fu) ? 1 : 0;
}

static inline int nv_notif_is_unicode_control(uint32_t cp) {
  return (cp <= 0x001Fu || (cp >= 0x007Fu && cp <= 0x009Fu)) ? 1 : 0;
}

static inline int nv_notif_is_unicode_disallowed_control_or_bidi(uint32_t cp) {
  return ((cp >= 0x0080u && cp <= 0x009Fu) || cp == 0x061Cu ||
          (cp >= 0x200Eu && cp <= 0x200Fu) || (cp >= 0x2028u && cp <= 0x202Eu) ||
          (cp >= 0x2066u && cp <= 0x2069u))
             ? 1
             : 0;
}

static inline int nv_notif_is_zero_width_or_invisible(uint32_t cp) {
  return (cp == 0x00ADu || cp == 0x034Fu || cp == 0x180Eu ||
          (cp >= 0x200Bu && cp <= 0x200Du) || cp == 0x2060u || cp == 0xFEFFu)
             ? 1
             : 0;
}

/* Matches Unicode `White_Space` (identical to Rust `char::is_whitespace`). */
static inline int nv_notif_is_unicode_whitespace(uint32_t cp) {
  return ((cp >= 0x0009u && cp <= 0x000Du) || cp == 0x0020u || cp == 0x0085u || cp == 0x00A0u ||
          cp == 0x1680u || (cp >= 0x2000u && cp <= 0x200Au) || cp == 0x2028u || cp == 0x2029u ||
          cp == 0x202Fu || cp == 0x205Fu || cp == 0x3000u)
             ? 1
             : 0;
}

static inline int nv_notif_validate_identifier(
    const uint8_t* ptr,
    size_t len,
    size_t max_bytes) {
  if (ptr == NULL || len == 0u || len > max_bytes) return 0;
  size_t pos = 0u;
  while (pos < len) {
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (nv_notif_is_unicode_control(cp) || nv_notif_is_unicode_whitespace(cp) ||
        nv_notif_is_unicode_disallowed_control_or_bidi(cp) ||
        nv_notif_is_zero_width_or_invisible(cp)) {
      return 0;
    }
  }
  return 1;
}

static inline int nv_notif_validate_id(const uint8_t* ptr, size_t len) {
  return nv_notif_validate_identifier(ptr, len, (size_t)NV_MAX_NOTIFICATION_ID_BYTES);
}

static inline int nv_notif_validate_tag(const uint8_t* ptr, size_t len) {
  return nv_notif_validate_identifier(ptr, len, (size_t)NV_MAX_NOTIFICATION_TAG_BYTES);
}

static inline int nv_notif_has_visible_content(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u) return 0;
  int visible = 0;
  size_t pos = 0u;
  while (pos < len) {
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (cp == 0u) return 0;
    if (!visible && !nv_notif_is_unicode_control(cp) && !nv_notif_is_unicode_whitespace(cp) &&
        !nv_notif_is_unicode_disallowed_control_or_bidi(cp) &&
        !nv_notif_is_zero_width_or_invisible(cp)) {
      visible = 1;
    }
  }
  return visible;
}

static inline int nv_notif_validate_text(
    const uint8_t* ptr,
    size_t len,
    size_t max_bytes,
    int require_visible) {
  if (len > max_bytes) return 0;
  if (len == 0u) return require_visible ? 0 : 1;
  if (ptr == NULL) return 0;
  int visible = 0;
  size_t pos = 0u;
  while (pos < len) {
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (cp == 0u) return 0;
    if (!visible && !nv_notif_is_unicode_control(cp) && !nv_notif_is_unicode_whitespace(cp) &&
        !nv_notif_is_unicode_disallowed_control_or_bidi(cp) &&
        !nv_notif_is_zero_width_or_invisible(cp)) {
      visible = 1;
    }
  }
  return require_visible ? visible : 1;
}

/* Strips ASCII controls and disallowed Unicode controls/Bidi into `dst` (output <= `src_len`). */
static inline int nv_notif_sanitize_utf8(
    const uint8_t* src,
    size_t src_len,
    uint8_t* dst,
    size_t dst_cap,
    size_t* out_len,
    int allow_body_breaks) {
  if (out_len == NULL) return 0;
  *out_len = 0u;
  if (src_len == 0u) return 1;
  if (src == NULL || dst == NULL) return 0;
  size_t pos = 0u;
  size_t written = 0u;
  while (pos < src_len) {
    size_t start = pos;
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(src, src_len, &pos, &cp)) return 0;
    if (cp == 0u) return 0;
    int drop = 0;
    if (cp < 0x80u) {
      drop = allow_body_breaks ? nv_notif_is_body_disallowed_control((uint8_t)cp)
                               : nv_notif_is_ascii_control((uint8_t)cp);
    } else if (nv_notif_is_unicode_disallowed_control_or_bidi(cp)) {
      drop = 1;
    }
    if (!drop) {
      size_t step = pos - start;
      if (written + step > dst_cap) return 0;
      memcpy(dst + written, src + start, step);
      written += step;
    }
  }
  *out_len = written;
  return 1;
}

static inline int nv_notif_sanitize_single_line(
    const uint8_t* src,
    size_t src_len,
    uint8_t* dst,
    size_t dst_cap,
    size_t* out_len) {
  return nv_notif_sanitize_utf8(src, src_len, dst, dst_cap, out_len, 0);
}

static inline int nv_notif_sanitize_body(
    const uint8_t* src,
    size_t src_len,
    uint8_t* dst,
    size_t dst_cap,
    size_t* out_len) {
  return nv_notif_sanitize_utf8(src, src_len, dst, dst_cap, out_len, 1);
}

/* Validates all `schedule_or_show` payload fields against `NV_MAX_NOTIFICATION_*` policy caps. */
static inline int nv_notif_validate_show_fields(
    const uint8_t* id,
    size_t id_len,
    const uint8_t* title,
    size_t title_len,
    const uint8_t* body,
    size_t body_len,
    const uint8_t* subtitle,
    size_t subtitle_len,
    const uint8_t* tag,
    size_t tag_len,
    const uint8_t* const* action_ptrs,
    const size_t* action_lens,
    size_t action_count) {
  if (!nv_notif_validate_id(id, id_len)) return 0;
  if (!nv_notif_validate_text(title, title_len, (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES, 1)) {
    return 0;
  }
  if (!nv_notif_validate_text(body, body_len, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES, 0)) {
    return 0;
  }
  if (subtitle != NULL || subtitle_len > 0u) {
    if (!nv_notif_validate_text(
            subtitle, subtitle_len, (size_t)NV_MAX_NOTIFICATION_SUBTITLE_BYTES, 0)) {
      return 0;
    }
  }
  if (tag != NULL || tag_len > 0u) {
    if (!nv_notif_validate_tag(tag, tag_len)) return 0;
  }
  if (action_count > (size_t)NV_MAX_NOTIFICATION_ACTION_LABELS) return 0;
  if (action_count > 0u && (action_ptrs != NULL || action_lens != NULL)) {
    if (action_ptrs == NULL || action_lens == NULL) return 0;
    for (size_t i = 0u; i < action_count; ++i) {
      if (!nv_notif_validate_text(
              action_ptrs[i],
              action_lens[i],
              (size_t)NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES,
              1)) {
        return 0;
      }
    }
  }
  return 1;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_VALIDATION_H */
