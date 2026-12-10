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

static inline int nv_notif_validate_channel_id(const uint8_t* ptr, size_t len) {
  return nv_notif_validate_identifier(ptr, len, (size_t)NV_MAX_NOTIFICATION_CHANNEL_ID_BYTES);
}

static inline int nv_notif_validate_action_id(const uint8_t* ptr, size_t len) {
  return nv_notif_validate_identifier(ptr, len, (size_t)NV_MAX_NOTIFICATION_ACTION_ID_BYTES);
}

/* Code points forbidden anywhere in a URI: C0/DEL/C1 controls, Bidi controls, invisible formats. */
static inline int nv_notif_is_uri_disallowed(uint32_t cp) {
  return (nv_notif_is_unicode_control(cp) || nv_notif_is_unicode_disallowed_control_or_bidi(cp) ||
          nv_notif_is_zero_width_or_invisible(cp))
             ? 1
             : 0;
}

/* ASCII case-insensitive equality of `ptr[0..len)` with the lowercase literal `lit`. */
static inline int nv_notif_ascii_ieq(const uint8_t* ptr, size_t len, const char* lit) {
  size_t lit_len = strlen(lit);
  if (len != lit_len) return 0;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t c = ptr[i];
    if (c >= (uint8_t)'A' && c <= (uint8_t)'Z') c = (uint8_t)(c + 32u);
    if (c != (uint8_t)lit[i]) return 0;
  }
  return 1;
}

/* Returns 1 when the scheme before the first ':' is `javascript`, `vbscript`, or `data`. */
static inline int nv_notif_has_forbidden_scheme(const uint8_t* ptr, size_t len) {
  const uint8_t* colon = (const uint8_t*)memchr(ptr, ':', len);
  if (colon == NULL) return 0;
  size_t scheme_len = (size_t)(colon - ptr);
  return (nv_notif_ascii_ieq(ptr, scheme_len, "javascript") ||
          nv_notif_ascii_ieq(ptr, scheme_len, "vbscript") ||
          nv_notif_ascii_ieq(ptr, scheme_len, "data"))
             ? 1
             : 0;
}

/* Shared URI policy (deep-link URLs, attachment URIs, Service Worker paths): 1..=`max_bytes`
 * strict UTF-8, no control/Bidi/invisible characters, no leading/trailing whitespace, no
 * `javascript:`/`vbscript:`/`data:` scheme, and at least one visible character. */
static inline int nv_notif_validate_uri(const uint8_t* ptr, size_t len, size_t max_bytes) {
  if (ptr == NULL || len == 0u || len > max_bytes) return 0;
  int visible = 0;
  uint32_t first = 0u;
  uint32_t last = 0u;
  size_t pos = 0u;
  while (pos < len) {
    const size_t start = pos;
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (nv_notif_is_uri_disallowed(cp)) return 0;
    if (start == 0u) first = cp;
    last = cp;
    if (!visible && !nv_notif_is_unicode_whitespace(cp)) visible = 1;
  }
  if (nv_notif_is_unicode_whitespace(first) || nv_notif_is_unicode_whitespace(last)) return 0;
  if (nv_notif_has_forbidden_scheme(ptr, len)) return 0;
  return visible;
}

static inline int nv_notif_validate_url(const uint8_t* ptr, size_t len) {
  return nv_notif_validate_uri(ptr, len, (size_t)NV_MAX_NOTIFICATION_URL_BYTES);
}

static inline int nv_notif_starts_with(const uint8_t* ptr, size_t len, const char* prefix) {
  size_t prefix_len = strlen(prefix);
  return (len >= prefix_len && memcmp(ptr, prefix, prefix_len) == 0) ? 1 : 0;
}

