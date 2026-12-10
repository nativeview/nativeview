/* WinRT toast engine (Windows only): `ToastNotifier` delivery and one-shot scheduling,
 * `ToastNotificationHistory` listing/removal, badges and WNS channels for packaged apps.
 *
 * Every toast and scheduled toast carries `Group = "nv"` and `Tag = xxh64(id)` (16 hex digits,
 * within every Windows 10/11 tag limit), so `cancel(id)` addresses both the Action Center entry
 * and a pending schedule. Listings recover the original id from the `<toast launch>` arguments. */
#if defined(_WIN32)

#include "toast_winrt.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define NV_TOAST_GROUP L"nv"
#define NV_TOAST_LIVE_CAP ((size_t)NV_MAX_NOTIFICATION_PENDING_LIST)
#define NV_FILETIME_UNIX_EPOCH 116444736000000000LL
#define NV_PUSH_TIMEOUT_MS 30000u

/* A shown toast kept alive with its `Dismissed` subscription. */
typedef struct NvLiveToast {
  NvToastNotification* toast;
  int64_t token;
  wchar_t tag[17];
} NvLiveToast;

struct NvToastEngine {
  SRWLOCK lock;
  NvToastSink* sink;
  NvDismissHandler* dismiss;
  NvToastNotifier* notifier;
  NvToastHistory* history;
  NvToastHistory2* history2;
  NvToastFactory* toast_factory;
  NvScheduledToastFactory* sched_factory;
  NvPushChannel* push_channel;
  NvHstring aumid_hs;
  NvHstring group_hs;
  wchar_t* aumid;
  wchar_t clsid_text[40];
  CLSID clsid;
  DWORD cookie;
  int has_clsid;
  int packaged;
  int urgent;
  NvLiveToast live[NV_MAX_NOTIFICATION_PENDING_LIST];
  size_t live_count;
};

static int64_t nv_now_unix_ms(void) {
  FILETIME ft;
  GetSystemTimeAsFileTime(&ft);
  int64_t t = (int64_t)(((uint64_t)ft.dwHighDateTime << 32) | ft.dwLowDateTime);
  return (t - NV_FILETIME_UNIX_EPOCH) / 10000;
}

static void nv_tag_wide(const uint8_t* id, size_t id_len, wchar_t out[17]) {
  char tag[17];
  nv_toast_tag_for_id(id, id_len, tag);
  for (size_t i = 0u; i < 17u; ++i) out[i] = (wchar_t)tag[i];
}

static int nv_hs_equals(NvHstring hs, const wchar_t* s) {
  UINT32 n = 0u;
  PCWSTR raw = nv_winrt_api()->WindowsGetStringRawBuffer(hs, &n);
  size_t len = wcslen(s);
  return raw != NULL && n == len && memcmp(raw, s, len * sizeof(wchar_t)) == 0;
}

static void nv_live_drop(NvLiveToast* entry) {
  if (entry->toast != NULL) {
    (void)NV_CALL(entry->toast, remove_Dismissed, entry->token);
    NV_RELEASE(entry->toast);
  }
}

/* Removes live entries with `tag` (all entries when `tag == NULL`). Caller holds `lock`. */
static void nv_live_remove(NvToastEngine* e, const wchar_t* tag) {
  size_t w = 0u;
  for (size_t i = 0u; i < e->live_count; ++i) {
    if (tag == NULL || wcscmp(e->live[i].tag, tag) == 0) {
      nv_live_drop(&e->live[i]);
    } else {
      e->live[w++] = e->live[i];
    }
  }
  e->live_count = w;
}

static void nv_live_insert(NvToastEngine* e, NvToastNotification* toast, int64_t token,
                           const wchar_t* tag) {
  if (e->live_count == NV_TOAST_LIVE_CAP) {
    nv_live_drop(&e->live[0]);
    memmove(&e->live[0], &e->live[1], (NV_TOAST_LIVE_CAP - 1u) * sizeof(NvLiveToast));
    e->live_count -= 1u;
  }
  NvLiveToast* entry = &e->live[e->live_count++];
  entry->toast = toast;
  entry->token = token;
  memcpy(entry->tag, tag, sizeof(entry->tag));
}

