/* Portable (C11) validation of the Windows core's C ABI inputs: show requests (defense in depth
 * for direct C callers; Rust and C++ validate first) and toast registrations (checked before any
 * registry write or engine teardown, so an invalid configuration never disturbs a working
 * toast setup). */
#include "toast_xml.h"

#include <string.h>

static int is_hex(uint8_t c) {
  return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
}

/* Exactly `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`: never a ProgID, which `CLSIDFromString`
 * would resolve through (user-writable) `HKCU\Software\Classes`. */
static int is_braced_guid(NvNotificationsWinStr s) {
  if (s.ptr == NULL || s.len != 38u || s.ptr[0] != '{' || s.ptr[37] != '}') return 0;
  for (size_t i = 1u; i < 37u; ++i) {
    const int dash = i == 9u || i == 14u || i == 19u || i == 24u;
    if (dash ? s.ptr[i] != '-' : !is_hex(s.ptr[i])) return 0;
  }
  return 1;
}

/* Valid UTF-8 without C0/DEL/C1 controls, Bidi controls, or invisible format characters. */
static int is_clean_text(NvNotificationsWinStr s, size_t max_bytes) {
  if (s.ptr == NULL || s.len == 0u || s.len > max_bytes) return 0;
  size_t pos = 0u;
  while (pos < s.len) {
    uint32_t cp = 0u;
    if (!nv_notif_decode_utf8_next(s.ptr, s.len, &pos, &cp) || nv_notif_is_uri_disallowed(cp)) {
      return 0;
    }
  }
  return nv_notif_has_visible_content(s.ptr, s.len);
}

/* Absolute local-drive path (`C:\...` or `C:/...`) without `..` segments: never a UNC path
 * (SMB credential leak), a URI scheme, or a relative path. */
static int is_local_icon_path(NvNotificationsWinStr s) {
  if (!is_clean_text(s, 1024u) || s.len < 4u) return 0;
  const uint8_t d = s.ptr[0];
  if (!((d >= 'A' && d <= 'Z') || (d >= 'a' && d <= 'z')) || s.ptr[1] != ':' ||
      (s.ptr[2] != '\\' && s.ptr[2] != '/')) {
    return 0;
  }
  size_t seg = 3u;
  for (size_t i = 3u; i <= s.len; ++i) {
    const uint8_t c = (uint8_t)(i < s.len ? s.ptr[i] : '\\');
    if (c == ':' || c == '"' || c == '<' || c == '>' || c == '|' || c == '?' || c == '*') return 0;
    if (c == '\\' || c == '/') {
      if (i - seg == 2u && s.ptr[seg] == '.' && s.ptr[seg + 1u] == '.') return 0;
      seg = i + 1u;
    }
  }
  return 1;
}

int32_t nv_toast_config_validate(const NvNotificationsWinToastConfig* c, int packaged) {
  if (c == NULL) return NV_MOD_INVALID_ARG;
  if (c->activator_clsid.len > 0u && !is_braced_guid(c->activator_clsid)) {
    return NV_MOD_INVALID_ARG;
  }
  if (packaged) return NV_MOD_OK;
  if (c->activator_clsid.len == 0u ||
      !nv_notif_validate_identifier(c->aumid.ptr, c->aumid.len, 128u) ||
      memchr(c->aumid.ptr, '\\', c->aumid.len) != NULL ||
      memchr(c->aumid.ptr, '/', c->aumid.len) != NULL ||
      !is_clean_text(c->display_name, 256u) ||
      (c->icon_path.len > 0u && !is_local_icon_path(c->icon_path))) {
    return NV_MOD_INVALID_ARG;
  }
  return NV_MOD_OK;
}

static int str_ok(NvNotificationsWinStr s) { return s.len == 0u || s.ptr != NULL; }

/* Defense-in-depth validation of every C ABI field against the generated policy caps (the Rust
 * and C++ layers validate first; this guards direct C callers). */
int nv_toast_request_validate(const NvNotificationsWinShowRequest* r) {
  if (r == NULL || !str_ok(r->subtitle) || !str_ok(r->url) ||
      r->urgency > NV_HYBRID_NOTIFICATION_URGENCY_CRITICAL ||
      !nv_notif_validate_show_fields(r->id.ptr, r->id.len, r->title.ptr, r->title.len, r->body.ptr,
                                     r->body.len, r->subtitle.ptr, r->subtitle.len, NULL, 0u, NULL,
                                     NULL, r->action_count) ||
      (r->url.len > 0u && !nv_notif_validate_url(r->url.ptr, r->url.len)) ||
      !nv_notif_validate_trigger(r->trigger.kind, r->trigger.value_i64, r->trigger.hour,
                                 r->trigger.minute, r->trigger.weekday, r->trigger.repeats) ||
      r->attachment_count > NV_MAX_NOTIFICATION_ATTACHMENTS ||
      r->data_count > NV_MAX_NOTIFICATION_DATA_ENTRIES ||
      (r->action_count > 0u && r->actions == NULL) ||
      (r->attachment_count > 0u && r->attachments == NULL) ||
      (r->data_count > 0u && r->data == NULL)) {
    return 0;
  }
  for (size_t i = 0u; i < r->action_count; ++i) {
    const NvNotificationsWinAction* a = &r->actions[i];
    if (!nv_notif_validate_action_id(a->id.ptr, a->id.len) ||
        !nv_notif_validate_text(a->label.ptr, a->label.len, NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES,
                                1) ||
        !str_ok(a->placeholder) || !str_ok(a->submit_label) ||
        !nv_notif_validate_text(a->placeholder.ptr, a->placeholder.len,
                                NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, 0) ||
        !nv_notif_validate_text(a->submit_label.ptr, a->submit_label.len,
                                NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES, 0) ||
        a->kind > NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT ||
        /* Mirrors `validate_notification_action`: buttons carry no input fields. */
        (a->kind == NV_HYBRID_NOTIFICATION_ACTION_KIND_BUTTON &&
         (a->placeholder.len > 0u || a->submit_label.len > 0u))) {
      return 0;
    }
    for (size_t j = 0u; j < i; ++j) {
      if (r->actions[j].id.len == a->id.len && memcmp(r->actions[j].id.ptr, a->id.ptr, a->id.len) == 0) {
        return 0;
      }
    }
  }
  for (size_t i = 0u; i < r->attachment_count; ++i) {
    const NvNotificationsWinStr uri = r->attachments[i].uri;
    if (r->attachments[i].kind > NV_HYBRID_NOTIFICATION_ATTACHMENT_KIND_VIDEO ||
        !nv_notif_validate_attachment_uri(uri.ptr, uri.len)) {
      return 0;
    }
  }
  for (size_t i = 0u; i < r->data_count; ++i) {
    const NvNotificationsWinData* d = &r->data[i];
    if (!str_ok(d->value) ||
        !nv_notif_validate_data_entry(d->key.ptr, d->key.len, d->value.ptr, d->value.len)) {
      return 0;
    }
  }
  if (r->live != NULL) {
    const NvNotifCLive* lv = r->live;
    if (lv->phase > NV_HYBRID_LIVE_PHASE_ENDED) return 0;
    if (lv->compact_label.len > 0u && lv->compact_label.ptr == NULL) return 0;
    if (!nv_notif_validate_text(lv->compact_label.ptr, lv->compact_label.len,
                                NV_MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES, 0)) {
      return 0;
    }
    if (lv->has_progress && !lv->progress_indeterminate &&
        !(lv->progress_value >= 0.0f && lv->progress_value <= 1.0f)) {
      return 0;
    }
  }
  return 1;
}