/* Attachment URI: `nv_notif_validate_uri` plus a `file://` / `asset://` path or `https://` host. */
static inline int nv_notif_validate_attachment_uri(const uint8_t* ptr, size_t len) {
  if (!nv_notif_validate_uri(ptr, len, (size_t)NV_MAX_NOTIFICATION_ATTACHMENT_URI_BYTES)) return 0;
  if (nv_notif_starts_with(ptr, len, "https://")) {
    const size_t start = 8u;
    size_t end = start;
    while (end < len && ptr[end] != (uint8_t)'/' && ptr[end] != (uint8_t)'?' &&
           ptr[end] != (uint8_t)'#') {
      ++end;
    }
    return nv_notif_has_visible_content(ptr + start, end - start);
  }
  size_t start = 0u;
  if (nv_notif_starts_with(ptr, len, "file://")) {
    start = 7u;
  } else if (nv_notif_starts_with(ptr, len, "asset://")) {
    start = 8u;
  } else {
    return 0;
  }
  while (start < len && ptr[start] == (uint8_t)'/') ++start;
  return nv_notif_has_visible_content(ptr + start, len - start);
}

static inline int nv_notif_validate_mime_type(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u || len > (size_t)NV_MAX_NOTIFICATION_MIME_TYPE_BYTES) return 0;
  size_t pos = 0u;
  while (pos < len) {
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (nv_notif_is_uri_disallowed(cp)) return 0;
  }
  return nv_notif_has_visible_content(ptr, len);
}

/* Mirrors Rust `validate_push_register_config`'s VAPID rule: 1..=`NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES`
 * strict UTF-8 with no control/Bidi/invisible characters and at least one visible character. */
static inline int nv_notif_validate_push_key(const uint8_t* ptr, size_t len) {
  if (ptr == NULL || len == 0u || len > (size_t)NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES) return 0;
  size_t pos = 0u;
  while (pos < len) {
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(ptr, len, &pos, &cp)) return 0;
    if (nv_notif_is_uri_disallowed(cp)) return 0;
  }
  return nv_notif_has_visible_content(ptr, len);
}

/* `NotificationTriggerKind` wire values (single-sourced in `src/spec.rs`). */
enum {
  NV_NOTIF_TRIGGER_IMMEDIATE = 0,
  NV_NOTIF_TRIGGER_DELAY_SECONDS = 1,
  NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS = 2,
  NV_NOTIF_TRIGGER_CALENDAR_DAILY = 3,
  NV_NOTIF_TRIGGER_CALENDAR_WEEKLY = 4
};

/* Mirrors Rust `validate_notification_trigger` (Apple requires repeating intervals >= 60 s). */
static inline int nv_notif_validate_trigger(
    uint8_t kind,
    int64_t value_i64,
    uint8_t hour,
    uint8_t minute,
    uint8_t weekday,
    int repeats) {
  switch (kind) {
    case NV_NOTIF_TRIGGER_IMMEDIATE:
      return 1;
    case NV_NOTIF_TRIGGER_DELAY_SECONDS:
      return (value_i64 > 0 && (!repeats || value_i64 >= 60)) ? 1 : 0;
    case NV_NOTIF_TRIGGER_UNIX_TIMESTAMP_MS:
      return (value_i64 > 0 && !repeats) ? 1 : 0;
    case NV_NOTIF_TRIGGER_CALENDAR_DAILY:
      return (hour <= 23u && minute <= 59u) ? 1 : 0;
    case NV_NOTIF_TRIGGER_CALENDAR_WEEKLY:
      return (hour <= 23u && minute <= 59u && weekday >= 1u && weekday <= 7u) ? 1 : 0;
    default:
      return 0;
  }
}

static inline int nv_notif_validate_reply(const uint8_t* ptr, size_t len) {
  return nv_notif_validate_text(ptr, len, (size_t)NV_MAX_NOTIFICATION_REPLY_BYTES, 0);
}

