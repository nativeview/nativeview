#include "toast_xml.h"

#include <nv/host/xxh64.h>

#include <stdlib.h>
#include <string.h>

void nv_toast_buf_free(NvToastBuf* buf) {
  if (buf == NULL) return;
  free(buf->data);
  buf->data = NULL;
  buf->len = 0u;
  buf->cap = 0u;
}

static int buf_reserve(NvToastBuf* buf, size_t extra) {
  if (buf->failed) return 0;
  if (extra > (SIZE_MAX / 2u) - buf->len - 1u) {
    buf->failed = 1;
    return 0;
  }
  size_t need = buf->len + extra + 1u;
  if (need <= buf->cap) return 1;
  size_t cap = buf->cap < 256u ? 256u : buf->cap;
  while (cap < need) cap *= 2u;
  char* grown = (char*)realloc(buf->data, cap);
  if (grown == NULL) {
    buf->failed = 1;
    return 0;
  }
  buf->data = grown;
  buf->cap = cap;
  return 1;
}

void nv_toast_buf_append(NvToastBuf* buf, const void* bytes, size_t len) {
  if (len == 0u || !buf_reserve(buf, len)) return;
  memcpy(buf->data + buf->len, bytes, len);
  buf->len += len;
  buf->data[buf->len] = '\0';
}

static void buf_lit(NvToastBuf* buf, const char* s) { nv_toast_buf_append(buf, s, strlen(s)); }

/* XML 1.0 `Char` production: #x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] | [#x10000-]. */
static int is_xml_char(uint32_t cp) {
  return cp == 0x9u || cp == 0xAu || cp == 0xDu || (cp >= 0x20u && cp <= 0xD7FFu) ||
         (cp >= 0xE000u && cp <= 0xFFFDu) || (cp >= 0x10000u && cp <= 0x10FFFFu);
}

/* Field text policy: single-line fields drop tab/LF/CR (Rust `sanitize_single_line`), the body
 * keeps tab/LF but drops CR (`sanitize_body`). */
#define NV_TEXT_LINE 0
#define NV_TEXT_BODY 1

/* Appends `s` XML-escaped (`&<>"'`), dropping non-XML-1.0 code points, C0/DEL/C1 controls other
 * than the body's tab/LF, and Bidi controls. Invalid UTF-8 latches `failed`. */
static void buf_escaped(NvToastBuf* buf, NvNotificationsWinStr s, int mode) {
  size_t pos = 0u;
  while (pos < s.len) {
    size_t start = pos;
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(s.ptr, s.len, &pos, &cp)) {
      buf->failed = 1;
      return;
    }
    const int body_break = mode == NV_TEXT_BODY && (cp == '\t' || cp == '\n');
    if (!is_xml_char(cp) || nv_notif_is_unicode_disallowed_control_or_bidi(cp) ||
        (nv_notif_is_unicode_control(cp) && !body_break)) {
      continue;
    }
    switch (cp) {
      case '&': buf_lit(buf, "&amp;"); break;
      case '<': buf_lit(buf, "&lt;"); break;
      case '>': buf_lit(buf, "&gt;"); break;
      case '"': buf_lit(buf, "&quot;"); break;
      case '\'': buf_lit(buf, "&apos;"); break;
      default: nv_toast_buf_append(buf, s.ptr + start, pos - start); break;
    }
  }
}

/* Attribute values are always single-line, so attribute-value normalization never applies. */
static void buf_attr(NvToastBuf* buf, const char* name, NvNotificationsWinStr value) {
  buf_lit(buf, " ");
  buf_lit(buf, name);
  buf_lit(buf, "=\"");
  buf_escaped(buf, value, NV_TEXT_LINE);
  buf_lit(buf, "\"");
}

static void buf_attr_lit(NvToastBuf* buf, const char* name, const char* value) {
  NvNotificationsWinStr v;
  v.ptr = (const uint8_t*)value;
  v.len = strlen(value);
  buf_attr(buf, name, v);
}

