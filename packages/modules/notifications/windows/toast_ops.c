/* Toast delivery, one-shot schedules, and Action Center history (Windows only).
 *
 * `e->lock` serializes schedule/history mutations and the live-toast table. WinRT objects removed
 * from the table are released (`remove_Dismissed` + `Release`) only after the lock is dropped. */
#if defined(_WIN32)

#include "toast_engine.h"

#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define NV_TOAST_LIVE_CAP ((size_t)NV_MAX_NOTIFICATION_PENDING_LIST)

/* Entries unlinked under `e->lock`, released after it is dropped. */
typedef struct NvDropList {
  NvLiveToast items[NV_MAX_NOTIFICATION_PENDING_LIST + 1u];
  size_t count;
} NvDropList;

static void drop_list_release(NvDropList* drops) {
  for (size_t i = 0u; i < drops->count; ++i) {
    (void)NV_CALL(drops->items[i].toast, remove_Dismissed, drops->items[i].token);
    NV_RELEASE(drops->items[i].toast);
  }
  drops->count = 0u;
}

static void tag_wide(const uint8_t* id, size_t id_len, wchar_t out[17]) {
  char tag[17];
  nv_toast_tag_for_id(id, id_len, tag);
  for (size_t i = 0u; i < 17u; ++i) out[i] = (wchar_t)tag[i];
}

static int hs_equals(NvHstring hs, const wchar_t* s) {
  UINT32 n = 0u;
  PCWSTR raw = nv_winrt_api()->WindowsGetStringRawBuffer(hs, &n);
  size_t len = wcslen(s);
  return raw != NULL && n == len && memcmp(raw, s, len * sizeof(wchar_t)) == 0;
}

/* Unlinks live entries with `tag` (all when NULL) into `drops`. Caller holds `e->lock`. */
static void live_take(NvToastEngine* e, const wchar_t* tag, NvDropList* drops) {
  size_t w = 0u;
  for (size_t i = 0u; i < e->live_count; ++i) {
    if (tag == NULL || wcscmp(e->live[i].tag, tag) == 0) {
      drops->items[drops->count++] = e->live[i];
    } else {
      e->live[w++] = e->live[i];
    }
  }
  e->live_count = w;
}

/* Caller holds `e->lock`; returns NULL when no active toast has `tag`. */
static const NvLiveToast* live_find(const NvToastEngine* e, const wchar_t* tag) {
  for (size_t i = 0u; i < e->live_count; ++i) {
    if (wcscmp(e->live[i].tag, tag) == 0) return &e->live[i];
  }
  return NULL;
}

/* Caller holds `e->lock`; an evicted oldest entry goes to `drops`. */
static void live_insert(NvToastEngine* e, NvToastNotification* toast, int64_t token,
                        const wchar_t* tag, uint8_t is_live, uint64_t live_rev,
                        NvDropList* drops) {
  if (e->live_count == NV_TOAST_LIVE_CAP) {
    drops->items[drops->count++] = e->live[0];
    memmove(&e->live[0], &e->live[1], (NV_TOAST_LIVE_CAP - 1u) * sizeof(NvLiveToast));
    e->live_count -= 1u;
  }
  NvLiveToast* entry = &e->live[e->live_count++];
  entry->toast = toast;
  entry->token = token;
  memcpy(entry->tag, tag, sizeof(entry->tag));
  entry->is_live = is_live;
  entry->live_rev = live_rev;
}

