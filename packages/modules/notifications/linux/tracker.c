/* Delivered-notification tracker: maps caller ids to server handles and keeps each request's
 * action ids, url, and data so interaction events carry the full v2 record (pure C11). */
#include <nv/notifications/linux/core.h>
#include <nv/notifications/linux/model.h>

#include <stdio.h>
#include <string.h>

long nv_linux_tracker_find(const NvLinuxTracker* t, const uint8_t* id, size_t id_len) {
  for (size_t i = 0u; i < t->count; ++i) {
    if (nv_linux_str_eq(t->entries[i].owned.req.id, id, id_len)) return (long)i;
  }
  return -1;
}

long nv_linux_tracker_find_server(const NvLinuxTracker* t, uint32_t server_id) {
  if (server_id == 0u) return -1;
  for (size_t i = 0u; i < t->count; ++i) {
    if (!t->entries[i].via_portal && t->entries[i].server_id == server_id) return (long)i;
  }
  return -1;
}

int nv_linux_tracker_is_stale_live(const NvLinuxTracker* t, const NvNotifCShowRequest* req) {
  if (t == NULL || req == NULL || req->live == NULL) return 0;
  const long idx = nv_linux_tracker_find(t, req->id.ptr, req->id.len);
  if (idx < 0) return 0;
  const NvNotifCLive* prev = t->entries[idx].owned.req.live;
  return prev != NULL && req->live->rev < prev->rev;
}

void nv_linux_tracker_take(NvLinuxTracker* t, size_t idx, NvLinuxTracked* out) {
  *out = t->entries[idx];
  if (idx + 1u < t->count) {
    memmove(&t->entries[idx], &t->entries[idx + 1u],
            (t->count - idx - 1u) * sizeof(NvLinuxTracked));
  }
  t->count -= 1u;
  memset(&t->entries[t->count], 0, sizeof(NvLinuxTracked));
}

int nv_linux_tracker_upsert(
    NvLinuxTracker* t, NvLinuxOwnedRequest* owned, uint32_t server_id, uint8_t via_portal,
    NvLinuxTracked* out_evicted) {
  int evicted = 0;
  const long existing = nv_linux_tracker_find(t, owned->req.id.ptr, owned->req.id.len);
  if (existing >= 0) {
    NvLinuxTracked old;
    nv_linux_tracker_take(t, (size_t)existing, &old);
    nv_linux_request_free(&old.owned);
  } else if (t->count >= NV_LINUX_TRACKER_CAP) {
    nv_linux_tracker_take(t, 0u, out_evicted);
    evicted = 1;
  }
  NvLinuxTracked* e = &t->entries[t->count++];
  e->owned = *owned;
  e->server_id = server_id;
  e->via_portal = via_portal;
  e->activated = 0u;
  memset(owned, 0, sizeof(*owned));
  return evicted;
}

void nv_linux_tracker_clear(NvLinuxTracker* t) {
  for (size_t i = 0u; i < t->count; ++i) nv_linux_request_free(&t->entries[i].owned);
  t->count = 0u;
}

size_t nv_linux_action_key(size_t index, char* buf, size_t cap) {
  const int n = snprintf(buf, cap, "%s%zu", NV_LINUX_ACTION_PREFIX, index);
  return (n > 0 && (size_t)n < cap) ? (size_t)n : 0u;
}

int nv_linux_parse_action_key(const char* key, size_t action_count, uint32_t* out_index) {
  if (key == NULL) return 0;
  if (strcmp(key, NV_LINUX_DEFAULT_ACTION) == 0) {
    *out_index = NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX;
    return 1;
  }
  const size_t prefix_len = sizeof(NV_LINUX_ACTION_PREFIX) - 1u;
  if (strncmp(key, NV_LINUX_ACTION_PREFIX, prefix_len) != 0) return 0;
  const char* p = key + prefix_len;
  if (*p == '\0' || (p[0] == '0' && p[1] != '\0')) return 0;
  size_t value = 0u;
  for (; *p != '\0'; ++p) {
    if (*p < '0' || *p > '9') return 0;
    value = value * 10u + (size_t)(*p - '0');
    if (value >= action_count) return 0;
  }
  *out_index = (uint32_t)value;
  return 1;
}

void nv_linux_make_event(
    const NvLinuxOwnedRequest* r, uint8_t kind, uint32_t action_index, NvNotifCEvent* out) {
  memset(out, 0, sizeof(*out));
  const NvNotifCShowRequest* req = &r->req;
  out->id = req->id;
  out->kind = kind;
  out->action_index = NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX;
  if (kind == NV_HYBRID_NOTIFICATION_EVENT_KIND_DISMISSED) return;
  /* Body clicks always open the app; actions follow `NotificationAction::foreground`. */
  out->foreground = 1u;
  if (action_index != NV_NOTIFICATIONS_LINUX_NO_ACTION_INDEX && action_index < req->action_count) {
    out->action_index = action_index;
    out->action_id = req->actions[action_index].id;
    out->foreground = req->actions[action_index].foreground;
  }
  out->url = req->url;
  out->data = req->data;
  out->data_count = req->data_count;
}

size_t nv_linux_reply_clean(const uint8_t* src, size_t len, uint8_t* dst) {
  if (src == NULL || len == 0u) return 0u;
  const size_t bounded = nv_notif_utf8_floor(src, len, NV_LINUX_REPLY_CAP);
  size_t out_len = 0u;
  if (!nv_notif_sanitize_body(src, bounded, dst, NV_LINUX_REPLY_CAP, &out_len) ||
      !nv_notif_has_visible_content(dst, out_len)) {
    return 0u;
  }
  return out_len;
}

void nv_linux_make_activation(const NvLinuxOwnedRequest* r, uint32_t action_index,
                              const uint8_t* reply, size_t reply_len, uint8_t* reply_buf,
                              NvNotifCEvent* out) {
  const size_t clean =
      (action_index < r->req.action_count &&
       r->req.actions[action_index].kind == NV_HYBRID_NOTIFICATION_ACTION_KIND_TEXT_INPUT)
          ? nv_linux_reply_clean(reply, reply_len, reply_buf) : 0u;
  nv_linux_make_event(r, clean > 0u ? NV_HYBRID_NOTIFICATION_EVENT_KIND_REPLIED
                                    : NV_HYBRID_NOTIFICATION_EVENT_KIND_CLICKED,
                      action_index, out);
  if (clean > 0u) out->reply = (NvNotifCStr){reply_buf, clean};
}
