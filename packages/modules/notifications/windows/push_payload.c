/* WNS raw push payload decoder (portable C11; see `push_payload.h` for the payload contract). */
#include "push_payload.h"

#include <string.h>

/* ---- strict RFC 8259 scanner over one bounded buffer ---- */

typedef struct NvJson {
  const uint8_t* s;
  size_t len;
  size_t pos;
} NvJson;

enum { NV_J_STRING, NV_J_NUMBER, NV_J_TRUE, NV_J_FALSE, NV_J_NULL, NV_J_OBJECT, NV_J_ARRAY };

/* A scanned value: string contents between the quotes, or the full span of anything else. */
typedef struct NvJsonValue {
  int kind;
  size_t start;
  size_t end;
} NvJsonValue;

static void j_ws(NvJson* j) {
  while (j->pos < j->len && (j->s[j->pos] == ' ' || j->s[j->pos] == '\t' ||
                             j->s[j->pos] == '\n' || j->s[j->pos] == '\r')) {
    j->pos += 1u;
  }
}

static int j_peek(const NvJson* j, uint8_t b) { return j->pos < j->len && j->s[j->pos] == b; }

static int j_hex4(const uint8_t* p, uint32_t* out) {
  uint32_t v = 0u;
  for (int i = 0; i < 4; ++i) {
    const uint8_t c = p[i];
    uint32_t d;
    if (c >= '0' && c <= '9') {
      d = (uint32_t)(c - '0');
    } else if (c >= 'a' && c <= 'f') {
      d = (uint32_t)(c - 'a') + 10u;
    } else if (c >= 'A' && c <= 'F') {
      d = (uint32_t)(c - 'A') + 10u;
    } else {
      return 0;
    }
    v = (v << 4) | d;
  }
  *out = v;
  return 1;
}

/* Scans a string (cursor on `"`): escapes, surrogate pairing, and strict UTF-8 are validated here,
 * so a malformed string anywhere (even in an ignored member) makes the payload plain text and
 * `j_unescape` only ever sees well-formed spans. */
static int j_string(NvJson* j, NvJsonValue* v) {
  j->pos += 1u;
  v->kind = NV_J_STRING;
  v->start = j->pos;
  while (j->pos < j->len) {
    const uint8_t b = j->s[j->pos];
    if (b == '"') {
      v->end = j->pos;
      j->pos += 1u;
      return 1;
    }
    if (b < 0x20u) return 0;
    if (b == '\\') {
      if (j->pos + 1u >= j->len) return 0;
      const uint8_t e = j->s[j->pos + 1u];
      if (e == 'u') {
        uint32_t unit = 0u;
        if (j->pos + 6u > j->len || !j_hex4(j->s + j->pos + 2u, &unit)) return 0;
        if (unit >= 0xDC00u && unit <= 0xDFFFu) return 0; /* lone low surrogate */
        if (unit >= 0xD800u && unit <= 0xDBFFu) {
          /* A high surrogate must be followed directly by an escaped low surrogate. */
          const uint8_t* next = j->s + j->pos + 6u;
          uint32_t low = 0u;
          if (j->pos + 12u > j->len || next[0] != '\\' || next[1] != 'u' ||
              !j_hex4(next + 2u, &low) || low < 0xDC00u || low > 0xDFFFu) {
            return 0;
          }
          j->pos += 6u;
        }
        j->pos += 6u;
      } else if (e == '"' || e == '\\' || e == '/' || e == 'b' || e == 'f' || e == 'n' ||
                 e == 'r' || e == 't') {
        j->pos += 2u;
      } else {
        return 0;
      }
      continue;
    }
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(j->s, j->len, &j->pos, &cp)) return 0;
  }
  return 0;
}

static size_t j_digits(NvJson* j) {
  const size_t start = j->pos;
  while (j->pos < j->len && j->s[j->pos] >= '0' && j->s[j->pos] <= '9') j->pos += 1u;
  return j->pos - start;
}

static int j_number(NvJson* j, NvJsonValue* v) {
  v->kind = NV_J_NUMBER;
  v->start = j->pos;
  if (j_peek(j, '-')) j->pos += 1u;
  if (j_peek(j, '0')) {
    j->pos += 1u;
  } else if (j_digits(j) == 0u) {
    return 0;
  }
  if (j_peek(j, '.')) {
    j->pos += 1u;
    if (j_digits(j) == 0u) return 0;
  }
  if (j_peek(j, 'e') || j_peek(j, 'E')) {
    j->pos += 1u;
    if (j_peek(j, '+') || j_peek(j, '-')) j->pos += 1u;
    if (j_digits(j) == 0u) return 0;
  }
  v->end = j->pos;
  return 1;
}

