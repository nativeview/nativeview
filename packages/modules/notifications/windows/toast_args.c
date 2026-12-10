/* Activation-argument codec and one-shot trigger resolution (portable C11).
 *
 * Wire format: `&`-separated `key=value` pairs whose values are percent-encoded (every byte
 * outside RFC 3986 unreserved `A-Za-z0-9-._~`), so no separator can appear inside a value:
 *   id=<id>[&a=<action id>&i=<action index>[&r=1]][&u=<url>](&d=<key>:<value>)*
 * `r=1` marks a text-input action. Every activation string repeats the notification's url and
 * metadata, so a body click, a button press, or a COM relaunch after a restart is self-contained. */
#if !defined(_WIN32) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif

#include "toast_xml.h"

#include <string.h>
#include <time.h>

static int is_unreserved(uint8_t c) {
  return (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
         c == '-' || c == '.' || c == '_' || c == '~';
}

static void append_lit(NvToastBuf* out, const char* s) { nv_toast_buf_append(out, s, strlen(s)); }

static void append_pct(NvToastBuf* out, NvNotificationsWinStr s) {
  static const char kHex[] = "0123456789ABCDEF";
  size_t run = 0u;
  for (size_t i = 0u; i < s.len; ++i) {
    uint8_t c = s.ptr[i];
    if (is_unreserved(c)) {
      ++run;
      continue;
    }
    nv_toast_buf_append(out, s.ptr + i - run, run);
    run = 0u;
    char enc[3];
    enc[0] = '%';
    enc[1] = kHex[c >> 4];
    enc[2] = kHex[c & 0xFu];
    nv_toast_buf_append(out, enc, 3u);
  }
  nv_toast_buf_append(out, s.ptr + s.len - run, run);
}

int nv_toast_args_encode(const NvNotificationsWinShowRequest* req, uint32_t action_index,
                         NvToastBuf* out) {
  if (req == NULL || out == NULL || req->id.len == 0u || req->id.ptr == NULL ||
      (req->data_count > 0u && req->data == NULL)) {
    return 0;
  }
  append_lit(out, "id=");
  append_pct(out, req->id);
  if (action_index != NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX) {
    if (action_index >= req->action_count || req->actions == NULL) return 0;
    const NvNotificationsWinAction* action = &req->actions[action_index];
    char idx[12];
    size_t n = 0u;
    uint32_t v = action_index;
    char rev[12];
    do {
      rev[n++] = (char)('0' + (v % 10u));
      v /= 10u;
    } while (v != 0u);
    for (size_t k = 0u; k < n; ++k) idx[k] = rev[n - 1u - k];
    append_lit(out, "&a=");
    append_pct(out, action->id);
    append_lit(out, "&i=");
    nv_toast_buf_append(out, idx, n);
    if (action->kind == NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT) append_lit(out, "&r=1");
  }
  if (req->url.len > 0u) {
    append_lit(out, "&u=");
    append_pct(out, req->url);
  }
  for (size_t i = 0u; i < req->data_count; ++i) {
    append_lit(out, "&d=");
    append_pct(out, req->data[i].key);
    append_lit(out, ":");
    append_pct(out, req->data[i].value);
  }
  return !out->failed && out->data != NULL;
}

static int hex_val(uint8_t c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

/* Percent-decodes `src` into `args->scratch`, bounded by `max_bytes`. */
static int pct_decode(NvToastArgs* args, const uint8_t* src, size_t len, size_t max_bytes,
                      NvNotificationsWinStr* out) {
  uint8_t* dst = args->scratch + args->scratch_len;
  size_t avail = sizeof(args->scratch) - args->scratch_len;
  size_t w = 0u;
  for (size_t i = 0u; i < len; ++i) {
    uint8_t c = src[i];
    if (c == '%') {
      if (i + 2u >= len) return 0;
      int hi = hex_val(src[i + 1u]);
      int lo = hex_val(src[i + 2u]);
      if (hi < 0 || lo < 0) return 0;
      c = (uint8_t)((hi << 4) | lo);
      i += 2u;
    } else if (!is_unreserved(c)) {
      return 0;
    }
    if (w >= max_bytes || w >= avail) return 0;
    dst[w++] = c;
  }
  out->ptr = dst;
  out->len = w;
  args->scratch_len += w;
  return 1;
}

static int decode_pair(NvToastArgs* out, const uint8_t* key, size_t key_len, const uint8_t* val,
                       size_t val_len, int* seen_id) {
  if (key_len == 2u && memcmp(key, "id", 2u) == 0) {
    if (*seen_id || !pct_decode(out, val, val_len, NV_MAX_NOTIFICATION_ID_BYTES, &out->id)) {
      return 0;
    }
    *seen_id = 1;
    return nv_notif_validate_id(out->id.ptr, out->id.len);
  }
  if (key_len != 1u) return 1; /* Unknown keys are ignored for forward compatibility. */
  switch (key[0]) {
    case 'a':
      if (out->action_id.len != 0u ||
          !pct_decode(out, val, val_len, NV_MAX_NOTIFICATION_ACTION_ID_BYTES, &out->action_id)) {
        return 0;
      }
      return nv_notif_validate_action_id(out->action_id.ptr, out->action_id.len);
    case 'i': {
      if (val_len == 0u || val_len > 2u) return 0;
      uint32_t idx = 0u;
      for (size_t k = 0u; k < val_len; ++k) {
        if (val[k] < '0' || val[k] > '9') return 0;
        idx = idx * 10u + (uint32_t)(val[k] - '0');
      }
      if (idx >= NV_MAX_NOTIFICATION_ACTIONS) return 0;
      out->action_index = idx;
      return 1;
    }
    case 'r':
      out->text_input = (val_len == 1u && val[0] == '1') ? 1u : 0u;
      return 1;
    case 'u':
      if (out->url.len != 0u ||
          !pct_decode(out, val, val_len, NV_MAX_NOTIFICATION_URL_BYTES, &out->url)) {
        return 0;
      }
      return nv_notif_validate_url(out->url.ptr, out->url.len);
    case 'd': {
      if (out->data_count >= NV_MAX_NOTIFICATION_DATA_ENTRIES) return 0;
      const uint8_t* colon = (const uint8_t*)memchr(val, ':', val_len);
      if (colon == NULL) return 0;
      NvNotificationsWinData* entry = &out->data[out->data_count];
      size_t klen = (size_t)(colon - val);
      if (klen == 0u ||
          !pct_decode(out, val, klen, NV_MAX_NOTIFICATION_DATA_KEY_BYTES, &entry->key) ||
          !pct_decode(out, colon + 1u, val_len - klen - 1u, NV_MAX_NOTIFICATION_DATA_VALUE_BYTES,
                      &entry->value) ||
          !nv_notif_validate_data_entry(entry->key.ptr, entry->key.len, entry->value.ptr,
                                        entry->value.len)) {
        return 0;
      }
      out->data_count += 1u;
      return 1;
    }
    default:
      return 1;
  }
}

int nv_toast_args_decode(const uint8_t* args, size_t len, NvToastArgs* out) {
  if (out == NULL) return 0;
  memset(out, 0, offsetof(NvToastArgs, scratch));
  out->action_index = NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX;
  if (args == NULL || len == 0u) return 0;
  int seen_id = 0;
  size_t pos = 0u;
  while (pos <= len) {
    const uint8_t* amp = (const uint8_t*)memchr(args + pos, '&', len - pos);
    size_t end = amp != NULL ? (size_t)(amp - args) : len;
    const uint8_t* eq = (const uint8_t*)memchr(args + pos, '=', end - pos);
    if (eq == NULL) return 0;
    size_t key_len = (size_t)(eq - (args + pos));
    if (!decode_pair(out, args + pos, key_len, eq + 1, end - pos - key_len - 1u, &seen_id)) {
      return 0;
    }
    if (amp == NULL) break;
    pos = end + 1u;
  }
  /* An action index without its id (or vice versa) is malformed. */
  if ((out->action_index == NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX) != (out->action_id.len == 0u)) {
    return 0;
  }
  return seen_id;
}

static int local_tm(time_t t, struct tm* out) {
#if defined(_WIN32)
  return localtime_s(out, &t) == 0;
#else
  return localtime_r(&t, out) != NULL;
#endif
}

/* Local wall-clock `base_day + day_offset` at `hour:minute`, DST-normalized by `mktime`. */
static int64_t local_at(const struct tm* base, int day_offset, int hour, int minute) {
  struct tm tm = *base;
  tm.tm_mday += day_offset;
  tm.tm_hour = hour;
  tm.tm_min = minute;
  tm.tm_sec = 0;
  tm.tm_isdst = -1;
  time_t t = mktime(&tm);
  return t == (time_t)-1 ? -1 : (int64_t)t * 1000;
}

int nv_toast_trigger_resolve(const NvHybridNotificationTrigger* trigger, int64_t now_ms,
                             int64_t* out_fire_ms) {
  if (trigger == NULL || out_fire_ms == NULL) return NV_TOAST_TRIGGER_INVALID;
  *out_fire_ms = now_ms;
  switch (trigger->kind) {
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_IMMEDIATE:
      return NV_TOAST_TRIGGER_NOW;
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_DELAY_SECONDS:
      if (trigger->value_i64 <= 0) return NV_TOAST_TRIGGER_INVALID;
      if (trigger->repeats) return NV_TOAST_TRIGGER_UNSUPPORTED;
      if (trigger->value_i64 > (INT64_MAX - now_ms) / 1000) return NV_TOAST_TRIGGER_INVALID;
      *out_fire_ms = now_ms + trigger->value_i64 * 1000;
      return NV_TOAST_TRIGGER_SCHEDULED;
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_UNIX_TIMESTAMP_MS:
      if (trigger->value_i64 <= 0 || trigger->repeats) return NV_TOAST_TRIGGER_INVALID;
      if (trigger->value_i64 <= now_ms) return NV_TOAST_TRIGGER_NOW;
      *out_fire_ms = trigger->value_i64;
      return NV_TOAST_TRIGGER_SCHEDULED;
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_DAILY:
    case NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY: {
      const int weekly = trigger->kind == NV_HYBRID_NOTIFICATION_TRIGGER_KIND_CALENDAR_WEEKLY;
      if (trigger->hour > 23u || trigger->minute > 59u ||
          (weekly && (trigger->weekday == 0u || trigger->weekday > 7u))) {
        return NV_TOAST_TRIGGER_INVALID;
      }
      if (trigger->repeats) return NV_TOAST_TRIGGER_UNSUPPORTED;
      struct tm base;
      if (!local_tm((time_t)(now_ms / 1000), &base)) return NV_TOAST_TRIGGER_INVALID;
      /* ISO weekday 1..7 (Mon..Sun) -> `tm_wday` 0..6 (Sun..Sat). */
      int days = weekly ? ((int)(trigger->weekday % 7u) - base.tm_wday + 7) % 7 : 0;
      int64_t fire = local_at(&base, days, trigger->hour, trigger->minute);
      if (fire >= 0 && fire <= now_ms) {
        fire = local_at(&base, days + (weekly ? 7 : 1), trigger->hour, trigger->minute);
      }
      if (fire < 0) return NV_TOAST_TRIGGER_INVALID;
      *out_fire_ms = fire;
      return NV_TOAST_TRIGGER_SCHEDULED;
    }
    default:
      return NV_TOAST_TRIGGER_INVALID;
  }
}