static void buf_text_element(NvToastBuf* buf, NvNotificationsWinStr text, int mode) {
  buf_lit(buf, "<text>");
  buf_escaped(buf, text, mode);
  buf_lit(buf, "</text>");
}

static int visible(NvNotificationsWinStr s) { return nv_notif_has_visible_content(s.ptr, s.len); }

/* `%2e` (`.`), `%2f` (`/`), `%5c` (`\\`) in either case. */
static int pct_is_separator_or_dot(uint8_t hi, uint8_t lo) {
  const uint8_t l = (uint8_t)(lo | 0x20u);
  return (hi == '2' && (l == 'e' || l == 'f')) || (hi == '5' && l == 'c');
}

int nv_toast_is_local_file_uri(NvNotificationsWinStr uri) {
  /* `file:///X:/...` only: `file://host/...` and `file:////host/...` would make the shell fetch
   * the image over SMB and leak the user's Net-NTLMv2 hash to that host. */
  static const char kPrefix[] = "file:///";
  const size_t n = sizeof(kPrefix) - 1u;
  if (uri.ptr == NULL || uri.len < n + 3u || memcmp(uri.ptr, kPrefix, n) != 0) return 0;
  const uint8_t drive = uri.ptr[n];
  if (!((drive >= 'A' && drive <= 'Z') || (drive >= 'a' && drive <= 'z')) ||
      uri.ptr[n + 1u] != ':' || uri.ptr[n + 2u] != '/') {
    return 0;
  }
  if (!nv_notif_validate_uri(uri.ptr, uri.len, NV_MAX_NOTIFICATION_ATTACHMENT_URI_BYTES)) return 0;
  /* No `\`, no percent-encoded separators/dots, and no `..` path segment. */
  size_t seg = n + 3u;
  for (size_t i = n + 3u; i <= uri.len; ++i) {
    const uint8_t c = (uint8_t)(i < uri.len ? uri.ptr[i] : '/');
    if (c == '\\') return 0;
    if (c == '%' && i + 2u < uri.len && pct_is_separator_or_dot(uri.ptr[i + 1u], uri.ptr[i + 2u])) {
      return 0;
    }
    if (c == '/' || c == '?' || c == '#') {
      if (i - seg == 2u && uri.ptr[seg] == '.' && uri.ptr[seg + 1u] == '.') return 0;
      if (c != '/') break;
      seg = i + 1u;
    }
  }
  return 1;
}

/* Toasts render one hero image; only local-drive `file:///` images are allowed. */
static const NvNotificationsWinAttachment* hero_image(const NvNotificationsWinShowRequest* req) {
  for (size_t i = 0u; i < req->attachment_count; ++i) {
    const NvNotificationsWinAttachment* att = &req->attachments[i];
    if (att->kind == NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_IMAGE &&
        nv_toast_is_local_file_uri(att->uri)) {
      return att;
    }
  }
  return NULL;
}

static void buf_args_attr(NvToastBuf* buf, const char* name,
                          const NvNotificationsWinShowRequest* req, uint32_t action_index,
                          int with_payload) {
  NvToastBuf args = {0};
  if (!nv_toast_args_encode(req, action_index, with_payload, &args)) {
    buf->failed = 1;
  } else {
    NvNotificationsWinStr v;
    v.ptr = (const uint8_t*)args.data;
    v.len = args.len;
    buf_attr(buf, name, v);
  }
  nv_toast_buf_free(&args);
}