static int j_literal(NvJson* j, const char* lit, int kind, NvJsonValue* v) {
  const size_t n = strlen(lit);
  if (j->len - j->pos < n || memcmp(j->s + j->pos, lit, n) != 0) return 0;
  v->kind = kind;
  v->start = j->pos;
  j->pos += n;
  v->end = j->pos;
  return 1;
}

typedef int (*NvJsonMemberFn)(void* ctx, const NvJsonValue* key, const NvJsonValue* value);

static int j_value(NvJson* j, int depth, NvJsonValue* v);

/* Scans an object (cursor on `{`), calling `fn` per member when non-NULL. */
static int j_object(NvJson* j, int depth, NvJsonMemberFn fn, void* ctx) {
  if (depth > NV_WIN_PUSH_MAX_JSON_DEPTH) return 0;
  j->pos += 1u;
  j_ws(j);
  if (j_peek(j, '}')) {
    j->pos += 1u;
    return 1;
  }
  for (;;) {
    NvJsonValue key;
    NvJsonValue value;
    if (!j_peek(j, '"') || !j_string(j, &key)) return 0;
    j_ws(j);
    if (!j_peek(j, ':')) return 0;
    j->pos += 1u;
    j_ws(j);
    if (!j_value(j, depth + 1, &value)) return 0;
    if (fn != NULL && !fn(ctx, &key, &value)) return 0;
    j_ws(j);
    if (j_peek(j, '}')) {
      j->pos += 1u;
      return 1;
    }
    if (!j_peek(j, ',')) return 0;
    j->pos += 1u;
    j_ws(j);
  }
}

static int j_array(NvJson* j, int depth) {
  if (depth > NV_WIN_PUSH_MAX_JSON_DEPTH) return 0;
  j->pos += 1u;
  j_ws(j);
  if (j_peek(j, ']')) {
    j->pos += 1u;
    return 1;
  }
  for (;;) {
    NvJsonValue item;
    if (!j_value(j, depth + 1, &item)) return 0;
    j_ws(j);
    if (j_peek(j, ']')) {
      j->pos += 1u;
      return 1;
    }
    if (!j_peek(j, ',')) return 0;
    j->pos += 1u;
    j_ws(j);
  }
}

static int j_value(NvJson* j, int depth, NvJsonValue* v) {
  if (j->pos >= j->len) return 0;
  const size_t start = j->pos;
  int ok;
  switch (j->s[j->pos]) {
    case '"': return j_string(j, v);
    case '{':
      v->kind = NV_J_OBJECT;
      ok = j_object(j, depth, NULL, NULL);
      break;
    case '[':
      v->kind = NV_J_ARRAY;
      ok = j_array(j, depth);
      break;
    case 't': return j_literal(j, "true", NV_J_TRUE, v);
    case 'f': return j_literal(j, "false", NV_J_FALSE, v);
    case 'n': return j_literal(j, "null", NV_J_NULL, v);
    default: return j_number(j, v);
  }
  v->start = start;
  v->end = j->pos;
  return ok;
}

static size_t utf8_encode(uint32_t cp, uint8_t* out) {
  if (cp < 0x80u) {
    out[0] = (uint8_t)cp;
    return 1u;
  }
  if (cp < 0x800u) {
    out[0] = (uint8_t)(0xC0u | (cp >> 6));
    out[1] = (uint8_t)(0x80u | (cp & 0x3Fu));
    return 2u;
  }
  if (cp < 0x10000u) {
    out[0] = (uint8_t)(0xE0u | (cp >> 12));
    out[1] = (uint8_t)(0x80u | ((cp >> 6) & 0x3Fu));
    out[2] = (uint8_t)(0x80u | (cp & 0x3Fu));
    return 3u;
  }
  out[0] = (uint8_t)(0xF0u | (cp >> 18));
  out[1] = (uint8_t)(0x80u | ((cp >> 12) & 0x3Fu));
  out[2] = (uint8_t)(0x80u | ((cp >> 6) & 0x3Fu));
  out[3] = (uint8_t)(0x80u | (cp & 0x3Fu));
  return 4u;
}

/* Decodes a string span `j_string` validated into `out` (never longer than the span) and returns
 * the decoded length. `\u0000` decodes and is rejected later by the NUL-free text policies. */
