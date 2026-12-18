/* Owned, sanitized deep copies of `NvNotifCShowRequest` (pure C11). */
#include <nv/notifications/linux/model.h>

#include <stddef.h>
#include <stdlib.h>
#include <string.h>

static int nv_linux_opt_text(NvNotifCStr s, size_t max_bytes) {
  return s.len == 0u || nv_notif_validate_text(s.ptr, s.len, max_bytes, 0);
}

static int nv_linux_validate_actions(const NvNotifCShowRequest* req) {
  if (req->action_count > (size_t)NV_MAX_NOTIFICATION_ACTIONS) return 0;
  if (req->action_count > 0u && req->actions == NULL) return 0;
  for (size_t i = 0u; i < req->action_count; ++i) {
    const NvNotifCAction* a = &req->actions[i];
    if (!nv_notif_validate_action(a->kind, a->id.ptr, a->id.len, a->label.ptr, a->label.len, NULL,
                                  0u, NULL, 0u)) {
      return 0;
    }
    for (size_t j = 0u; j < i; ++j) {
      if (nv_linux_str_eq(req->actions[j].id, a->id.ptr, a->id.len)) return 0;
    }
  }
  return 1;
}

static int nv_linux_validate_data(const NvNotifCShowRequest* req) {
  if (req->data_count > (size_t)NV_MAX_NOTIFICATION_DATA_ENTRIES) return 0;
  if (req->data_count > 0u && req->data == NULL) return 0;
  for (size_t i = 0u; i < req->data_count; ++i) {
    const NvNotifCDataEntry* e = &req->data[i];
    if (!nv_notif_validate_data_entry(e->key.ptr, e->key.len, e->value.ptr, e->value.len)) return 0;
  }
  return 1;
}

int nv_linux_request_validate(const NvNotifCShowRequest* req) {
  if (req == NULL) return 0;
  if (!nv_notif_validate_id(req->id.ptr, req->id.len) ||
      !nv_notif_validate_text(req->title.ptr, req->title.len,
                              (size_t)NV_MAX_NOTIFICATION_TITLE_BYTES, 1) ||
      !nv_linux_opt_text(req->body, (size_t)NV_MAX_NOTIFICATION_BODY_BYTES) ||
      !nv_linux_opt_text(req->subtitle, (size_t)NV_MAX_NOTIFICATION_SUBTITLE_BYTES)) {
    return 0;
  }
  if (req->tag.len > 0u && !nv_notif_validate_tag(req->tag.ptr, req->tag.len)) return 0;
  if (req->url.len > 0u && !nv_notif_validate_url(req->url.ptr, req->url.len)) return 0;
  if (req->image_uri.len > 0u &&
      !nv_notif_validate_attachment_uri(req->image_uri.ptr, req->image_uri.len)) {
    return 0;
  }
  if (req->urgency > 2u) return 0;
  if (req->has_trigger && !nv_linux_trigger_valid(&req->trigger)) return 0;
  if (req->live != NULL) {
    const NvNotifCLive* lv = req->live;
    if (lv->phase > NV_HYBRID_LIVE_PHASE_ENDED) return 0;
    if (!nv_linux_opt_text(lv->compact_label,
                           (size_t)NV_MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES)) {
      return 0;
    }
    if (lv->has_progress && !lv->progress_indeterminate &&
        !(lv->progress_value >= 0.0f && lv->progress_value <= 1.0f)) {
      return 0;
    }
  }
  return nv_linux_validate_actions(req) && nv_linux_validate_data(req);
}

/* Bump allocator over the request blob. */
typedef struct NvLinuxBlobWriter {
  uint8_t* cursor;
} NvLinuxBlobWriter;

typedef enum NvLinuxTextMode { NV_LINUX_COPY, NV_LINUX_LINE, NV_LINUX_BODY } NvLinuxTextMode;

static int nv_linux_blob_put(NvLinuxBlobWriter* w, NvNotifCStr src, NvLinuxTextMode mode,
                             NvNotifCStr* dst) {
  *dst = (NvNotifCStr){NULL, 0u};
  if (src.len == 0u) return 1;
  size_t out_len = src.len;
  if (mode == NV_LINUX_COPY) {
    memcpy(w->cursor, src.ptr, src.len);
  } else if (!nv_notif_sanitize_utf8(src.ptr, src.len, w->cursor, src.len, &out_len,
                                     mode == NV_LINUX_BODY)) {
    return 0;
  }
  if (out_len > 0u) *dst = (NvNotifCStr){w->cursor, out_len};
  w->cursor += out_len;
  return 1;
}

static size_t nv_linux_request_text_bytes(const NvNotifCShowRequest* r) {
  size_t n = r->id.len + r->title.len + r->body.len + r->subtitle.len + r->tag.len + r->url.len +
             r->image_uri.len;
  for (size_t i = 0u; i < r->action_count; ++i) n += r->actions[i].id.len + r->actions[i].label.len;
  for (size_t i = 0u; i < r->data_count; ++i) n += r->data[i].key.len + r->data[i].value.len;
  if (r->live != NULL) n += r->live->compact_label.len;
  return n;
}