static inline int nv_notif_validate_data_entry(
    const uint8_t* key,
    size_t key_len,
    const uint8_t* value,
    size_t value_len) {
  return (nv_notif_validate_identifier(key, key_len, (size_t)NV_MAX_NOTIFICATION_DATA_KEY_BYTES) &&
          nv_notif_validate_text(value, value_len, (size_t)NV_MAX_NOTIFICATION_DATA_VALUE_BYTES, 0))
             ? 1
             : 0;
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
  if (action_count > (size_t)NV_MAX_NOTIFICATION_ACTIONS) return 0;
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

/* Mirrors Rust `validate_push_register_config` (`NULL` pointers mean the field is absent). */
static inline int nv_notif_validate_push_register_config(
    const uint8_t* vapid,
    size_t vapid_len,
    const uint8_t* sw_path,
    size_t sw_path_len) {
  if (vapid != NULL && !nv_notif_validate_push_key(vapid, vapid_len)) return 0;
  if (sw_path != NULL && !nv_notif_validate_uri(sw_path, sw_path_len, (size_t)NV_MAX_NOTIFICATION_URL_BYTES)) {
    return 0;
  }
  return 1;
}

/* Mirrors Rust `validate_notification_channel` (`desc` / `group` NULL when absent). */
static inline int nv_notif_validate_channel(
    const uint8_t* id,
    size_t id_len,
    const uint8_t* name,
    size_t name_len,
    const uint8_t* desc,
    size_t desc_len,
    const uint8_t* group,
    size_t group_len) {
  return nv_notif_validate_channel_id(id, id_len) &&
         nv_notif_validate_text(name, name_len, (size_t)NV_MAX_NOTIFICATION_CHANNEL_NAME_BYTES, 1) &&
         (desc == NULL || nv_notif_validate_text(desc, desc_len, (size_t)NV_MAX_NOTIFICATION_CHANNEL_DESC_BYTES, 0)) &&
         (group == NULL || nv_notif_validate_channel_id(group, group_len));
}

/* `NotificationActionKind` wire values (single-sourced in `src/spec.rs`). */
enum {
  NV_NOTIF_ACTION_BUTTON = 0,
  NV_NOTIF_ACTION_TEXT_INPUT = 1
};

/* Mirrors Rust `validate_notification_action` (`placeholder` / `submit` NULL when absent). */
static inline int nv_notif_validate_action(
    uint8_t kind,
    const uint8_t* id,
    size_t id_len,
    const uint8_t* label,
    size_t label_len,
    const uint8_t* placeholder,
    size_t placeholder_len,
    const uint8_t* submit,
    size_t submit_len) {
  const size_t cap = (size_t)NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES;
  if (kind != NV_NOTIF_ACTION_BUTTON && kind != NV_NOTIF_ACTION_TEXT_INPUT) return 0;
  if (!nv_notif_validate_action_id(id, id_len)) return 0;
  if (!nv_notif_validate_text(label, label_len, cap, 1)) return 0;
  if (placeholder != NULL && !nv_notif_validate_text(placeholder, placeholder_len, cap, 0)) return 0;
  if (submit != NULL && !nv_notif_validate_text(submit, submit_len, cap, 0)) return 0;
  if (kind == NV_NOTIF_ACTION_BUTTON && (placeholder != NULL || submit != NULL)) return 0;
  return 1;
}

/* Largest prefix of `ptr[0..len)` that is <= `max_bytes` and ends on a UTF-8 boundary. Bounds
 * OS-provided text (e.g. inline replies) to `NV_MAX_NOTIFICATION_REPLY_BYTES`. */
static inline size_t nv_notif_utf8_floor(const uint8_t* ptr, size_t len, size_t max_bytes) {
  if (len <= max_bytes) return len;
  size_t n = max_bytes;
  while (n > 0u && (ptr[n] & 0xC0u) == 0x80u) --n;
  return n;
}

#ifdef __cplusplus
}
#endif

#endif /* NV_NOTIFICATIONS_VALIDATION_H */