static size_t j_unescape(const uint8_t* s, size_t start, size_t end, uint8_t* out) {
  size_t w = 0u;
  size_t i = start;
  while (i < end) {
    if (s[i] != '\\') {
      out[w++] = s[i++];
      continue;
    }
    const uint8_t e = s[i + 1u];
    if (e != 'u') {
      static const char kFrom[] = "\"\\/bfnrt";
      static const char kTo[] = "\"\\/\b\f\n\r\t";
      out[w++] = (uint8_t)kTo[strchr(kFrom, e) - kFrom];
      i += 2u;
      continue;
    }
    uint32_t cp = 0u;
    (void)j_hex4(s + i + 2u, &cp);
    i += 6u;
    if (cp >= 0xD800u && cp <= 0xDBFFu) {
      uint32_t low = 0u;
      (void)j_hex4(s + i + 2u, &low);
      cp = 0x10000u + ((cp - 0xD800u) << 10) + (low - 0xDC00u);
      i += 6u;
    }
    w += utf8_encode(cp, out + w);
  }
  return w;
}

/* ---- payload mapping ---- */

typedef struct NvPushDecoder {
  NvWinPushPayload* out;
  const uint8_t* src;
  int has_id;
  int has_title;
  int has_body;
  int has_url;
  int has_data_object;
} NvPushDecoder;

static NvNotifCStr arena_put(NvWinPushPayload* p, const uint8_t* bytes, size_t len) {
  NvNotifCStr s = {NULL, 0u};
  if (len == 0u || p->arena_len + len > sizeof(p->arena)) return s;
  memcpy(p->arena + p->arena_len, bytes, len);
  s.ptr = p->arena + p->arena_len;
  s.len = len;
  p->arena_len += len;
  return s;
}

/* Strips controls / Bidi (keeping body breaks when `body`), cuts at `cap` on a UTF-8 boundary,
 * and stores the text when something visible remains. */
static NvNotifCStr put_text(NvWinPushPayload* p, const uint8_t* text, size_t len, int body,
                            size_t cap) {
  NvNotifCStr none = {NULL, 0u};
  if (p->arena_len + len > sizeof(p->arena)) return none;
  uint8_t* dst = p->arena + p->arena_len;
  size_t n = 0u;
  if (!nv_notif_sanitize_utf8(text, len, dst, sizeof(p->arena) - p->arena_len, &n, body)) {
    return none;
  }
  n = nv_notif_utf8_floor(dst, n, cap);
  if (!nv_notif_has_visible_content(dst, n)) return none;
  NvNotifCStr s = {dst, n};
  p->arena_len += n;
  return s;
}

/* Text form of a scalar (`scratch` holds the decoded string); 0 for null / objects / arrays. */
static int scalar_text(NvPushDecoder* d, const NvJsonValue* v, uint8_t* scratch, size_t* len) {
  if (v->kind == NV_J_STRING) {
    *len = j_unescape(d->src, v->start, v->end, scratch);
    return 1;
  }
  if (v->kind != NV_J_NUMBER && v->kind != NV_J_TRUE && v->kind != NV_J_FALSE) return 0;
  *len = v->end - v->start;
  memcpy(scratch, d->src + v->start, *len);
  return 1;
}

static int key_is(const uint8_t* key, size_t len, const char* lit) {
  return len == strlen(lit) && memcmp(key, lit, len) == 0;
}

/* Adds one scalar member as a data entry. Values are control/Bidi-stripped like bodies (line
 * breaks and tabs kept) so remote controls never reach the app. */
static void add_data(NvPushDecoder* d, const uint8_t* key, size_t key_len,
                     const NvJsonValue* value, uint8_t* scratch) {
  NvWinPushPayload* p = d->out;
  size_t raw_len = 0u;
  size_t value_len = 0u;
  uint8_t* value_dst = p->arena + p->arena_len;
  if (p->msg.data_count >= NV_MAX_NOTIFICATION_DATA_ENTRIES ||
      !scalar_text(d, value, scratch, &raw_len) ||
      !nv_notif_sanitize_body(scratch, raw_len, value_dst, sizeof(p->arena) - p->arena_len,
                              &value_len) ||
      !nv_notif_validate_data_entry(key, key_len, value_dst, value_len)) {
    return;
  }
  for (size_t i = 0u; i < p->msg.data_count; ++i) {
    if (p->data[i].key.len == key_len && memcmp(p->data[i].key.ptr, key, key_len) == 0) return;
  }
  /* Commit the sanitized value already written at the arena tail, then the key. */
  NvNotifCDataEntry* entry = &p->data[p->msg.data_count];
  entry->value.ptr = value_len > 0u ? value_dst : NULL;
  entry->value.len = value_len;
  p->arena_len += value_len;
  entry->key = arena_put(p, key, key_len);
  if (entry->key.len == key_len) p->msg.data_count += 1u;
}

static int on_data_member(void* ctx, const NvJsonValue* key, const NvJsonValue* value) {
  NvPushDecoder* d = (NvPushDecoder*)ctx;
  uint8_t* scratch = d->out->scratch;
  const size_t key_len = j_unescape(d->src, key->start, key->end, scratch);
  add_data(d, scratch, key_len, value, scratch + key_len);
  return 1;
}