/* Copies `src` into a fresh blob. `sanitize` applies the display-text policy. */
static int nv_linux_request_copy(const NvNotifCShowRequest* src, int sanitize,
                                 NvLinuxOwnedRequest* out) {
  memset(out, 0, sizeof(*out));
  const size_t actions_bytes = src->action_count * sizeof(NvNotifCAction);
  const size_t data_bytes = src->data_count * sizeof(NvNotifCDataEntry);
  const size_t live_bytes = src->live != NULL ? sizeof(NvNotifCLive) : 0u;
  const size_t total = actions_bytes + data_bytes + live_bytes + nv_linux_request_text_bytes(src) + 1u;
  uint8_t* blob = (uint8_t*)malloc(total);
  if (blob == NULL) return 0;

  NvNotifCAction* actions = (NvNotifCAction*)(void*)blob;
  NvNotifCDataEntry* data = (NvNotifCDataEntry*)(void*)(blob + actions_bytes);
  NvNotifCLive* live =
      src->live != NULL ? (NvNotifCLive*)(void*)(blob + actions_bytes + data_bytes) : NULL;
  NvLinuxBlobWriter w = {blob + actions_bytes + data_bytes + live_bytes};
  const NvLinuxTextMode line = sanitize ? NV_LINUX_LINE : NV_LINUX_COPY;
  const NvLinuxTextMode body = sanitize ? NV_LINUX_BODY : NV_LINUX_COPY;

  NvNotifCShowRequest* r = &out->req;
  *r = *src;
  r->actions = src->action_count > 0u ? actions : NULL;
  r->data = src->data_count > 0u ? data : NULL;
  r->live = live;
  int ok = nv_linux_blob_put(&w, src->id, NV_LINUX_COPY, &r->id) &&
           nv_linux_blob_put(&w, src->title, line, &r->title) &&
           nv_linux_blob_put(&w, src->body, body, &r->body) &&
           nv_linux_blob_put(&w, src->subtitle, line, &r->subtitle) &&
           nv_linux_blob_put(&w, src->tag, NV_LINUX_COPY, &r->tag) &&
           nv_linux_blob_put(&w, src->url, NV_LINUX_COPY, &r->url) &&
           nv_linux_blob_put(&w, src->image_uri, NV_LINUX_COPY, &r->image_uri);
  if (ok && live != NULL) {
    *live = *src->live;
    ok = nv_linux_blob_put(&w, src->live->compact_label, line, &live->compact_label);
  }
  for (size_t i = 0u; ok && i < src->action_count; ++i) {
    memset(&actions[i], 0, sizeof(actions[i]));
    actions[i].foreground = src->actions[i].foreground != 0u ? 1u : 0u;
    actions[i].kind = src->actions[i].kind;
    ok = nv_linux_blob_put(&w, src->actions[i].id, NV_LINUX_COPY, &actions[i].id) &&
         nv_linux_blob_put(&w, src->actions[i].label, line, &actions[i].label);
  }
  for (size_t i = 0u; ok && i < src->data_count; ++i) {
    ok = nv_linux_blob_put(&w, src->data[i].key, NV_LINUX_COPY, &data[i].key) &&
         nv_linux_blob_put(&w, src->data[i].value, body, &data[i].value);
  }
  if (!ok) {
    free(blob);
    memset(out, 0, sizeof(*out));
    return 0;
  }
  if (sanitize && !nv_notif_has_visible_content(r->subtitle.ptr, r->subtitle.len)) {
    r->subtitle = (NvNotifCStr){NULL, 0u};
  }
  out->blob = blob;
  return 1;
}

int nv_linux_request_clone(const NvNotifCShowRequest* src, NvLinuxOwnedRequest* out) {
  if (out == NULL) return 0;
  if (!nv_linux_request_validate(src)) {
    memset(out, 0, sizeof(*out));
    return 0;
  }
  return nv_linux_request_copy(src, 1, out);
}

int nv_linux_request_dup(const NvLinuxOwnedRequest* src, NvLinuxOwnedRequest* out) {
  if (src == NULL || out == NULL) return 0;
  return nv_linux_request_copy(&src->req, 0, out);
}

void nv_linux_request_free(NvLinuxOwnedRequest* r) {
  if (r == NULL) return;
  free(r->blob);
  memset(r, 0, sizeof(*r));
}

_Static_assert(offsetof(NvLinuxTracked, owned) == 0u, "tracker entries start with their request");
_Static_assert(offsetof(NvLinuxPending, owned) == 0u, "schedule entries start with their request");

long nv_linux_owned_find(const void* entries, size_t count, size_t stride, const uint8_t* id,
                         size_t id_len) {
  const unsigned char* at = (const unsigned char*)entries;
  for (size_t i = 0u; i < count; ++i, at += stride) {
    if (nv_linux_str_eq(((const NvLinuxOwnedRequest*)at)->req.id, id, id_len)) return (long)i;
  }
  return -1;
}

void nv_linux_owned_free_all(void* entries, size_t count, size_t stride) {
  unsigned char* at = (unsigned char*)entries;
  for (size_t i = 0u; i < count; ++i, at += stride) nv_linux_request_free((NvLinuxOwnedRequest*)at);
}