/* Removes our pending schedules with `tag` (all of ours when NULL). Caller holds `e->lock`. */
static HRESULT remove_scheduled(NvToastEngine* e, const wchar_t* tag) {
  NvVectorView* list = NULL;
  HRESULT hr = nv_hr_ignore_not_found(NV_CALL(e->notifier, GetScheduledToastNotifications, &list));
  UINT32 size = 0u;
  if (SUCCEEDED(hr) && list != NULL) hr = NV_CALL(list, get_Size, &size);
  for (UINT32 i = size; SUCCEEDED(hr) && i > 0u; --i) {
    NvScheduledToast* st = NULL;
    NvToastTagged* tagged = NULL;
    NvHstring group = NULL;
    NvHstring st_tag = NULL;
    if (SUCCEEDED(NV_CALL(list, GetAt, i - 1u, (void**)&st)) &&
        SUCCEEDED(NV_CALL(st, QueryInterface, &kIidScheduledToast2, (void**)&tagged)) &&
        SUCCEEDED(NV_CALL(tagged, get_Group, &group)) && hs_equals(group, NV_TOAST_GROUP) &&
        (tag == NULL || (SUCCEEDED(NV_CALL(tagged, get_Tag, &st_tag)) && hs_equals(st_tag, tag)))) {
      hr = nv_hr_ignore_not_found(NV_CALL(e->notifier, RemoveFromSchedule, st));
    }
    nv_winrt_hstring_free(st_tag);
    nv_winrt_hstring_free(group);
    NV_RELEASE(tagged);
    NV_RELEASE(st);
  }
  NV_RELEASE(list);
  return hr;
}

/* Removes the Action Center entry for `tag_hs`. Caller holds `e->lock`. */
static HRESULT remove_delivered(NvToastEngine* e, NvHstring tag_hs) {
  return nv_hr_ignore_not_found(
      e->packaged ? NV_CALL(e->history, RemoveGroupedTag, tag_hs, e->group_hs)
                  : NV_CALL(e->history, RemoveGroupedTagWithId, tag_hs, e->group_hs, e->aumid_hs));
}

static HRESULT apply_tag(NvInspectable* obj, REFIID iid, NvHstring tag, NvHstring group) {
  NvToastTagged* tagged = NULL;
  HRESULT hr = NV_CALL(obj, QueryInterface, iid, (void**)&tagged);
  if (SUCCEEDED(hr)) hr = NV_CALL(tagged, put_Tag, tag);
  if (SUCCEEDED(hr)) hr = NV_CALL(tagged, put_Group, group);
  NV_RELEASE(tagged);
  return hr;
}