static void buf_live_progress(NvToastBuf* out, const NvNotificationsWinShowRequest* req) {
  const NvNotifCLive* lv = req->live;
  if (lv == NULL || !lv->has_progress || lv->phase != 0u) return;
  buf_lit(out, "<progress");
  buf_attr(out, "title", req->title);
  if (lv->progress_indeterminate != 0u ||
      !(lv->progress_value >= 0.0f && lv->progress_value <= 1.0f)) {
    buf_attr_lit(out, "value", "indeterminate");
  } else {
    float v = lv->progress_value;
    if (v < 0.0f) v = 0.0f;
    if (v > 1.0f) v = 1.0f;
    unsigned pct = (unsigned)(v * 100.0f + 0.5f);
    if (pct > 100u) pct = 100u;
    char num[5];
    num[0] = (char)('0' + (pct / 100u));
    num[1] = '.';
    num[2] = (char)('0' + ((pct / 10u) % 10u));
    num[3] = (char)('0' + (pct % 10u));
    num[4] = '\0';
    buf_attr_lit(out, "value", num);
  }
  NvNotificationsWinStr compact = {lv->compact_label.ptr, lv->compact_label.len};
  if (visible(compact)) buf_attr(out, "valueStringOverride", compact);
  if (visible(req->subtitle)) {
    buf_attr(out, "status", req->subtitle);
  } else if (visible(req->body)) {
    buf_attr(out, "status", req->body);
  } else {
    buf_attr_lit(out, "status", "");
  }
  buf_lit(out, "/>");
}

/* `payload`: 2 = url/data in every activation string, 1 = only in `<toast launch>`, 0 = none. */
static void build_with_budget(const NvNotificationsWinShowRequest* req, int urgent_scenario,
                              int payload, NvToastBuf* out) {
  const NvNotificationsWinAction* reply_action = NULL;
  int destructive = 0;
  for (size_t i = 0u; i < req->action_count; ++i) {
    if (req->actions[i].kind == NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT &&
        reply_action == NULL) {
      reply_action = &req->actions[i];
    }
    destructive |= req->actions[i].destructive != 0u;
  }

  buf_lit(out, "<toast");
  buf_args_attr(out, "launch", req, NV_NOTIFICATIONS_WIN_NO_ACTION_INDEX, payload >= 1);
  if (urgent_scenario && req->urgency == NV_HYBRID_NOTIFICATION_URGENCY_CRITICAL) {
    buf_attr_lit(out, "scenario", "urgent");
  }
  if (destructive) buf_attr_lit(out, "useButtonStyle", "true");
  buf_lit(out, "><visual><binding template=\"ToastGeneric\">");
  buf_text_element(out, req->title, NV_TEXT_LINE);
  if (visible(req->subtitle)) buf_text_element(out, req->subtitle, NV_TEXT_LINE);
  if (req->body.len > 0u) buf_text_element(out, req->body, NV_TEXT_BODY);
  buf_live_progress(out, req);
  const NvNotificationsWinAttachment* hero = hero_image(req);
  if (hero != NULL) {
    buf_lit(out, "<image placement=\"hero\"");
    buf_attr(out, "src", hero->uri);
    buf_lit(out, "/>");
  }
  buf_lit(out, "</binding></visual>");

  if (req->action_count > 0u) {
    buf_lit(out, "<actions>");
    if (reply_action != NULL) {
      buf_lit(out, "<input id=\"" NV_TOAST_REPLY_INPUT_ID "\" type=\"text\"");
      if (visible(reply_action->placeholder)) {
        buf_attr(out, "placeHolderContent", reply_action->placeholder);
      }
      buf_lit(out, "/>");
    }
    for (size_t i = 0u; i < req->action_count; ++i) {
      const NvNotificationsWinAction* action = &req->actions[i];
      const int text_input = action->kind == NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT;
      buf_lit(out, "<action");
      buf_attr(out, "content",
               (text_input && visible(action->submit_label)) ? action->submit_label
                                                             : action->label);
      buf_args_attr(out, "arguments", req, (uint32_t)i, payload >= 2);
      buf_attr_lit(out, "activationType", action->foreground ? "foreground" : "background");
      if (text_input) buf_attr_lit(out, "hint-inputId", NV_TOAST_REPLY_INPUT_ID);
      if (action->destructive) buf_attr_lit(out, "hint-buttonStyle", "Critical");
      buf_lit(out, "/>");
    }
    buf_lit(out, "</actions>");
  }
  if (req->silent) buf_lit(out, "<audio silent=\"true\"/>");
  buf_lit(out, "</toast>");
}