static int on_top_member(void* ctx, const NvJsonValue* key, const NvJsonValue* value) {
  NvPushDecoder* d = (NvPushDecoder*)ctx;
  NvWinPushPayload* p = d->out;
  uint8_t* scratch = p->scratch;
  const size_t key_len = j_unescape(d->src, key->start, key->end, scratch);
  uint8_t* text = scratch + key_len;
  size_t text_len = 0u;
  if (key_is(scratch, key_len, "data") && value->kind == NV_J_OBJECT) {
    if (d->has_data_object) return 1;
    /* An explicit `data` object replaces top-level scalars gathered so far. */
    d->has_data_object = 1;
    p->msg.data_count = 0u;
    NvJson inner = {d->src, value->end, value->start};
    return j_object(&inner, 1, on_data_member, d);
  }
  if (key_is(scratch, key_len, "id")) {
    if (!d->has_id && (value->kind == NV_J_STRING || value->kind == NV_J_NUMBER) &&
        scalar_text(d, value, text, &text_len) && nv_notif_validate_id(text, text_len)) {
      p->msg.id = arena_put(p, text, text_len);
      d->has_id = p->msg.id.len > 0u;
    }
  } else if (key_is(scratch, key_len, "title") || key_is(scratch, key_len, "body")) {
    const int body = scratch[0] == 'b';
    int* seen = body ? &d->has_body : &d->has_title;
    if (*seen || value->kind != NV_J_STRING || !scalar_text(d, value, text, &text_len)) return 1;
    *seen = 1;
    NvNotifCStr s = put_text(p, text, text_len, body,
                             body ? (size_t)NV_MAX_NOTIFICATION_BODY_BYTES
                                  : (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES);
    if (body) {
      p->msg.body = s;
    } else {
      p->msg.title = s;
    }
  } else if (key_is(scratch, key_len, "url")) {
    if (!d->has_url && value->kind == NV_J_STRING && scalar_text(d, value, text, &text_len) &&
        nv_notif_validate_url(text, text_len)) {
      p->msg.url = arena_put(p, text, text_len);
      d->has_url = p->msg.url.len > 0u;
    }
  } else if (!d->has_data_object && !nv_notif_starts_with(scratch, key_len, "nv_")) {
    add_data(d, scratch, key_len, value, text);
  }
  return 1;
}

static void reset(NvWinPushPayload* out) {
  memset(&out->msg, 0, sizeof(out->msg));
  out->msg.data = out->data;
  out->arena_len = 0u;
}

static int decode_json(const uint8_t* utf8, size_t len, NvWinPushPayload* out) {
  NvJson j = {utf8, len, 0u};
  j_ws(&j);
  if (!j_peek(&j, '{')) return 0;
  NvPushDecoder d;
  memset(&d, 0, sizeof(d));
  d.out = out;
  d.src = utf8;
  if (!j_object(&j, 1, on_top_member, &d)) return 0;
  j_ws(&j);
  if (j.pos != len) return 0;
  out->msg.silent = (uint8_t)(out->msg.title.len == 0u && out->msg.body.len == 0u ? 1u : 0u);
  return 1;
}

int nv_win_push_payload_decode(const uint8_t* utf8, size_t len, uint64_t seq,
                               NvWinPushPayload* out) {
  if (out == NULL || len > NV_WIN_PUSH_MAX_PAYLOAD_BYTES || (len > 0u && utf8 == NULL)) return 0;
  /* Strict UTF-8 without NUL (also guarantees every JSON scan below sees valid text). */
  if (len > 0u && !nv_notif_validate_text(utf8, len, len, 0)) return 0;
  reset(out);
  if (!decode_json(utf8, len, out)) {
    reset(out);
    out->msg.body = put_text(out, utf8, len, 1, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES);
    out->msg.silent = 1u;
  }
  if (out->msg.id.len == 0u) {
    /* `wns-<seq>`, formatted by hand: MinGW's `ms_printf` rejects `%llu` under `-Wformat`. */
    char digits[20];
    size_t n = 0u;
    do {
      digits[n++] = (char)('0' + (int)(seq % 10u));
      seq /= 10u;
    } while (seq != 0u);
    memcpy(out->fallback_id, "wns-", 4u);
    for (size_t i = 0u; i < n; ++i) out->fallback_id[4u + i] = digits[n - 1u - i];
    out->msg.id.ptr = (const uint8_t*)out->fallback_id;
    out->msg.id.len = 4u + n;
  }
  if (out->msg.data_count == 0u) out->msg.data = NULL;
  return 1;
}