/* Caller holds `e->lock`. */
static HRESULT show_now(NvToastEngine* e, NvXmlDocument* doc, NvHstring tag_hs, const wchar_t* tag,
                        uint8_t is_live, uint64_t live_rev, NvDropList* drops) {
  NvToastNotification* toast = NULL;
  int64_t token = 0;
  HRESULT hr = NV_CALL(e->toast_factory, CreateToastNotification, doc, &toast);
  if (SUCCEEDED(hr)) {
    hr = apply_tag((NvInspectable*)(void*)toast, &kIidToastNotification2, tag_hs, e->group_hs);
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(toast, add_Dismissed, e->dismiss, &token);
  if (SUCCEEDED(hr)) {
    live_take(e, tag, drops);
    hr = NV_CALL(e->notifier, Show, toast);
    if (SUCCEEDED(hr)) {
      live_insert(e, toast, token, tag, is_live, live_rev, drops);
      return hr;
    }
    (void)NV_CALL(toast, remove_Dismissed, token);
  }
  NV_RELEASE(toast);
  return hr;
}

/* Caller holds `e->lock`. */
static HRESULT schedule(NvToastEngine* e, NvXmlDocument* doc, NvHstring tag_hs, int64_t fire_ms) {
  if (fire_ms < 0 || fire_ms > NV_TOAST_MAX_FIRE_UNIX_MS) return E_INVALIDARG;
  NvScheduledToast* st = NULL;
  const int64_t when = fire_ms * 10000 + NV_TOAST_FILETIME_UNIX_EPOCH;
  HRESULT hr = NV_CALL(e->sched_factory, CreateScheduledToastNotification, doc, when, &st);
  if (SUCCEEDED(hr)) {
    hr = apply_tag((NvInspectable*)(void*)st, &kIidScheduledToast2, tag_hs, e->group_hs);
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(e->notifier, AddToSchedule, st);
  NV_RELEASE(st);
  return hr;
}

int32_t nv_toast_engine_show(NvToastEngine* e, const NvNotificationsWinShowRequest* req) {
  int64_t fire_ms = 0;
  int when = nv_toast_trigger_resolve(&req->trigger, nv_toast_now_unix_ms(), &fire_ms);
  if (when == NV_TOAST_TRIGGER_UNSUPPORTED) return NV_MOD_UNSUPPORTED;
  if (when < 0) return NV_MOD_INVALID_ARG;
  uint8_t perm = 0u;
  int32_t status = nv_toast_engine_permission(e, &perm);
  if (status != NV_MOD_OK) return status;
  if (perm != NV_HYBRID_NOTIFICATION_PERMISSION_GRANTED) return NV_MOD_PERMISSION_DENIED;

  wchar_t tag[17];
  tag_wide(req->id.ptr, req->id.len, tag);
  NvNotificationsWinShowRequest effective_req = *req;
  const uint8_t is_live = req->live != NULL ? 1u : 0u;
  const uint64_t live_rev = req->live != NULL ? req->live->rev : 0u;
  if (is_live) {
    int stale = 0;
    AcquireSRWLockShared(&e->lock);
    const NvLiveToast* prev = live_find(e, tag);
    if (prev != NULL && prev->is_live) {
      if (live_rev < prev->live_rev) {
        stale = 1;
      } else {
        effective_req.silent = 1u;
      }
    }
    ReleaseSRWLockShared(&e->lock);
    if (stale) return NV_MOD_OK;
  }

  NvToastBuf xml = {0};
  if (!nv_toast_xml_build(&effective_req, e->urgent, &xml)) {
    nv_toast_buf_free(&xml);
    return NV_MOD_INVALID_ARG;
  }
  NvXmlDocument* doc = NULL;
  HRESULT hr = nv_winrt_load_xml(xml.data, xml.len, &doc);
  nv_toast_buf_free(&xml);
  NvHstring tag_hs = NULL;
  NvDropList drops;
  drops.count = 0u;
  if (SUCCEEDED(hr)) hr = nv_winrt_hstring(tag, &tag_hs);
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&e->lock);
    int stale = 0;
    if (is_live) {
      const NvLiveToast* prev = live_find(e, tag);
      if (prev != NULL && prev->is_live && live_rev < prev->live_rev) stale = 1;
    }
    if (!stale) {
      /* Same id replaces: drop a pending schedule; `Show` with the same tag+group replaces the
       * Action Center entry, and a future schedule removes the delivered one now. */
      hr = remove_scheduled(e, tag);
      if (SUCCEEDED(hr) && when == NV_TOAST_TRIGGER_SCHEDULED) {
        hr = remove_delivered(e, tag_hs);
        live_take(e, tag, &drops);
        if (SUCCEEDED(hr)) hr = schedule(e, doc, tag_hs, fire_ms);
        /* A near-now timestamp can pass while building the payload: deliver it immediately. */
        if (hr == E_INVALIDARG && fire_ms <= nv_toast_now_unix_ms()) {
          hr = S_OK;
          when = NV_TOAST_TRIGGER_NOW;
        }
      }
      if (SUCCEEDED(hr) && when == NV_TOAST_TRIGGER_NOW) {
        hr = show_now(e, doc, tag_hs, tag, is_live, live_rev, &drops);
      }
    }
    ReleaseSRWLockExclusive(&e->lock);
  }
  drop_list_release(&drops);
  nv_winrt_hstring_free(tag_hs);
  NV_RELEASE(doc);
  if (FAILED(hr)) return nv_win_status_from_hr(hr);
  if (req->has_badge && e->packaged) (void)nv_toast_engine_set_badge(e, 1u, req->badge);
  return NV_MOD_OK;
}