/* Removes our pending schedules with `tag` (all of ours when NULL). Caller holds `lock`. */
static HRESULT nv_remove_scheduled(NvToastEngine* e, const wchar_t* tag) {
  NvVectorView* list = NULL;
  HRESULT hr = NV_CALL(e->notifier, GetScheduledToastNotifications, &list);
  UINT32 size = 0u;
  if (SUCCEEDED(hr)) hr = NV_CALL(list, get_Size, &size);
  for (UINT32 i = size; SUCCEEDED(hr) && i > 0u; --i) {
    NvScheduledToast* st = NULL;
    NvToastTagged* tagged = NULL;
    NvHstring group = NULL;
    NvHstring st_tag = NULL;
    if (SUCCEEDED(NV_CALL(list, GetAt, i - 1u, (void**)&st)) &&
        SUCCEEDED(NV_CALL(st, QueryInterface, &kIidScheduledToast2, (void**)&tagged)) &&
        SUCCEEDED(NV_CALL(tagged, get_Group, &group)) && nv_hs_equals(group, NV_TOAST_GROUP) &&
        (tag == NULL ||
         (SUCCEEDED(NV_CALL(tagged, get_Tag, &st_tag)) && nv_hs_equals(st_tag, tag)))) {
      hr = NV_CALL(e->notifier, RemoveFromSchedule, st);
    }
    nv_winrt_hstring_free(st_tag);
    nv_winrt_hstring_free(group);
    NV_RELEASE(tagged);
    NV_RELEASE(st);
  }
  NV_RELEASE(list);
  return hr;
}

static int32_t nv_validate_config(const NvNotificationsWinToastConfig* c, int packaged) {
  if (c == NULL) return NV_MOD_INVALID_ARG;
  if (c->activator_clsid.len > 38u ||
      (c->activator_clsid.len > 0u &&
       !nv_notif_validate_identifier(c->activator_clsid.ptr, c->activator_clsid.len, 38u))) {
    return NV_MOD_INVALID_ARG;
  }
  if (packaged) return NV_MOD_OK;
  if (!nv_notif_validate_identifier(c->aumid.ptr, c->aumid.len, 128u) ||
      memchr(c->aumid.ptr, '\\', c->aumid.len) != NULL ||
      !nv_notif_validate_text(c->display_name.ptr, c->display_name.len, 256u, 1) ||
      !nv_notif_validate_text(c->icon_path.ptr, c->icon_path.len, 1024u, 0) ||
      c->activator_clsid.len == 0u) {
    return NV_MOD_INVALID_ARG;
  }
  for (size_t i = 0u; i < c->icon_path.len; ++i) {
    if (c->icon_path.ptr[i] < 0x20u) return NV_MOD_INVALID_ARG;
  }
  return NV_MOD_OK;
}