int nv_toast_xml_build(const NvNotificationsWinShowRequest* req, int urgent_scenario,
                       NvToastBuf* out) {
  if (req == NULL || out == NULL || !visible(req->title) ||
      req->action_count > (size_t)NV_MAX_NOTIFICATION_ACTIONS ||
      (req->action_count > 0u && req->actions == NULL) ||
      (req->attachment_count > 0u && req->attachments == NULL)) {
    return 0;
  }
  /* Every activation string repeats url/data so a button press is self-contained (COM
   * `Activate` receives only the pressed element's arguments). Over the payload budget, buttons
   * fall back to id + action id + index, then `<toast launch>` drops url/data too. */
  for (int payload = 2; payload >= 0; --payload) {
    out->len = 0u;
    out->failed = 0;
    build_with_budget(req, urgent_scenario, payload, out);
    if (out->failed || out->data == NULL) return 0;
    if (out->len <= NV_TOAST_MAX_XML_BYTES) return 1;
  }
  return 0;
}

/* ---- Serialized toast extraction (for history / schedule listings) ---- */

static int find_bytes(const uint8_t* hay, size_t hay_len, size_t from, const char* needle,
                      size_t* out_pos) {
  size_t n = strlen(needle);
  if (n == 0u || hay_len < n) return 0;
  for (size_t i = from; i + n <= hay_len; ++i) {
    if (memcmp(hay + i, needle, n) == 0) {
      *out_pos = i;
      return 1;
    }
  }
  return 0;
}

static int append_utf8(uint32_t cp, uint8_t* dst, size_t cap, size_t* len) {
  uint8_t tmp[4];
  size_t n = 0u;
  if (!is_xml_char(cp)) return 0;
  if (cp < 0x80u) {
    tmp[n++] = (uint8_t)cp;
  } else if (cp < 0x800u) {
    tmp[n++] = (uint8_t)(0xC0u | (cp >> 6));
    tmp[n++] = (uint8_t)(0x80u | (cp & 0x3Fu));
  } else if (cp < 0x10000u) {
    tmp[n++] = (uint8_t)(0xE0u | (cp >> 12));
    tmp[n++] = (uint8_t)(0x80u | ((cp >> 6) & 0x3Fu));
    tmp[n++] = (uint8_t)(0x80u | (cp & 0x3Fu));
  } else {
    tmp[n++] = (uint8_t)(0xF0u | (cp >> 18));
    tmp[n++] = (uint8_t)(0x80u | ((cp >> 12) & 0x3Fu));
    tmp[n++] = (uint8_t)(0x80u | ((cp >> 6) & 0x3Fu));
    tmp[n++] = (uint8_t)(0x80u | (cp & 0x3Fu));
  }
  if (*len + n > cap) return 0;
  memcpy(dst + *len, tmp, n);
  *len += n;
  return 1;
}

/* XML-unescapes `src[0..len)` (predefined entities and numeric character references). */
static int xml_unescape(const uint8_t* src, size_t len, uint8_t* dst, size_t cap,
                        size_t* out_len) {
  static const struct {
    const char* name;
    uint32_t cp;
  } kEntities[] = {{"amp;", '&'}, {"lt;", '<'}, {"gt;", '>'}, {"quot;", '"'}, {"apos;", '\''}};
  size_t w = 0u;
  for (size_t i = 0u; i < len;) {
    if (src[i] != '&') {
      if (w >= cap) return 0;
      dst[w++] = src[i++];
      continue;
    }
    size_t rest = len - i - 1u;
    const uint8_t* p = src + i + 1u;
    int matched = 0;
    for (size_t e = 0u; e < sizeof(kEntities) / sizeof(kEntities[0]); ++e) {
      size_t n = strlen(kEntities[e].name);
      if (rest >= n && memcmp(p, kEntities[e].name, n) == 0) {
        if (!append_utf8(kEntities[e].cp, dst, cap, &w)) return 0;
        i += 1u + n;
        matched = 1;
        break;
      }
    }
    if (matched) continue;
    if (rest < 3u || p[0] != '#') return 0;
    int hex = (p[1] == 'x' || p[1] == 'X');
    size_t j = hex ? 2u : 1u;
    uint32_t cp = 0u;
    size_t digits = 0u;
    for (; j < rest && p[j] != ';'; ++j, ++digits) {
      uint8_t c = p[j];
      uint32_t d;
      if (c >= '0' && c <= '9') {
        d = (uint32_t)(c - '0');
      } else if (hex && c >= 'a' && c <= 'f') {
        d = (uint32_t)(c - 'a' + 10);
      } else if (hex && c >= 'A' && c <= 'F') {
        d = (uint32_t)(c - 'A' + 10);
      } else {
        return 0;
      }
      if (digits >= 7u) return 0;
      cp = cp * (hex ? 16u : 10u) + d;
    }
    if (digits == 0u || j >= rest || !append_utf8(cp, dst, cap, &w)) return 0;
    i += 1u + j + 1u;
  }
  *out_len = w;
  return 1;
}