int32_t nv_toast_engine_cancel(NvToastEngine* e, const uint8_t* id, size_t id_len) {
  wchar_t tag[17];
  tag_wide(id, id_len, tag);
  NvHstring tag_hs = NULL;
  NvDropList drops;
  drops.count = 0u;
  HRESULT hr = nv_winrt_hstring(tag, &tag_hs);
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&e->lock);
    hr = remove_scheduled(e, tag);
    const HRESULT delivered = remove_delivered(e, tag_hs);
    if (SUCCEEDED(hr)) hr = delivered;
    live_take(e, tag, &drops);
    ReleaseSRWLockExclusive(&e->lock);
  }
  drop_list_release(&drops);
  nv_winrt_hstring_free(tag_hs);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_cancel_all(NvToastEngine* e) {
  NvDropList drops;
  drops.count = 0u;
  AcquireSRWLockExclusive(&e->lock);
  HRESULT hr = remove_scheduled(e, NULL);
  const HRESULT cleared = nv_hr_ignore_not_found(
      e->packaged ? NV_CALL0(e->history, Clear) : NV_CALL(e->history, ClearWithId, e->aumid_hs));
  if (SUCCEEDED(hr)) hr = cleared;
  live_take(e, NULL, &drops);
  ReleaseSRWLockExclusive(&e->lock);
  drop_list_release(&drops);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_list_pending(NvToastEngine* e, nv_notifications_win_pending_cb cb,
                                     void* ctx) {
  NvToastArgs* args = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  if (args == NULL) return NV_MOD_INTERNAL_ERROR;
  NvVectorView* list = NULL;
  HRESULT hr = nv_hr_ignore_not_found(NV_CALL(e->notifier, GetScheduledToastNotifications, &list));
  UINT32 size = 0u;
  if (SUCCEEDED(hr) && list != NULL) hr = NV_CALL(list, get_Size, &size);
  for (UINT32 i = 0u; SUCCEEDED(hr) && i < size; ++i) {
    NvScheduledToast* st = NULL;
    NvXmlDocument* doc = NULL;
    int64_t when = 0;
    uint8_t title[NV_MAX_NOTIFICATION_TITLE_BYTES];
    size_t title_len = 0u;
    if (SUCCEEDED(NV_CALL(list, GetAt, i, (void**)&st)) &&
        SUCCEEDED(NV_CALL(st, get_Content, &doc)) &&
        SUCCEEDED(NV_CALL(st, get_DeliveryTime, &when)) &&
        nv_winrt_content_ids(doc, args, title, sizeof(title), &title_len)) {
      NvNotificationsWinPending item;
      item.id = args->id;
      item.title.ptr = title;
      item.title.len = title_len;
      item.next_fire_unix_ms = (when - NV_TOAST_FILETIME_UNIX_EPOCH) / 10000;
      cb(ctx, &item);
    }
    NV_RELEASE(doc);
    NV_RELEASE(st);
  }
  NV_RELEASE(list);
  free(args);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_list_delivered(NvToastEngine* e, nv_notifications_win_id_cb cb,
                                       void* ctx) {
  NvToastArgs* args = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  if (args == NULL) return NV_MOD_INTERNAL_ERROR;
  NvVectorView* list = NULL;
  /* An app that never showed a toast has no history yet (`ERROR_NOT_FOUND`): empty list. */
  HRESULT hr = nv_hr_ignore_not_found(
      e->packaged ? NV_CALL(e->history2, GetHistory, &list)
                  : NV_CALL(e->history2, GetHistoryWithId, e->aumid_hs, &list));
  UINT32 size = 0u;
  if (SUCCEEDED(hr) && list != NULL) hr = NV_CALL(list, get_Size, &size);
  for (UINT32 i = 0u; SUCCEEDED(hr) && i < size; ++i) {
    NvToastNotification* toast = NULL;
    NvXmlDocument* doc = NULL;
    if (SUCCEEDED(NV_CALL(list, GetAt, i, (void**)&toast)) &&
        SUCCEEDED(NV_CALL(toast, get_Content, &doc)) &&
        nv_winrt_content_ids(doc, args, NULL, 0u, NULL)) {
      cb(ctx, args->id.ptr, args->id.len);
    }
    NV_RELEASE(doc);
    NV_RELEASE(toast);
  }
  NV_RELEASE(list);
  free(args);
  return nv_win_status_from_hr(hr);
}

#else
typedef int nv_notifications_win_toast_ops_unused;
#endif /* _WIN32 */