static int32_t nv_engine_init(NvToastEngine* e, const NvNotificationsWinToastConfig* c) {
  if (c->activator_clsid.len > 0u) {
    wchar_t* text = nv_win_utf8_to_wide(c->activator_clsid.ptr, c->activator_clsid.len);
    HRESULT hr = text != NULL ? CLSIDFromString(text, &e->clsid) : E_OUTOFMEMORY;
    free(text);
    if (FAILED(hr)) return NV_MOD_INVALID_ARG;
    if (StringFromGUID2(&e->clsid, e->clsid_text, 40) == 0) return NV_MOD_INTERNAL_ERROR;
    e->has_clsid = 1;
  }
  if (!e->packaged) {
    e->aumid = nv_win_utf8_to_wide(c->aumid.ptr, c->aumid.len);
    wchar_t* display = nv_win_utf8_to_wide(c->display_name.ptr, c->display_name.len);
    wchar_t* icon = nv_win_utf8_to_wide(c->icon_path.ptr, c->icon_path.len);
    int32_t status = (e->aumid == NULL || display == NULL || icon == NULL)
                         ? NV_MOD_INVALID_ARG
                         : nv_toast_registry_register(e->aumid, display, icon, e->clsid_text);
    free(display);
    free(icon);
    if (status != NV_MOD_OK) return status;
    if (FAILED(nv_winrt_hstring(e->aumid, &e->aumid_hs))) return NV_MOD_INTERNAL_ERROR;
  }
  NvToastManagerStatics* statics = NULL;
  NvToastManagerStatics2* statics2 = NULL;
  HRESULT hr = nv_winrt_factory(L"Windows.UI.Notifications.ToastNotificationManager",
                                &kIidToastManagerStatics, (void**)&statics);
  if (SUCCEEDED(hr)) {
    hr = e->packaged ? NV_CALL(statics, CreateToastNotifier, &e->notifier)
                     : NV_CALL(statics, CreateToastNotifierWithId, e->aumid_hs, &e->notifier);
  }
  if (SUCCEEDED(hr)) {
    hr = NV_CALL(statics, QueryInterface, &kIidToastManagerStatics2, (void**)&statics2);
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(statics2, get_History, &e->history);
  if (SUCCEEDED(hr)) {
    hr = NV_CALL(e->history, QueryInterface, &kIidToastHistory2, (void**)&e->history2);
  }
  NV_RELEASE(statics2);
  NV_RELEASE(statics);
  if (SUCCEEDED(hr)) {
    hr = nv_winrt_factory(L"Windows.UI.Notifications.ToastNotification", &kIidToastFactory,
                          (void**)&e->toast_factory);
  }
  if (SUCCEEDED(hr)) {
    hr = nv_winrt_factory(L"Windows.UI.Notifications.ScheduledToastNotification",
                          &kIidScheduledToastFactory, (void**)&e->sched_factory);
  }
  if (SUCCEEDED(hr)) hr = nv_winrt_hstring(NV_TOAST_GROUP, &e->group_hs);
  if (FAILED(hr)) return NV_MOD_UNSUPPORTED;
  e->dismiss = nv_toast_dismiss_handler_create(e->sink);
  e->urgent = nv_win_supports_urgent_scenario();
  return e->dismiss != NULL ? NV_MOD_OK : NV_MOD_INTERNAL_ERROR;
}

int32_t nv_toast_engine_create(const NvNotificationsWinToastConfig* config,
                               nv_notifications_win_event_cb cb, void* ctx,
                               NvToastEngine** out) {
  if (out == NULL) return NV_MOD_INVALID_ARG;
  *out = NULL;
  const int packaged = nv_win_is_packaged();
  int32_t status = nv_validate_config(config, packaged);
  if (status != NV_MOD_OK) return status;
  if (nv_winrt_api() == NULL) return NV_MOD_UNSUPPORTED;
  NvToastEngine* e = (NvToastEngine*)calloc(1u, sizeof(NvToastEngine));
  if (e == NULL) return NV_MOD_INTERNAL_ERROR;
  InitializeSRWLock(&e->lock);
  e->packaged = packaged;
  e->sink = nv_toast_sink_create(cb, ctx);
  status = e->sink != NULL ? nv_engine_init(e, config) : NV_MOD_INTERNAL_ERROR;
  if (status != NV_MOD_OK) {
    nv_toast_engine_destroy(e);
    return status;
  }
  *out = e;
  return NV_MOD_OK;
}

HRESULT nv_toast_engine_attach_activator(NvToastEngine* e) {
  if (!e->has_clsid || e->cookie != 0u) return S_OK;
  return nv_toast_activator_register(&e->clsid, e->sink, &e->cookie);
}

void nv_toast_engine_detach_activator(NvToastEngine* e) {
  nv_toast_activator_revoke(e->cookie);
  e->cookie = 0u;
}

void nv_toast_engine_close_events(NvToastEngine* e) { nv_toast_sink_close(e->sink); }

void nv_toast_engine_destroy(NvToastEngine* e) {
  if (e == NULL) return;
  nv_toast_sink_close(e->sink);
  AcquireSRWLockExclusive(&e->lock);
  nv_live_remove(e, NULL);
  ReleaseSRWLockExclusive(&e->lock);
  if (e->push_channel != NULL) (void)NV_CALL0(e->push_channel, Close);
  NV_RELEASE(e->push_channel);
  NV_RELEASE(e->dismiss);
  NV_RELEASE(e->sched_factory);
  NV_RELEASE(e->toast_factory);
  NV_RELEASE(e->history2);
  NV_RELEASE(e->history);
  NV_RELEASE(e->notifier);
  nv_winrt_hstring_free(e->group_hs);
  nv_winrt_hstring_free(e->aumid_hs);
  nv_toast_sink_release(e->sink);
  free(e->aumid);
  free(e);
}

int32_t nv_toast_engine_unregister(NvToastEngine* e) {
  return e->packaged ? NV_MOD_OK : nv_toast_registry_unregister(e->aumid, e->clsid_text);
}

void nv_toast_engine_capabilities(const NvToastEngine* e, NvHybridNotificationsCapabilities* c) {
  memset(c, 0, sizeof(*c));
  c->supports_scheduling = true;
  /* Buttons and replies only make sense with a registered activator to receive them. */
  c->supports_action_buttons = e->has_clsid != 0;
  c->supports_inline_reply = e->has_clsid != 0;
  c->supports_attachments = true;
  c->supports_app_badge = e->packaged != 0;
  c->supports_remote_push = e->packaged != 0;
  c->max_actions = e->has_clsid ? (uint8_t)NV_MAX_NOTIFICATION_ACTIONS : 0u;
  c->max_attachments = 1u;
  c->push_transport = e->packaged ? NV_HYBRID_PUSH_TRANSPORT_KIND_WNS
                                  : NV_HYBRID_PUSH_TRANSPORT_KIND_NONE;
}

int32_t nv_toast_engine_permission(NvToastEngine* e, uint8_t* out_perm) {
  int setting = 0;
  HRESULT hr = NV_CALL(e->notifier, get_Setting, &setting);
  if (FAILED(hr)) return nv_win_status_from_hr(hr);
  /* `NotificationSetting.Enabled == 0`; every other value is a user/policy/manifest block. */
  *out_perm = setting == 0 ? NV_HYBRID_NOTIFICATION_PERMISSION_GRANTED
                           : NV_HYBRID_NOTIFICATION_PERMISSION_DENIED;
  return NV_MOD_OK;
}

static HRESULT nv_apply_tag(NvInspectable* obj, REFIID iid, NvHstring tag, NvHstring group) {
  NvToastTagged* tagged = NULL;
  HRESULT hr = NV_CALL(obj, QueryInterface, iid, (void**)&tagged);
  if (SUCCEEDED(hr)) hr = NV_CALL(tagged, put_Tag, tag);
  if (SUCCEEDED(hr)) hr = NV_CALL(tagged, put_Group, group);
  NV_RELEASE(tagged);
  return hr;
}

static HRESULT nv_show_now(NvToastEngine* e, NvXmlDocument* doc, NvHstring tag_hs,
                           const wchar_t* tag) {
  NvToastNotification* toast = NULL;
  int64_t token = 0;
  HRESULT hr = NV_CALL(e->toast_factory, CreateToastNotification, doc, &toast);
  if (SUCCEEDED(hr)) {
    hr = nv_apply_tag((NvInspectable*)(void*)toast, &kIidToastNotification2, tag_hs, e->group_hs);
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(toast, add_Dismissed, e->dismiss, &token);
  if (SUCCEEDED(hr)) {
    nv_live_remove(e, tag);
    hr = NV_CALL(e->notifier, Show, toast);
    if (SUCCEEDED(hr)) {
      nv_live_insert(e, toast, token, tag);
      return hr;
    }
    (void)NV_CALL(toast, remove_Dismissed, token);
  }
  NV_RELEASE(toast);
  return hr;
}

static HRESULT nv_schedule(NvToastEngine* e, NvXmlDocument* doc, NvHstring tag_hs,
                           int64_t fire_ms) {
  NvScheduledToast* st = NULL;
  const int64_t when = fire_ms * 10000 + NV_FILETIME_UNIX_EPOCH;
  HRESULT hr = NV_CALL(e->sched_factory, CreateScheduledToastNotification, doc, when, &st);
  if (SUCCEEDED(hr)) {
    hr = nv_apply_tag((NvInspectable*)(void*)st, &kIidScheduledToast2, tag_hs, e->group_hs);
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(e->notifier, AddToSchedule, st);
  NV_RELEASE(st);
  return hr;
}

int32_t nv_toast_engine_show(NvToastEngine* e, const NvNotificationsWinShowRequest* req) {
  int64_t fire_ms = 0;
  int when = nv_toast_trigger_resolve(&req->trigger, nv_now_unix_ms(), &fire_ms);
  if (when == NV_TOAST_TRIGGER_UNSUPPORTED) return NV_MOD_UNSUPPORTED;
  if (when < 0) return NV_MOD_INVALID_ARG;
  uint8_t perm = 0u;
  int32_t status = nv_toast_engine_permission(e, &perm);
  if (status != NV_MOD_OK) return status;
  if (perm != NV_HYBRID_NOTIFICATION_PERMISSION_GRANTED) return NV_MOD_PERMISSION_DENIED;

  NvToastBuf xml = {0};
  if (!nv_toast_xml_build(req, e->urgent, &xml)) {
    nv_toast_buf_free(&xml);
    return NV_MOD_INVALID_ARG;
  }
  NvXmlDocument* doc = NULL;
  HRESULT hr = nv_winrt_load_xml(xml.data, xml.len, &doc);
  nv_toast_buf_free(&xml);
  wchar_t tag[17];
  nv_tag_wide(req->id.ptr, req->id.len, tag);
  NvHstring tag_hs = NULL;
  if (SUCCEEDED(hr)) hr = nv_winrt_hstring(tag, &tag_hs);
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&e->lock);
    /* Same id replaces: drop a pending schedule; `Show` with the same tag+group replaces the
     * Action Center entry. */
    hr = nv_remove_scheduled(e, tag);
    if (SUCCEEDED(hr)) {
      hr = when == NV_TOAST_TRIGGER_NOW ? nv_show_now(e, doc, tag_hs, tag)
                                        : nv_schedule(e, doc, tag_hs, fire_ms);
    }
    ReleaseSRWLockExclusive(&e->lock);
  }
  nv_winrt_hstring_free(tag_hs);
  NV_RELEASE(doc);
  if (FAILED(hr)) return nv_win_status_from_hr(hr);
  if (req->has_badge && e->packaged) (void)nv_toast_engine_set_badge(e, 1u, req->badge);
  return NV_MOD_OK;
}

int32_t nv_toast_engine_cancel(NvToastEngine* e, const uint8_t* id, size_t id_len) {
  wchar_t tag[17];
  nv_tag_wide(id, id_len, tag);
  NvHstring tag_hs = NULL;
  HRESULT hr = nv_winrt_hstring(tag, &tag_hs);
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&e->lock);
    hr = nv_remove_scheduled(e, tag);
    if (SUCCEEDED(hr)) {
      hr = e->packaged ? NV_CALL(e->history, RemoveGroupedTag, tag_hs, e->group_hs)
                       : NV_CALL(e->history, RemoveGroupedTagWithId, tag_hs, e->group_hs,
                                 e->aumid_hs);
    }
    nv_live_remove(e, tag);
    ReleaseSRWLockExclusive(&e->lock);
  }
  nv_winrt_hstring_free(tag_hs);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_cancel_all(NvToastEngine* e) {
  AcquireSRWLockExclusive(&e->lock);
  HRESULT hr = nv_remove_scheduled(e, NULL);
  if (SUCCEEDED(hr)) {
    hr = e->packaged ? NV_CALL0(e->history, Clear) : NV_CALL(e->history, ClearWithId, e->aumid_hs);
  }
  nv_live_remove(e, NULL);
  ReleaseSRWLockExclusive(&e->lock);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_list_pending(NvToastEngine* e, nv_notifications_win_pending_cb cb,
                                     void* ctx) {
  NvToastArgs* args = (NvToastArgs*)malloc(sizeof(NvToastArgs));
  if (args == NULL) return NV_MOD_INTERNAL_ERROR;
  NvVectorView* list = NULL;
  HRESULT hr = NV_CALL(e->notifier, GetScheduledToastNotifications, &list);
  UINT32 size = 0u;
  if (SUCCEEDED(hr)) hr = NV_CALL(list, get_Size, &size);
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
      item.next_fire_unix_ms = (when - NV_FILETIME_UNIX_EPOCH) / 10000;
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
  HRESULT hr = e->packaged ? NV_CALL(e->history2, GetHistory, &list)
                           : NV_CALL(e->history2, GetHistoryWithId, e->aumid_hs, &list);
  UINT32 size = 0u;
  if (SUCCEEDED(hr)) hr = NV_CALL(list, get_Size, &size);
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

int32_t nv_toast_engine_set_badge(NvToastEngine* e, uint8_t has_count, uint32_t count) {
  /* Unpackaged apps have no tile/taskbar identity to badge. */
  if (!e->packaged) return NV_MOD_UNSUPPORTED;
  NvBadgeManagerStatics* statics = NULL;
  NvBadgeUpdater* updater = NULL;
  HRESULT hr = nv_winrt_factory(L"Windows.UI.Notifications.BadgeUpdateManager",
                                &kIidBadgeManagerStatics, (void**)&statics);
  if (SUCCEEDED(hr)) hr = NV_CALL(statics, CreateBadgeUpdaterForApplication, &updater);
  if (SUCCEEDED(hr) && (!has_count || count == 0u)) {
    hr = NV_CALL0(updater, Clear);
  } else if (SUCCEEDED(hr)) {
    char xml[48];
    int n = snprintf(xml, sizeof(xml), "<badge value=\"%u\"/>", (unsigned)count);
    NvXmlDocument* doc = NULL;
    NvBadgeFactory* factory = NULL;
    NvInspectable* badge = NULL;
    hr = n > 0 ? nv_winrt_load_xml(xml, (size_t)n, &doc) : E_FAIL;
    if (SUCCEEDED(hr)) {
      hr = nv_winrt_factory(L"Windows.UI.Notifications.BadgeNotification", &kIidBadgeFactory,
                            (void**)&factory);
    }
    if (SUCCEEDED(hr)) hr = NV_CALL(factory, CreateBadgeNotification, doc, &badge);
    if (SUCCEEDED(hr)) hr = NV_CALL(updater, Update, badge);
    NV_RELEASE(badge);
    NV_RELEASE(factory);
    NV_RELEASE(doc);
  }
  NV_RELEASE(updater);
  NV_RELEASE(statics);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_register_push(NvToastEngine* e, nv_notifications_win_id_cb cb,
                                      void* ctx) {
  /* WNS channels require package identity (`ERROR_NOT_FOUND` otherwise). */
  if (!e->packaged) return NV_MOD_UNSUPPORTED;
  NvPushChannelManagerStatics* statics = NULL;
  NvAsyncOperation* op = NULL;
  NvAsyncInfo* info = NULL;
  NvPushChannel* channel = NULL;
  NvHstring uri = NULL;
  HRESULT hr = nv_winrt_factory(L"Windows.Networking.PushNotifications.PushNotificationChannelManager",
                                &kIidPushChannelManagerStatics, (void**)&statics);
  if (SUCCEEDED(hr)) hr = NV_CALL(statics, CreatePushNotificationChannelForApplicationAsync, &op);
  if (SUCCEEDED(hr)) hr = NV_CALL(op, QueryInterface, &kIidAsyncInfo, (void**)&info);
  /* `AsyncStatus`: 0 Started, 1 Completed, 2 Canceled, 3 Error. Polling avoids implementing a
   * parameterized completion delegate. */
  int status = 0;
  for (DWORD waited = 0u; SUCCEEDED(hr); waited += 20u) {
    hr = NV_CALL(info, get_Status, &status);
    if (FAILED(hr) || status != 0) break;
    if (waited >= NV_PUSH_TIMEOUT_MS) {
      (void)NV_CALL0(info, Cancel);
      hr = HRESULT_FROM_WIN32(ERROR_TIMEOUT);
      break;
    }
    Sleep(20u);
  }
  if (SUCCEEDED(hr) && status == 3) {
    HRESULT op_hr = E_FAIL;
    hr = SUCCEEDED(NV_CALL(info, get_ErrorCode, &op_hr)) ? op_hr : E_FAIL;
  } else if (SUCCEEDED(hr) && status != 1) {
    hr = E_ABORT;
  }
  if (SUCCEEDED(hr)) hr = NV_CALL(op, GetResults, (void**)&channel);
  if (SUCCEEDED(hr)) hr = NV_CALL(channel, get_Uri, &uri);
  NvToastBuf utf8 = {0};
  if (SUCCEEDED(hr)) {
    UINT32 n = 0u;
    PCWSTR raw = nv_winrt_api()->WindowsGetStringRawBuffer(uri, &n);
    if (raw == NULL || n == 0u || n > NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES ||
        !nv_win_wide_to_utf8(raw, (int)n, &utf8) || utf8.len > NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES) {
      hr = E_UNEXPECTED;
    }
  }
  if (SUCCEEDED(hr)) {
    AcquireSRWLockExclusive(&e->lock);
    NvPushChannel* old = e->push_channel;
    e->push_channel = channel;
    channel = old;
    ReleaseSRWLockExclusive(&e->lock);
    cb(ctx, (const uint8_t*)utf8.data, utf8.len);
  }
  nv_toast_buf_free(&utf8);
  nv_winrt_hstring_free(uri);
  NV_RELEASE(channel);
  if (info != NULL) (void)NV_CALL0(info, Close);
  NV_RELEASE(info);
  NV_RELEASE(op);
  NV_RELEASE(statics);
  return nv_win_status_from_hr(hr);
}

int32_t nv_toast_engine_unregister_push(NvToastEngine* e) {
  if (!e->packaged) return NV_MOD_UNSUPPORTED;
  AcquireSRWLockExclusive(&e->lock);
  NvPushChannel* channel = e->push_channel;
  e->push_channel = NULL;
  ReleaseSRWLockExclusive(&e->lock);
  if (channel != NULL) (void)NV_CALL0(channel, Close);
  NV_RELEASE(channel);
  return NV_MOD_OK;
}

#else
typedef int nv_notifications_win_toast_winrt_unused;
#endif /* _WIN32 */