static int is_name_end(uint8_t c) {
  return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '>' || c == '/';
}

int nv_toast_xml_extract(const uint8_t* xml, size_t len, uint8_t* launch, size_t launch_cap,
                         size_t* launch_len, uint8_t* title, size_t title_cap, size_t* title_len) {
  if (xml == NULL || launch == NULL || title == NULL || launch_len == NULL || title_len == NULL) {
    return 0;
  }
  *launch_len = 0u;
  *title_len = 0u;
  size_t toast = 0u;
  if (!find_bytes(xml, len, 0u, "<toast", &toast) || toast + 6u >= len ||
      !is_name_end(xml[toast + 6u])) {
    return 0;
  }
  size_t tag_end = toast;
  if (!find_bytes(xml, len, toast, ">", &tag_end)) return 0;
  /* Scan attributes of the `<toast ...>` start tag for `launch=`. */
  size_t pos = toast + 6u;
  int found = 0;
  while (pos < tag_end) {
    while (pos < tag_end && is_name_end(xml[pos])) ++pos;
    size_t name = pos;
    while (pos < tag_end && xml[pos] != '=' && !is_name_end(xml[pos])) ++pos;
    size_t name_len = pos - name;
    if (pos >= tag_end || xml[pos] != '=' || pos + 1u >= tag_end) break;
    uint8_t quote = xml[pos + 1u];
    if (quote != '"' && quote != '\'') return 0;
    size_t vstart = pos + 2u;
    size_t vend = vstart;
    while (vend < len && xml[vend] != quote) ++vend;
    if (vend >= len) return 0;
    if (vend > tag_end) {
      /* `>` inside a quoted value: re-anchor the tag end past the closing quote. */
      if (!find_bytes(xml, len, vend, ">", &tag_end)) return 0;
    }
    if (name_len == 6u && memcmp(xml + name, "launch", 6u) == 0) {
      if (!xml_unescape(xml + vstart, vend - vstart, launch, launch_cap, launch_len)) return 0;
      found = 1;
    }
    pos = vend + 1u;
  }
  if (!found) return 0;
  size_t text = 0u;
  size_t binding = 0u;
  if (find_bytes(xml, len, tag_end, "<binding", &binding) &&
      find_bytes(xml, len, binding, "<text", &text) && text + 5u < len &&
      is_name_end(xml[text + 5u])) {
    size_t open_end = 0u;
    size_t close = 0u;
    if (find_bytes(xml, len, text, ">", &open_end) && xml[open_end - 1u] != '/' &&
        find_bytes(xml, len, open_end, "</text>", &close)) {
      if (!xml_unescape(xml + open_end + 1u, close - open_end - 1u, title, title_cap,
                        title_len)) {
        *title_len = 0u;
      }
    }
  }
  return 1;
}

void nv_toast_tag_for_id(const uint8_t* id, size_t id_len, char out[17]) {
  static const char kHex[] = "0123456789abcdef";
  uint64_t h = nv_xxh64(id, id_len, 0u);
  for (int i = 15; i >= 0; --i) {
    out[i] = kHex[h & 0xFu];
    h >>= 4;
  }
  out[16] = '\0';
}
